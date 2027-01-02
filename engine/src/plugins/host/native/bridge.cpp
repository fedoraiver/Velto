#include "editor.h"
#ifdef _WIN32
#include "loader_path.h"
#include <ole2.h>
static_assert(sizeof(wchar_t) == 2);
#endif
#include "bus_plan.h"
#include "capture.h"
#ifdef VELTO_ENABLE_ARA
#include "ara_host.h"
#endif
#include "public.sdk/source/common/memorystream.h"
#include "public.sdk/source/vst/hosting/eventlist.h"
#include "public.sdk/source/vst/hosting/hostclasses.h"
#include "public.sdk/source/vst/hosting/parameterchanges.h"
#include "public.sdk/source/vst/hosting/plugprovider.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivstnoteexpression.h"
#include "pluginterfaces/vst/ivstprocesscontext.h"
#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstring>
#include <memory>
#include <string>
#include <thread>

using namespace Steinberg;
using namespace Steinberg::Vst;
using Module = VST3::Hosting::Module;

namespace {
// Yield the message pump at the end of a gesture. A second queued gesture
// must never overwrite the first before the control thread can inspect it.
thread_local uint32_t pendingGestures{};

// ABI 9 passes the SDK bit set verbatim, including unsupported high bits.
static_assert(kReloadComponent == 1 && kIoChanged == 2 && kParamValuesChanged == 4 &&
              kLatencyChanged == 8 && kParamTitlesChanged == 16 && kIoTitlesChanged == 128 &&
              kRoutingInfoChanged == 512 && kParamIDMappingChanged == 2048);
constexpr uint32_t knownFlags = (1u << 12) - 1;
constexpr uint32_t fatalFlags = kReloadComponent | kParamIDMappingChanged | ~knownFlags;
constexpr uint32_t stopFlags = fatalFlags | kLatencyChanged | kIoChanged | kRoutingInfoChanged;
static_assert(std::atomic<uint32_t>::is_always_lock_free && std::atomic<int32_t>::is_always_lock_free);

// The UI producer can only publish bounded normalized values. State streams
// never enter the parameter queue or the shared processing buffers.
struct Handler final : U::Implements<U::Directly<IComponentHandler>> {
    struct Point { ParamID id; ParamValue value; };
    Point queue[128]{};
    std::atomic<uint32_t> head{}, tail{};
    std::atomic<uint32_t> flags{};
    std::atomic<int32_t> fault{};
    ParameterChanges changes{160};
    const std::thread::id owner = std::this_thread::get_id();
    bool muted{true}, tracking{}, editing{}, changed{}, pending{};
    Point latest{};

    void fail(Fault reason) {
        int32_t expected = Healthy;
        fault.compare_exchange_strong(expected, reason);
    }
    bool blocked() const {
        return fault.load() != Healthy || (flags.load() & stopFlags);
    }
    bool onOwner() {
        if (std::this_thread::get_id() == owner) return true;
        fail(WrongThread);
        return false;
    }
    tresult reject(Fault reason) {
        fail(reason);
        return kResultFalse;
    }

    Handler() {
        // 128 editor gestures plus at most 32 project lanes. Reserve every
        // possible sample offset before the processing thread starts.
        int32 index{};
        for (uint32_t i = 0; i < 160; ++i) {
            auto q = changes.addParameterData(i, index);
            for (int32 frame = 0; frame < 128; ++frame) q->addPoint(frame, 0., index);
        }
        changes.clearQueue();
    }
    tresult PLUGIN_API beginEdit(ParamID id) override {
        if (!onOwner()) return kResultFalse;
        if (muted || !tracking) return kResultOk;
        if (id == kNoParamId) return reject(InvalidValue);
        if (editing || pending) return reject(InvalidGesture);
        latest.id = id;
        editing = true;
        changed = false;
        return kResultOk;
    }
    tresult PLUGIN_API endEdit(ParamID id) override {
        if (!onOwner()) return kResultFalse;
        if (muted || !tracking) return kResultOk;
        if (!editing || latest.id != id) return reject(InvalidGesture);
        editing = false;
        pending = changed;
        if (pending) ++pendingGestures;
        return kResultOk;
    }
    tresult PLUGIN_API performEdit(ParamID id, ParamValue value) override {
        if (!onOwner()) return kResultFalse;
        if (muted) return kResultOk;
        auto pos = head.load();
        if (id == kNoParamId || !(value >= 0 && value <= 1)) return reject(InvalidValue);
        if (tracking && (!editing || latest.id != id)) return reject(InvalidGesture);
        if (pos - tail.load() >= 128) return reject(QueueOverflow);
        latest.value = value;
        changed = true;
        queue[pos % 128] = {id, value};
        head.store(pos + 1);
        return kResultOk;
    }
    tresult PLUGIN_API restartComponent(int32 requested) override {
        // Never enter the plug-in or touch the live configuration here.
        flags.fetch_or(static_cast<uint32_t>(requested));
        return onOwner() ? kResultOk : kResultFalse;
    }
    IParamValueQueue* queueFor(ParamID id, int32& index) {
        if (changes.getParameterCount() < 160) return changes.addParameterData(id, index);
        // The SDK can grow its vector for a new ID. At capacity only
        // existing queues may receive more points in this fragment.
        for (int32 i = 0; i < 160; ++i) {
            auto* q = changes.getParameterData(i);
            if (q && q->getParameterId() == id) return q;
        }
        fail(QueueOverflow);
        return nullptr;
    }
    IParameterChanges* drain(const Block& b, uint32_t stage) {
        changes.clearQueue();
        auto pos = tail.load();
        auto end = head.load();
        for (; pos != end; ++pos) {
            const auto point = queue[pos % 128];
            int32 index{};
            auto q = queueFor(point.id, index);
            if (!q || q->addPoint(0, point.value, index) != kResultOk) return nullptr;
        }
        tail.store(pos);
        // The SDK replaces a duplicate offset. Scheduled values win over
        // transient editor gestures for the same ID at the fragment start.
        for (uint32_t i = 0; i < b.points; ++i) {
            const auto& point = b.changes[i];
            if (point.stage != stage) continue;
            int32 index{};
            auto q = queueFor(point.id, index);
            if (!q || q->addPoint(point.offset, point.value, index) != kResultOk) return nullptr;
        }
        return &changes;
    }
};

struct StateStream final : MemoryStream {
    static constexpr int64 limit = 64 * 1024 * 1024;
    bool failed{}, consumed{};
    tresult PLUGIN_API read(void* data, int32 bytes, int32* received) override {
        const auto before = cursor;
        const auto result = MemoryStream::read(data, bytes, received);
        consumed |= result == kResultOk && cursor > before;
        return result;
    }
    tresult PLUGIN_API write(void* data, int32 bytes, int32* written) override {
        if (bytes < 0 || cursor < 0 || cursor > limit - bytes) {
            failed = true;
            return kInvalidArgument;
        }
        auto code = MemoryStream::write(data, bytes, written);
        failed |= code != kResultOk || allocationError;
        return code;
    }
    tresult PLUGIN_API seek(int64 offset, int32 mode, int64* result) override {
        const auto base = mode == kIBSeekSet ? 0 : mode == kIBSeekCur ? cursor : size;
        if ((mode != kIBSeekSet && mode != kIBSeekCur && mode != kIBSeekEnd)
            || offset < -base || offset > limit - base) {
            failed = true;
            return kInvalidArgument;
        }
        return MemoryStream::seek(offset, mode, result);
    }
};

bool equal(const StateStream& stream, State expected) {
    return !stream.failed && stream.getSize() == expected.size &&
        (!expected.size || !std::memcmp(stream.getData(), expected.data, expected.size));
}

bool validStates(State main, State ui) {
    return main.size <= StateStream::limit && ui.size <= StateStream::limit &&
        (main.data || (!main.size && !ui.data)) && (ui.data || !ui.size);
}

#ifdef _WIN32
// The worker already owns a COM STA. Native editors can also use OLE
// services such as drag and drop during controller or view construction.
// Balance S_OK and S_FALSE after all of this device's SDK objects are gone.
struct EditorApartment {
    HRESULT result = E_FAIL;
    ~EditorApartment() {
        if (SUCCEEDED(result)) OleUninitialize();
    }
};

#endif
struct Device {
#ifdef _WIN32
    EditorApartment apartment;
#endif
    Module::Ptr module;
#ifdef VELTO_ENABLE_ARA
    std::shared_ptr<velto_ara::Factory> araFactory;
#endif
    IPtr<Handler> handler = owned(new Handler);
    IPtr<Editor> editor = owned(new Editor);
    std::unique_ptr<PlugProvider> provider;
    IPtr<IComponent> component;
    IPtr<IEditController> controller;
    IPtr<IAudioProcessor> processor;
#ifdef VELTO_ENABLE_ARA
    // Destroy the graph while the role interfaces are still alive.
    std::unique_ptr<velto_ara::Document> document;

    int32_t bindAra(const AraClip& clip, State archive) {
        IPtr<ARA::IPlugInEntryPoint2> entry;
        if (auto error = araFactory->entry(component, entry)) return error;
        if (mode != kOffline && !controller) return velto_ara::BindingFailed;
        document = std::make_unique<velto_ara::Document>(*araFactory->api, clip);
        return document->open(*entry, mode == kOffline, archive);
    }
#endif
    // A new plan can release every previous voice before its first full packet.
    EventList events{4 * 256 + 128};
    Note held[128]{};
    bool active{}, processing{}, attached{};
    uint32_t rate{}, latency{}, tail{}, stage{};
    int32 mode{kRealtime};
    vst3_bus::Plan buses;
    std::thread::id worker{};
#ifdef _WIN32
    // Released with the rack, before this device's provider, module and STA.
    velto_vst3::CaptureVerifier<Device> captureVerifier;
#endif

    // The Rust gate serializes ready, process, stop and owner queries.
    bool onWorker() {
        const auto current = std::this_thread::get_id();
        if (worker == std::thread::id{} && current != handler->owner) worker = current;
        if (current == worker) return true;
        handler->fail(WrongThread);
        return false;
    }

    // Compare reported destinations for the channels the worker can feed.
    // Unsupported routing cannot certify an explicit routing-change request.
    bool routing(bool initial, bool requireEvidence) {
        size_t index = 0;
        auto check = [&](MediaType type, int32 bus, int32 channel) {
            RoutingInfo source{};
            source.mediaType = type;
            source.busIndex = bus;
            source.channel = channel;
            vst3_bus::Route actual{};
            actual.target.mediaType = -1;
            actual.target.busIndex = -1;
            actual.target.channel = -1;
            actual.result = component->getRoutingInfo(source, actual.target);
            if (actual.result == kResultOk && !buses.validTarget(actual.target)) return false;
            if (actual.result != kResultOk && actual.result != kNotImplemented &&
                actual.result != kResultFalse) return false;
            auto& old = buses.routes[index++];
            if (initial) {
                old = actual;
                return true;
            }
            if (actual.result != old.result) return false;
            if (actual.result != kResultOk) return !requireEvidence;
            return actual.target.mediaType == old.target.mediaType &&
                actual.target.busIndex == old.target.busIndex && actual.target.channel == old.target.channel;
        };
        for (uint32_t slot = 0; slot < buses.input.active; ++slot) {
            const auto bus = int32(buses.input.ids[slot]);
            for (int32 channel = 0; channel < 2; ++channel)
                if (!check(kAudio, bus, channel)) return false;
        }
        for (int32 channel = 0; channel < buses.midiChannels(); ++channel)
            if (!check(kEvent, 0, channel)) return false;
        return true;
    }

    // Called only on the controller owner, before publication or after the
    // processing thread has confirmed setProcessing(false) under the gate.
    vst3_bus::Result negotiate() {
        if (processing || !handler->onOwner()) return vst3_bus::ActivationFailed;
        if (active) {
            if (component->setActive(false) != kResultOk) return vst3_bus::ActivationFailed;
            active = false;
        }
        ProcessSetup setup{mode, kSample32, 128, double(rate)};
        if (auto error = buses.configure(*component, *processor, setup)) return error;
        if (component->setActive(true) != kResultOk) return vst3_bus::ActivationFailed;
        active = true;
        return buses.layout(*component, *processor);
    }

    // A state stream may change I/O without sending a restart notification.
    // Never resume or publish a checkpoint against a stale plan.
    bool checkConfiguration() {
        if (handler->fault || (handler->flags & fatalFlags)) return false;
        if (buses.layout(*component, *processor)) handler->fail(IoChanged);
        else if (!routing(false, (handler->flags & kRoutingInfoChanged) != 0))
            handler->fail(RoutingChanged);
        else if (processor->getLatencySamples() != latency || processor->getTailSamples() != tail)
            handler->fail(RecheckFailed);
        return !handler->fault && !(handler->flags & fatalFlags);
    }

    ~Device() {
        // Each vendor callback can throw, including while unwinding create.
        try { editor->close(); } catch (...) {}
        try { if (active) component->setActive(false); } catch (...) {}
        try { if (attached) controller->setComponentHandler(nullptr); } catch (...) {}
    }

    bool matches(const Handler::Point* points, uint32_t count) {
        for (uint32_t i = 0; i < count; ++i)
            if (!controller || controller->getParamNormalized(points[i].id) != points[i].value)
                return false;
        return true;
    }

    bool restore(State main, State ui, const Handler::Point* points = nullptr, uint32_t count = 0,
                 bool reusedVerifier = false) {
        if (!main.data) return !ui.data;
        // Feed private copies to the plugin. Readback compares against the
        // original input bytes even if the callee wrote into its stream.
        StateStream input;
        if (main.size && input.write(const_cast<uint8_t*>(main.data), main.size, nullptr) != kResultOk)
            return false;
        if (input.seek(0, IBStream::kIBSeekSet, nullptr) != kResultOk ||
            component->setState(&input) != kResultOk || input.failed) return false;
        // An unchanged readback alone could come from the previous capture.
        if (reusedVerifier && main.size && !input.consumed) return false;
        if (controller) {
            if (input.seek(0, IBStream::kIBSeekSet, nullptr) != kResultOk ||
                controller->setComponentState(&input) != kResultOk || input.failed) return false;
            if (!matches(points, count)) return false;
        }
        if (ui.data) {
            StateStream state;
            if (!controller || (ui.size && state.write(const_cast<uint8_t*>(ui.data), ui.size, nullptr) != kResultOk))
                return false;
            if (state.seek(0, IBStream::kIBSeekSet, nullptr) != kResultOk ||
                controller->setState(&state) != kResultOk || state.failed) return false;
            if (reusedVerifier && ui.size && !state.consumed) return false;
            StateStream readback;
            if (controller->getState(&readback) != kResultOk || !equal(readback, ui)) return false;
        }
        StateStream readback;
        return matches(points, count)
            && component->getState(&readback) == kResultOk && equal(readback, main);
    }

    bool initializeVerifier(Device& probe, const Device* live) {
        probe.provider = std::make_unique<PlugProvider>(module->getFactory(), provider->getClassInfo());
        if (!probe.provider->initialize()) return false;
        probe.component = probe.provider->getComponentPtr();
        probe.controller = probe.provider->getControllerPtr();
        if (!probe.component || probe.component == component ||
            (controller && probe.controller == controller)) return false;
        if (live && (probe.component == live->component || probe.controller == live->controller))
            return false;
#ifdef VELTO_ENABLE_ARA
        if (document) {
            // A verifier is a second companion instance. Restore its own
            // document before the first component/controller state call.
            velto_ara::Bytes archive;
            if (document->save(archive)) return false;
            probe.araFactory = araFactory;
            probe.mode = this->mode;
            probe.processor = U::cast<IAudioProcessor>(probe.component);
            if (!probe.processor || probe.processor == processor ||
                probe.bindAra(document->clip(), {archive.data(), uint32_t(archive.size())})) return false;
        }
#endif
        return true;
    }

    // Serialize only on the worker's owning thread. The detached provider
    // uses the already approved factory and never acquires a view or handler.
    int32_t capture(uint32_t mode, void* context, StateSink sink,
                    const Handler::Point* points = nullptr, uint32_t count = 0,
                    const Device* live = nullptr) {
        if (!handler->onOwner() || !sink || mode > 2 || handler->fault || (handler->flags & fatalFlags))
            return -1;
        if (mode != 2 && handler->blocked()) return 1;
        return velto_vst3::captureState(mode, handler->editing, handler->pending, pendingGestures,
            [&] { return readState(mode, context, sink, points, count, live); });
    }

    int32_t readState(uint32_t mode, void* context, StateSink sink,
                      const Handler::Point* points, uint32_t count, const Device* live) {
        StateStream main, ui;
        const auto saved = component->getState(&main);
        const auto code = saved == kResultOk && controller ? controller->getState(&ui) : kNotImplemented;
        if (!checkConfiguration() || saved != kResultOk) return -1;
        if (code != kResultOk && code != kNotImplemented) return -1;
        if (main.failed || ui.failed || (code != kResultOk && ui.getSize())) return -1;
        auto bytes = [](const MemoryStream& stream) {
            static const uint8_t empty{};
            auto data = reinterpret_cast<const uint8_t*>(stream.getData());
            return State{stream.getSize() ? data : &empty, uint32_t(stream.getSize())};
        };
        const auto a = bytes(main), b = code == kResultOk ? bytes(ui) : State{};
        if (mode != 2) {
            if (mode == 1) {
                points = &handler->latest;
                count = 1;
            }
            if (!matches(points, count)) return -1;
            velto_vst3::CaptureVerifier<Device> isolated;
            auto* verifier = &isolated;
#ifdef _WIN32
            // Mapped staging and ARA need a fresh processor or document.
            bool ordinary = !live;
#ifdef VELTO_ENABLE_ARA
            ordinary = ordinary && !document;
#endif
            if (ordinary) verifier = &captureVerifier;
#endif
            const auto initialize = [&](Device& probe) { return initializeVerifier(probe, live); };
            const auto verify = [&](Device& probe, bool reused) {
                if (!probe.restore(a, b, points, count, reused)) return false;
#ifdef VELTO_ENABLE_ARA
                if (probe.document && probe.document->failed()) return false;
#endif
                return true;
            };
            if (!verifier->verify(b.data != nullptr, initialize, verify) || !matches(points, count))
                return -1;
        }
#ifdef VELTO_ENABLE_ARA
        if (document && document->failed()) return -1;
#endif
        if (handler->fault || (handler->flags & fatalFlags) || (live && live->handler->blocked())) return -1;
        if (mode != 2 && handler->blocked()) return 1;
        if (sink(context, a, b) != 0) return -1;
        handler->tracking = true;
        return 0;
    }

    int32_t load(const char* path, const char* cid) {
        static HostApplication host;
        PluginContextFactory::instance().setPluginContext(&host);
        std::string error;
#ifdef _WIN32
        path = vst3_loader::forModule(path);
#endif
        module = Module::create(path, error);
        if (!module) return 1;
        auto& factory = module->getFactory();
        factory.setHostContext(&host);
        for (const auto& info : factory.classInfos()) {
            if (info.category() != kVstAudioEffectClass || info.ID().toString() != cid) continue;
            provider = std::make_unique<PlugProvider>(factory, info);
            break;
        }
        return provider ? 0 : 2;
    }

    int32_t initialize(const Device* live = nullptr) {
        if (!provider || !provider->initialize()) return 2;
        component = provider->getComponentPtr();
        controller = provider->getControllerPtr();
        if (!component) return 2;
        if (live && (!controller || component == live->component || controller == live->controller))
            return 2;
        processor = U::cast<IAudioProcessor>(component);
        if (live && processor == live->processor) return 2;
        if (!processor || processor->canProcessSampleSize(kSample32) != kResultOk) return 3;
        return 0;
    }

    int32_t prepare(uint32_t hz, State main, State ui, vst3_bus::Request request,
                    const Device* live = nullptr) {
        if (!restore(main, ui)) return 4;
        if (controller && controller->setComponentHandler(handler) != kResultOk) return 5;
        attached = controller != nullptr;
        const auto inputs = component->getBusCount(kAudio, kInput);
        const auto outputs = component->getBusCount(kAudio, kOutput);
        const auto eventInputs = component->getBusCount(kEvent, kInput);
        const auto eventOutputs = component->getBusCount(kEvent, kOutput);
        if (auto error = buses.prepare(inputs, outputs, eventInputs, eventOutputs, request)) return error;
        if (auto error = buses.layout(*component, *processor, true)) return error;
        if (live && (!buses.input.matches(live->buses.input) || !buses.output.matches(live->buses.output)))
            return vst3_bus::UnsupportedLayout;
        if (auto error = buses.allocateChannels()) return error;
        rate = hz;
        if (auto error = negotiate()) return error;
        latency = processor->getLatencySamples();
        tail = processor->getTailSamples();
        if (!routing(true, false)) return vst3_bus::InvalidDeclaration;
        // Startup already negotiated the requested buses. Keep every flag
        // for the owner's first inspection, including any activation fault.
        return 0;
    }

    int32_t process(Block& b, AuxBuffer* aux, uint32_t count) {
        if (!active || handler->blocked() || !buses.validPacket(aux, count) ||
            !b.frames || b.frames > 128 || b.count > 256 || b.points > 256) return 8;
        ProcessContext ctx{};
        const auto& time = b.contexts[stage];
        if (time.project < 0 || !std::isfinite(time.quarter) || !std::isfinite(time.bar) ||
            !(time.tempo > 0 && std::isfinite(time.tempo)) ||
            !time.numerator || !time.denominator || time.playing > 1 || b.cycling > 1 ||
            (b.cycling && !(b.cycle_start >= 0 && b.cycle_end > b.cycle_start))) return 8;
        ctx.sampleRate = rate;
        ctx.projectTimeSamples = time.project;
        ctx.continousTimeSamples = b.continuous;
        ctx.tempo = time.tempo;
        ctx.timeSigNumerator = time.numerator;
        ctx.timeSigDenominator = time.denominator;
        ctx.projectTimeMusic = time.quarter;
        ctx.barPositionMusic = time.bar;
        ctx.cycleStartMusic = b.cycle_start;
        ctx.cycleEndMusic = b.cycle_end;
        ctx.state = ProcessContext::kContTimeValid | ProcessContext::kTempoValid |
            ProcessContext::kTimeSigValid | ProcessContext::kProjectTimeMusicValid |
            ProcessContext::kBarPositionValid;
        if (time.playing) ctx.state |= ProcessContext::kPlaying;
        if (b.cycling) ctx.state |= ProcessContext::kCycleActive | ProcessContext::kCycleValid;
        const auto midi = buses.midiChannels();
        for (uint32_t i = 0; midi && i < b.count; ++i) {
            const auto& n = b.notes[i];
            if (n.id < 0 || n.slot >= 128 || n.offset >= b.frames || n.key > 127 ||
                n.channel >= midi || n.velocity > 127 || n.kind > Note::Expression ||
                n.bend < -8192 || n.bend > 8191 || n.pressure > 127 || n.slide > 127 ||
                (n.flags & ~(Note::Axes | Note::Fixed)) || !std::isfinite(n.quarter) ||
                (n.kind == Note::Off && n.flags) ||
                (n.kind == Note::Expression && !(n.flags & Note::Axes))) return 8;
        }
        for (uint32_t i = 0; i < b.points; ++i) {
            const auto& point = b.changes[i];
            if (point.stage == stage && (point.offset >= b.frames || point.id == kNoParamId ||
                !(point.value >= 0 && point.value <= 1))) return 8;
        }
        if (!processing) {
            if (processor->setProcessing(true) != kResultOk) return 8;
            processing = true;
            if (handler->blocked()) return 8;
        }
        events.clear();
        if (midi && b.continuous == 0) {
            for (auto& n : held) {
                if (n.kind != Note::On) continue;
                Event e{};
                e.type = Event::kNoteOffEvent;
                e.ppqPosition = time.quarter;
                e.noteOff.channel = n.channel;
                e.noteOff.pitch = n.key;
                e.noteOff.noteId = n.id;
                if (events.addEvent(e) != kResultOk) return 8;
                n.kind = Note::Off;
            }
        }
        for (uint32_t i = 0; midi && i < b.count; ++i) {
            const auto n = b.notes[i];
            auto& voice = held[n.slot];
            if (n.kind != Note::On && (voice.kind != Note::On || voice.id != n.id ||
                voice.channel != n.channel || voice.key != n.key)) continue;
            Event e{};
            e.sampleOffset = n.offset;
            e.ppqPosition = n.quarter;
            if (n.kind == Note::On) {
                if (voice.kind == Note::On) return 8;
                voice = n;
                e.type = Event::kNoteOnEvent;
                e.noteOn.channel = n.channel;
                e.noteOn.pitch = n.key;
                e.noteOn.noteId = n.id;
                e.noteOn.velocity = n.velocity / 127.f;
            } else if (n.kind == Note::Off) {
                voice.kind = Note::Off;
                e.type = Event::kNoteOffEvent;
                e.noteOff.channel = n.channel;
                e.noteOff.pitch = n.key;
                e.noteOff.noteId = n.id;
            }
            if (n.kind != Note::Expression && events.addEvent(e) != kResultOk) return 8;
            // Note expression must follow the attack, even at the same sample.
            auto expression = [&](NoteExpressionTypeID type, double value) {
                Event change{};
                change.type = Event::kNoteExpressionValueEvent;
                change.sampleOffset = n.offset;
                change.ppqPosition = n.quarter;
                change.noteExpressionValue.typeId = type;
                change.noteExpressionValue.noteId = n.id;
                change.noteExpressionValue.value = value;
                return events.addEvent(change) == kResultOk;
            };
            // The project maps 4096 bend units to a semitone. VST3 tuning
            // spans 240 semitones with 0.5 at the unmodified pitch.
            if ((n.flags & Note::Bend) &&
                !expression(kTuningTypeID, 0.5 + n.bend / (4096.0 * 240.0))) return 8;
            if (n.flags & Note::Pressure) {
                Event pressure{};
                pressure.type = Event::kPolyPressureEvent;
                pressure.sampleOffset = n.offset;
                pressure.ppqPosition = n.quarter;
                pressure.polyPressure.channel = n.channel;
                pressure.polyPressure.pitch = n.key;
                pressure.polyPressure.noteId = n.id;
                pressure.polyPressure.pressure = n.pressure / 127.f;
                if (events.addEvent(pressure) != kResultOk) return 8;
            }
            if ((n.flags & Note::Slide) && !expression(kBrightnessTypeID, n.slide / 127.0)) return 8;
        }
#ifdef VELTO_ENABLE_ARA
        if (document && document->failed()) return 8;
        if (!document)
#endif
            buses.readInputs(b, aux);
        ProcessData data{};
        data.processMode = mode;
        data.symbolicSampleSize = kSample32;
        data.numSamples = b.frames;
        data.numInputs = buses.input.count;
        data.inputs = buses.input.bind(true, b.frames);
#ifdef VELTO_ENABLE_ARA
        // ARA generates the clip. Supply a silent main bus even when the
        // caller has left the dry clip in the packet. No auxiliary inputs.
        if (document && buses.routableInputs()) {
            auto& input = data.inputs[0];
            for (int32 ch = 0; ch < input.numChannels; ++ch)
                std::fill_n(input.channelBuffers32[ch], b.frames, 0.f);
            input.silenceFlags = 3; // The connected main bus is negotiated as stereo.
        }
#endif
        data.numOutputs = buses.output.count;
        data.outputs = buses.output.bind(false, b.frames);
        data.inputEvents = midi ? &events : nullptr;
        data.inputParameterChanges = handler->drain(b, stage);
        if (!data.inputParameterChanges) return 8;
        data.processContext = &ctx;
        if (handler->blocked() || processor->process(data) != kResultOk || handler->blocked()) return 8;
#ifdef VELTO_ENABLE_ARA
        if (document && document->failed()) return 8;
#endif
        buses.writeOutputs(b, aux);
        return 0;
    }
};

int32_t create(const char* path, const char* cid, uint32_t rate, uint32_t stage, uint32_t offline,
               const uint32_t* input_ids, uint32_t input_count,
               const uint32_t* output_ids, uint32_t output_count,
               State main, State ui, void** result) try {
    if (!result) return 8;
    *result = nullptr;
    if (!path || !cid || stage >= 16 || offline > 1 || !rate) return 8;
    if (!validStates(main, ui)) return 4;
    const vst3_bus::Request request{{input_ids, input_count}, {output_ids, output_count}};
    if (auto error = vst3_bus::validate(request)) return error;
    auto device = std::make_unique<Device>();
#ifdef _WIN32
    if (!offline) device->apartment.result = OleInitialize(nullptr);
#endif
    device->stage = stage;
    device->mode = offline ? kOffline : kRealtime;
    if (auto err = device->load(path, cid)) return err;
    if (auto err = device->initialize()) return err;
    if (auto err = device->prepare(rate, main, ui, request)) return err;
    *result = device.release();
    return 0;
} catch (const std::bad_alloc&) { return vst3_bus::InsufficientStorage; }
catch (...) { return -1; }
int32_t parameter(void* ptr, int32_t index, Parameter* out) try {
    if (!ptr || (index != -1 && !out)) return -1;
    auto& d = *static_cast<Device*>(ptr);
    if (!d.handler->onOwner()) return -1;
    if (index == -1) {
        const auto count = d.controller ? d.controller->getParameterCount() : 0;
        return count < 0 ? -1 : count;
    }
    ParameterInfo info{};
    if (!d.controller || d.controller->getParameterInfo(index, info) != kResultOk ||
        info.stepCount < 0 || info.id == kNoParamId) return -1;
    out->id = info.id;
    out->steps = info.stepCount;
    out->automatable = (info.flags & ParameterInfo::kCanAutomate) &&
        !(info.flags & (ParameterInfo::kIsReadOnly | ParameterInfo::kIsHidden));
    out->value = d.controller->getParamNormalized(info.id);
    std::memcpy(out->title, info.title, sizeof(out->title));
    return 0;
} catch (...) {
    static_cast<Device*>(ptr)->handler->fail(Exception);
    return -2;
}
int32_t inspect(void* ptr, Query query, Status* status) try {
    if (!ptr || !status) return InvalidStatus;
    auto& d = *static_cast<Device*>(ptr);
    auto& h = *d.handler;
    if (!h.onOwner()) return WrongThread;
    if (query == Query::Reject) h.fail(InvalidStatus);
#ifdef VELTO_ENABLE_ARA
    if (d.document && !h.fault && query == Query::Poll) {
        d.document->poll();
        if (d.document->failed()) h.fail(ProcessingFailed);
    }
#endif
    status->flags = h.flags.load();
    if (const auto fault = h.fault.load()) return fault;
    status->latency = d.latency;
    status->tail = d.tail;
    status->audio_inputs = d.buses.routableInputs();
    status->instrument = status->audio_inputs == 0;
    status->audio_outputs = d.buses.output.count;
    status->processing = d.processing;
    if (query == Query::Poll) return Healthy;
    if (query == Query::View) {
        d.editor->inspect(*status);
        if (!status->open) {
            h.muted = true;
            if (h.editing) h.fail(InvalidGesture);
        }
        return h.fault.load();
    }
    if (query != Query::Refresh && query != Query::Recheck && query != Query::Negotiate)
        return InvalidStatus;
    if (d.processing && query != Query::Refresh) return RecheckFailed;
    // Claim only this batch. Notifications raised by the following SDK
    // calls stay pending for a bounded follow-up on the control thread.
    status->flags = h.flags.exchange(0);
    if (query == Query::Refresh) {
        if ((status->flags & kIoTitlesChanged) && d.buses.layout(*d.component, *d.processor))
            h.fail(IoChanged);
    } else {
        if (query == Query::Negotiate) {
            if (auto error = d.negotiate())
                h.fail(error == vst3_bus::ActivationFailed ? RecheckFailed : IoChanged);
        } else if (d.buses.layout(*d.component, *d.processor)) {
            h.fail(IoChanged);
        }
        if (const auto fault = h.fault.load()) return fault;
        if ((status->flags & (kRoutingInfoChanged | kIoChanged)) &&
            !d.routing(false, (status->flags & kRoutingInfoChanged) != 0)) {
            h.fail(RoutingChanged);
            return h.fault.load();
        }
        status->latency = d.processor->getLatencySamples();
        status->tail = d.processor->getTailSamples();
    }
    return h.fault.load();
} catch (...) {
    static_cast<Device*>(ptr)->handler->fail(Exception);
    return Exception;
}
int32_t editor(void* ptr, uint32_t op) try {
    auto& d = *static_cast<Device*>(ptr);
    if (!d.handler->onOwner()) return int32_t(EditorResult::WrongOwner);
    if (op == 1) {
#ifdef _WIN32
        if (FAILED(d.apartment.result)) return int32_t(EditorResult::Ole);
#endif
        const auto result = d.editor->open(d.controller);
#ifdef VELTO_ENABLE_ARA
        if (result == EditorResult::Ok && d.document) d.document->select();
#endif
        if (result == EditorResult::NativeException) d.handler->fail(Exception);
        if (result == EditorResult::Ok) d.handler->muted = false;
        return int32_t(result);
    }
    if (op == 2) {
        const auto result = d.editor->close();
        if (result == EditorResult::NativeException) d.handler->fail(Exception);
        d.handler->muted = true;
        if (d.handler->editing) d.handler->fail(InvalidGesture);
        return int32_t(result);
    }
    if (op == 3) return d.editor->focus() ? 0 : int32_t(EditorResult::Focus);
    return int32_t(EditorResult::InvalidAction);
} catch (...) {
    static_cast<Device*>(ptr)->handler->fail(Exception);
    return -1;
}
int32_t process(void* ptr, Block* block, AuxBuffer* aux, uint32_t count) try {
    if (!ptr) return ProcessingFailed;
    auto& device = *static_cast<Device*>(ptr);
    if (!device.onWorker()) return WrongThread;
    if (!block && (aux || count)) {
        device.handler->fail(ProcessingFailed);
        return ProcessingFailed;
    }
    if (block) {
        const auto code = device.process(*block, aux, count);
        if (code != 0) device.handler->fail(ProcessingFailed);
        return code;
    }
    if (device.processing) {
        device.processing = false;
        if (device.processor->setProcessing(false) != kResultOk) {
            device.handler->fail(ProcessingFailed);
            return ProcessingFailed;
        }
    }
    return 0;
} catch (...) {
    static_cast<Device*>(ptr)->handler->fail(ProcessingException);
    return ProcessingException;
}
int32_t ready(void* ptr) {
    if (!ptr) return 1;
    auto& d = *static_cast<Device*>(ptr);
    if (!d.onWorker()) return 1;
    if (d.active && !d.handler->blocked()) return 0;
    // The worker leaves the packet queued and lets other instances stop too.
    // No retries, waits, metadata requests or allocations on this path.
    if (d.processing) process(ptr, nullptr, nullptr, 0);
    return 1;
}
void release(void* ptr) { delete static_cast<Device*>(ptr); }
#ifdef _WIN32
void pump() noexcept { Editor::pump(pendingGestures); }
#else
void pump() noexcept {}
#endif
int32_t capture(void* ptr, uint32_t mode, void* context, StateSink sink) try {
    if (!ptr) return -1;
    return static_cast<Device*>(ptr)->capture(mode, context, sink);
} catch (...) {
    static_cast<Device*>(ptr)->handler->fail(Exception);
    return -1;
}
int32_t restore(void* ptr, State main, State ui) try {
    if (!ptr || !main.data || !validStates(main, ui)) return -1;
    auto& d = *static_cast<Device*>(ptr);
    auto& h = *d.handler;
    if (!h.onOwner() || h.blocked() || h.editing || h.pending) return -1;
    struct RestoreMute {
        Handler& handler;
        bool muted;
        ~RestoreMute() { handler.muted = muted; }
    } guard{h, h.muted};
    h.muted = true;
    if (!d.restore(main, ui)) {
        // setState can fail after partially applying its stream.
        h.fail(RecheckFailed);
        return -1;
    }
    if (!d.checkConfiguration()) return -1;
    h.tail.store(h.head.load());
    return 0;
} catch (...) {
    static_cast<Device*>(ptr)->handler->fail(Exception);
    return -1;
}
#ifdef _WIN32
void bindings(void* ptr, uint64_t epoch, const Shortcut* map, uint32_t count) noexcept {
    static_cast<Device*>(ptr)->editor->bindings(epoch, map, count);
}
#else
void bindings(void*, uint64_t, const Shortcut*, uint32_t) noexcept {}
#endif
}

// The launcher and engine inspect this export without loading the bridge.
extern "C" VELTO_EXPORT void velto_vst3_abi_9() {}

extern "C" VELTO_EXPORT const Api* velto_vst3_api() {
#ifdef _WIN32
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
#endif
    static const Api api{9, sizeof(Api), sizeof(Block), sizeof(Status), create, parameter, inspect, editor,
                         process, release, pump, capture, restore, bindings, ready};
    return &api;
}

#ifdef VELTO_ENABLE_ARA
// Invoked only by the approved single-module probe. Query the requested VST3
// component, never any of its siblings. Do not initialize ARA or create a
// controller, view, document, or processing setup during discovery.
extern "C" VELTO_EXPORT int32_t velto_vst3_ara_probe_v1(
    const char* path, const char* cid) try {
    if (!path || !*path || !cid || !*cid) return velto_ara::InvalidClip;
    auto device = std::make_unique<Device>();
    if (auto error = device->load(path, cid)) return error == 2 ? velto_ara::FactoryMismatch : error;
    const auto& factory = device->module->getFactory();
    const auto& target = device->provider->getClassInfo();
    if (auto error = velto_ara::Factory::find(factory, target, true, device->araFactory)) return error;
    auto component = factory.createInstance<IComponent>(target.ID());
    if (!component || component->initialize(PluginContextFactory::instance().getPluginContext()) != kResultOk)
        return 2;
    struct EndProbe {
        IComponent* component;
        ~EndProbe() { try { component->terminate(); } catch (...) {} }
    } guard{component};
    if (!U::cast<IAudioProcessor>(component)) return 2;
    IPtr<ARA::IPlugInEntryPoint2> entry;
    return device->araFactory->entry(component, entry);
} catch (const std::bad_alloc&) { return vst3_bus::InsufficientStorage; }
catch (...) { return -1; }

extern "C" VELTO_EXPORT int32_t velto_vst3_ara_create_v1(
    const char* path, const char* cid, uint32_t rate, uint32_t stage, uint32_t offline,
    State main, State ui, const AraClip* clip, State archive, void** result) try {
    if (!result) return velto_ara::InvalidClip;
    *result = nullptr;
    if (!path || !*path || !cid || !*cid || !rate || stage >= 16 || offline > 1 ||
        !clip || !velto_ara::validClip(*clip)) return velto_ara::InvalidClip;
    if (!validStates(main, ui)) return 4;
    if (archive.size > velto_ara::archiveLimit || bool(archive.data) != bool(archive.size))
        return velto_ara::ArchiveFailed;
    auto device = std::make_unique<Device>();
#ifdef _WIN32
    if (!offline) device->apartment.result = OleInitialize(nullptr);
#endif
    device->stage = stage;
    device->mode = offline ? kOffline : kRealtime;
    if (auto error = device->load(path, cid)) return error == 2 ? velto_ara::FactoryMismatch : error;
    if (auto error = velto_ara::Factory::find(device->module->getFactory(), device->provider->getClassInfo(),
                                             false, device->araFactory)) return error;
    if (auto error = device->initialize()) return error;
    if (auto error = device->bindAra(*clip, archive)) return error;
    // The companion has now bound exactly once. Only now may VST3 setState,
    // setActive or view creation run, including when restoring a saved clip.
    if (auto error = device->prepare(rate, main, ui, {})) return error;
    if (device->document->failed()) return velto_ara::SourceFailed;
    *result = device.release();
    return 0;
} catch (const std::bad_alloc&) { return vst3_bus::InsufficientStorage; }
catch (...) { return -1; }

extern "C" VELTO_EXPORT int32_t velto_vst3_ara_archive_v1(
    void* ptr, void* context, AraSink sink) try {
    if (!ptr || !sink) return velto_ara::InvalidClip;
    auto& d = *static_cast<Device*>(ptr);
    if (!d.handler->onOwner() || !d.document) return velto_ara::InvalidClip;
    if (d.document->failed()) return velto_ara::SourceFailed;
    if (d.handler->blocked() || d.handler->editing) return velto_ara::ArchiveFailed;
    velto_ara::Bytes bytes;
    if (auto error = d.document->save(bytes)) return error;
    if (d.handler->blocked() || d.handler->editing) return velto_ara::ArchiveFailed;
    return sink(context, {bytes.data(), uint32_t(bytes.size())}) == 0 ? 0 : velto_ara::ArchiveFailed;
} catch (const std::bad_alloc&) { return vst3_bus::InsufficientStorage; }
catch (...) {
    static_cast<Device*>(ptr)->handler->fail(Exception);
    return -1;
}
#endif

// Required alongside the ABI 9 table. Report the view's content-scale
// capability separately from whether its worker-owned frame can be placed.
extern "C" VELTO_EXPORT int32_t velto_vst3_editor_scale_v1(
    void* ptr, uint32_t dpi, float zoom) try {
    if (!ptr) return -1;
    auto& editor = static_cast<Device*>(ptr)->editor;
    if (!editor || !editor->window(0, 0)) return -1;
    return editor->scale(dpi, zoom);
} catch (...) { return -1; }

// Required alongside the ABI 9 table.
// Borrow only our own frame on its UI thread. Zero dimensions query without resizing.
extern "C" VELTO_EXPORT void* velto_vst3_editor_window_v2(
    void* ptr, uint32_t width, uint32_t height) try {
    return ptr ? static_cast<Device*>(ptr)->editor->window(width, height) : nullptr;
} catch (...) { return nullptr; }

// Optional exports alongside ABI 9.
extern "C" VELTO_EXPORT int32_t velto_vst3_version_v1(void* ptr, char* out, uint32_t size) try {
    const auto& version = static_cast<Device*>(ptr)->provider->getClassInfo().version();
    if (version.empty() || version.size() > size) return -1;
    std::memcpy(out, version.data(), version.size());
    return int32_t(version.size());
} catch (...) { return -1; }

#ifdef _WIN32
// The frame handle never crosses the worker boundary.
extern "C" VELTO_EXPORT int32_t velto_vst3_read_range_v1(
    void* ptr, const wchar_t* id, double minimum, double maximum, double* value) try {
    if (!ptr || !id || !value) return -1;
    auto& d = *static_cast<Device*>(ptr);
    return d.editor->readRange(id, minimum, maximum, *value) ? 0 : -1;
} catch (...) { return -1; }

#endif

// Use only the approved factory. A zero-sample parameter flush on a private
// processor leaves the live controller, its queue and the timeline untouched.
struct MappedParameter {
    uint32_t id, index;
    double value;
};
static_assert(sizeof(MappedParameter) == 16);
extern "C" VELTO_EXPORT int32_t velto_vst3_stage_v1(
    void* ptr, State main, State ui, const MappedParameter* edits, uint32_t count,
    void* context, StateSink sink) try {
    if (!ptr || !edits || !sink || !main.data || !validStates(main, ui)) return -1;
    auto& live = *static_cast<Device*>(ptr);
#ifdef VELTO_ENABLE_ARA
    // A zero-frame flush on an unbound processor cannot stage ARA edits.
    if (live.document) return -1;
#endif
    if (!live.handler->onOwner() || !count || count > 64 || !live.controller || live.handler->blocked() ||
        live.handler->editing || live.handler->pending || !live.handler->tracking) return -1;
    auto storage = std::make_unique<Device>();
    auto& staged = *storage;
    staged.module = live.module;
    staged.provider = std::make_unique<PlugProvider>(live.module->getFactory(), live.provider->getClassInfo());
    const vst3_bus::Request request{live.buses.input.auxiliary(), live.buses.output.auxiliary()};
    if (staged.initialize(&live) || staged.prepare(live.rate, main, ui, request, &live) ||
        staged.handler->blocked()) return -1;
    Handler::Point points[64]{};
    ParameterChanges changes{64};
    for (uint32_t i = 0; i < count; ++i) {
        const auto& edit = edits[i];
        ParameterInfo info{};
        int32 index{};
        if (edit.index > INT32_MAX || edit.id == kNoParamId || !(edit.value >= 0. && edit.value <= 1.) ||
            staged.controller->getParameterInfo(edit.index, info) != kResultOk ||
            info.id != edit.id || info.stepCount != 0 ||
            !(info.flags & ParameterInfo::kCanAutomate) ||
            (info.flags & (ParameterInfo::kIsReadOnly | ParameterInfo::kIsHidden)) ||
            staged.controller->setParamNormalized(edit.id, edit.value) != kResultOk) return -1;
        points[i] = {edit.id, edit.value};
        auto queue = changes.addParameterData(edit.id, index);
        if (!queue || queue->addPoint(0, edit.value, index) != kResultOk) return -1;
    }
    if (live.handler->blocked() || staged.handler->blocked() || !staged.checkConfiguration()) return -1;
    // Keep bus indices intact. The SDK permits zero channels during a flush.
    // This private plan has never processed a block. Its preallocated SDK
    // headers still have zero channels and share no memory with the live plan.
    ProcessData data{};
    data.processMode = kRealtime;
    data.symbolicSampleSize = kSample32;
    data.numInputs = staged.buses.input.count;
    data.numOutputs = staged.buses.output.count;
    data.inputs = staged.buses.input.buffers.get();
    data.outputs = staged.buses.output.buffers.get();
    data.inputParameterChanges = &changes;
    // Only this private thread may process the detached device. Join before
    // reading its state on the controller owner. Never use the live DSP queue.
    bool flushed = false;
    std::thread flush([&] {
        try {
            if (staged.handler->blocked() || staged.processor->setProcessing(true) != kResultOk) return;
            // Always stop on this thread after a successful start, even if the
            // zero-frame call throws or triggers a configuration change.
            try {
                flushed = !staged.handler->blocked() && staged.processor->process(data) == kResultOk;
            } catch (...) { flushed = false; }
            if (staged.processor->setProcessing(false) != kResultOk) flushed = false;
        } catch (...) { flushed = false; }
    });
    flush.join();
    if (!flushed || live.handler->blocked() || staged.handler->blocked()) return -1;
    return staged.capture(0, context, sink, points, count, &live);
} catch (...) { return -1; }
