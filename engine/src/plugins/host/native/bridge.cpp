#include "editor.h"
#include "public.sdk/source/common/memorystream.h"
#include "public.sdk/source/vst/hosting/eventlist.h"
#include "public.sdk/source/vst/hosting/hostclasses.h"
#include "public.sdk/source/vst/hosting/parameterchanges.h"
#include "public.sdk/source/vst/hosting/plugprovider.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivstprocesscontext.h"
#include <ole2.h>
#include <atomic>
#include <cmath>
#include <cstring>
#include <memory>
#include <thread>

using namespace Steinberg;
using namespace Steinberg::Vst;
using Module = VST3::Hosting::Module;

namespace {
// Yield the message pump at the end of a gesture. A second queued gesture
// must never overwrite the first before the control thread can inspect it.
thread_local uint32_t pendingGestures{};

// ABI 7 passes the SDK bit set verbatim, including unsupported high bits.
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
            if (point.offset >= b.frames || !(point.value >= 0 && point.value <= 1)) return nullptr;
            auto q = queueFor(point.id, index);
            if (!q || q->addPoint(point.offset, point.value, index) != kResultOk) return nullptr;
        }
        return &changes;
    }
};

struct StateStream final : MemoryStream {
    static constexpr int64 limit = 64 * 1024 * 1024;
    bool failed{};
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

// The worker already owns a COM STA. Native editors can also use OLE
// services such as drag and drop during controller or view construction.
// Balance S_OK and S_FALSE after all of this device's SDK objects are gone.
struct EditorApartment {
    HRESULT result = E_FAIL;
    ~EditorApartment() {
        if (SUCCEEDED(result)) OleUninitialize();
    }
};

struct Device {
    EditorApartment apartment;
    Module::Ptr module;
    IPtr<Handler> handler = owned(new Handler);
    IPtr<Editor> editor = owned(new Editor);
    std::unique_ptr<PlugProvider> provider;
    IPtr<IComponent> component;
    IPtr<IEditController> controller;
    IPtr<IAudioProcessor> processor;
    // A new plan can release every previous voice before its first full packet.
    EventList events{256 + 128};
    Note held[128]{};
    bool instrument{}, midi{}, active{}, processing{}, attached{};
    uint32_t rate{}, latency{}, tail{}, stage{};
    int32 mode{kRealtime};
    int32 inputs{}, outputs{}, eventInputs{}, eventOutputs{};
    uint32_t inputMask{}, outputMask{};
    int32 inputTypes[kMaxAudioInputs]{}, outputTypes[kMaxAudioOutputs]{};
    struct Route {
        tresult result{};
        RoutingInfo target{};
    };
    Route routes[2 * kMaxAudioInputs + 16]{};
    float in[kMaxAudioInputs][2][128]{}, out[kMaxAudioOutputs][2][128]{};

    bool checkBuses(BusDirection direction, int32 count, uint32_t mask, bool activate, bool initial) {
        if (component->getBusCount(kAudio, direction) != count || (mask >> count)) return false;
        auto* types = direction == kInput ? inputTypes : outputTypes;
        for (int32 i = 0; i < count; ++i) {
            BusInfo info{};
            SpeakerArrangement layout{};
            if (component->getBusInfo(kAudio, direction, i, info) != kResultOk ||
                info.mediaType != kAudio || info.direction != direction || info.channelCount != 2 ||
                (i == 0 && info.busType != kMain) || (!initial && info.busType != types[i]) ||
                processor->getBusArrangement(direction, i, layout) != kResultOk ||
                layout != SpeakerArr::kStereo)
                return false;
            if (initial) types[i] = info.busType;
            if (activate && component->activateBus(kAudio, direction, i, (mask & (1u << i)) != 0) != kResultOk)
                return false;
        }
        return true;
    }

    bool sameCounts() {
        return component->getBusCount(kAudio, kInput) == inputs &&
            component->getBusCount(kAudio, kOutput) == outputs &&
            component->getBusCount(kEvent, kInput) == eventInputs &&
            component->getBusCount(kEvent, kOutput) == eventOutputs;
    }

    bool layout(bool activate, bool initial = false) {
        return sameCounts() && checkBuses(kInput, inputs, inputMask, activate, initial) &&
            checkBuses(kOutput, outputs, outputMask, activate, initial) &&
            (!activate || !midi || component->activateBus(kEvent, kInput, 0, true) == kResultOk);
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
            Route actual{};
            actual.result = component->getRoutingInfo(source, actual.target);
            auto& old = routes[index++];
            if (initial) {
                old = actual;
                return true;
            }
            if (actual.result != old.result) return false;
            if (actual.result != kResultOk)
                return !requireEvidence && (actual.result == kNotImplemented || actual.result == kResultFalse);
            return actual.target.mediaType == old.target.mediaType &&
                actual.target.busIndex == old.target.busIndex && actual.target.channel == old.target.channel;
        };
        for (int32 bus = 0; bus < inputs; ++bus) {
            if (!(inputMask & (1u << bus))) continue;
            for (int32 channel = 0; channel < 2; ++channel)
                if (!check(kAudio, bus, channel)) return false;
        }
        if (midi) {
            for (int32 channel = 0; channel < 16; ++channel)
                if (!check(kEvent, 0, channel)) return false;
        }
        return true;
    }

    // Called only on the controller owner, before publication or after the
    // processing thread has confirmed setProcessing(false) under the gate.
    Fault negotiate(bool initial) {
        if (processing) return RecheckFailed;
        if (active) {
            if (component->setActive(false) != kResultOk) return RecheckFailed;
            active = false;
        }
        if (!sameCounts()) return IoChanged;
        SpeakerArrangement ins[kMaxAudioInputs], outs[kMaxAudioOutputs];
        for (auto& arrangement : ins) arrangement = SpeakerArr::kStereo;
        for (auto& arrangement : outs) arrangement = SpeakerArr::kStereo;
        if (processor->setBusArrangements(inputs ? ins : nullptr, inputs, outs, outputs) != kResultOk ||
            !layout(true, initial)) return IoChanged;
        ProcessSetup setup{mode, kSample32, 128, double(rate)};
        if (processor->setupProcessing(setup) != kResultOk || component->setActive(true) != kResultOk)
            return RecheckFailed;
        active = true;
        return layout(false) ? Healthy : IoChanged;
    }

    ~Device() {
        editor->close();
        if (active) component->setActive(false);
        if (attached) controller->setComponentHandler(nullptr);
    }

    bool matches(const Handler::Point* points, uint32_t count) {
        for (uint32_t i = 0; i < count; ++i)
            if (!controller || controller->getParamNormalized(points[i].id) != points[i].value)
                return false;
        return true;
    }

    bool restore(State main, State ui, const Handler::Point* points = nullptr, uint32_t count = 0) {
        if (!main.data) return !ui.data;
        // Feed private copies to the plugin. Readback compares against the
        // original input bytes even if the callee wrote into its stream.
        MemoryStream input;
        if (main.size && input.write(const_cast<uint8_t*>(main.data), main.size, nullptr) != kResultOk)
            return false;
        input.seek(0, IBStream::kIBSeekSet, nullptr);
        if (component->setState(&input) != kResultOk) return false;
        if (controller) {
            input.seek(0, IBStream::kIBSeekSet, nullptr);
            if (controller->setComponentState(&input) != kResultOk) return false;
            if (!matches(points, count)) return false;
        }
        if (ui.data) {
            MemoryStream state;
            if (!controller || (ui.size && state.write(const_cast<uint8_t*>(ui.data), ui.size, nullptr) != kResultOk))
                return false;
            state.seek(0, IBStream::kIBSeekSet, nullptr);
            if (controller->setState(&state) != kResultOk) return false;
            StateStream readback;
            if (controller->getState(&readback) != kResultOk || !equal(readback, ui)) return false;
        }
        StateStream readback;
        return matches(points, count)
            && component->getState(&readback) == kResultOk && equal(readback, main);
    }

    // Serialize only on the worker's owning thread. The detached provider
    // uses the already approved factory and never acquires a view or handler.
    int32_t capture(uint32_t mode, void* context, StateSink sink,
                    const Handler::Point* points = nullptr, uint32_t count = 0,
                    const Device* live = nullptr) {
        if (handler->fault || (handler->flags & fatalFlags)) return -1;
        if (mode == 1 && handler->blocked()) return 1;
        if (mode == 1 && !handler->pending) return 1;
        if (mode == 0 && (handler->editing || handler->pending)) return 1;
        if (handler->editing || (mode != 1 && handler->pending)) return -1;
        StateStream main, ui;
        if (component->getState(&main) != kResultOk) return -1;
        const auto code = controller ? controller->getState(&ui) : kNotImplemented;
        if (code != kResultOk && code != kNotImplemented) return -1;
        if (main.failed || ui.failed || (code != kResultOk && ui.getSize())) return -1;
        auto bytes = [](const MemoryStream& stream) {
            static const uint8_t empty{};
            auto data = reinterpret_cast<const uint8_t*>(stream.getData());
            return State{stream.getSize() ? data : &empty, uint32_t(stream.getSize())};
        };
        const auto a = bytes(main), b = code == kResultOk ? bytes(ui) : State{};
        if (mode != 2) {
            auto storage = std::make_unique<Device>();
            auto& probe = *storage;
            probe.provider = std::make_unique<PlugProvider>(module->getFactory(), provider->getClassInfo());
            if (!probe.provider->initialize()) return -1;
            probe.component = probe.provider->getComponentPtr();
            probe.controller = probe.provider->getControllerPtr();
            if (!probe.component || probe.component == component ||
                (controller && probe.controller == controller)) return -1;
            if (live && (probe.component == live->component || probe.controller == live->controller))
                return -1;
            if (mode == 1) {
                points = &handler->latest;
                count = 1;
            }
            if (!matches(points, count) || !probe.restore(a, b, points, count)) return -1;
        }
        if (handler->fault || (handler->flags & fatalFlags) || sink(context, a, b) != 0) return -1;
        handler->tracking = true;
        if (handler->pending) --pendingGestures;
        handler->pending = false;
        return 0;
    }

    int32_t init(const char* path, const char* cid, uint32_t hz, State main, State ui) {
        static HostApplication host;
        PluginContextFactory::instance().setPluginContext(&host);
        std::string error;
        module = Module::create(path, error);
        if (!module) return 1;
        auto& factory = module->getFactory();
        factory.setHostContext(&host);
        for (const auto& info : factory.classInfos()) {
            if (info.category() != kVstAudioEffectClass || info.ID().toString() != cid) continue;
            provider = std::make_unique<PlugProvider>(factory, info);
            break;
        }
        return prepare(hz, main, ui);
    }

    int32_t prepare(uint32_t hz, State main, State ui, const Device* live = nullptr) {
        if (!provider || !provider->initialize()) return 2;
        component = provider->getComponentPtr();
        controller = provider->getControllerPtr();
        if (live && (!controller || component == live->component || controller == live->controller))
            return 2;
        processor = U::cast<IAudioProcessor>(component);
        if (!processor || processor->canProcessSampleSize(kSample32) != kResultOk) return 3;
        if (!restore(main, ui)) return 4;
        if (controller && controller->setComponentHandler(handler) != kResultOk) return 5;
        attached = controller != nullptr;
        inputs = component->getBusCount(kAudio, kInput);
        outputs = component->getBusCount(kAudio, kOutput);
        instrument = inputs == 0;
        eventInputs = component->getBusCount(kEvent, kInput);
        eventOutputs = component->getBusCount(kEvent, kOutput);
        if (eventInputs < 0 || eventOutputs < 0) return 6;
        midi = eventInputs > 0;
        if (inputs < 0 || inputs > kMaxAudioInputs || outputs < 1 || outputs > kMaxAudioOutputs)
            return 11;
        if (inputMask >> inputs) return 12;
        if (outputMask >> outputs) return 13;
        if (instrument && !midi) return 6;
        if (inputs) inputMask |= 1;
        outputMask |= 1;
        rate = hz;
        const auto result = negotiate(true);
        if (result != Healthy) return result == IoChanged ? 6 : 7;
        latency = processor->getLatencySamples();
        tail = processor->getTailSamples();
        routing(true, false);
        // Startup already negotiated the requested buses. Keep every flag
        // for the owner's first inspection, including any activation fault.
        return 0;
    }

    int32_t process(Block& b) {
        if (!b.frames || b.frames > 128 || b.count > 256 || b.points > 256 || handler->blocked()) return 8;
        if (!processing) {
            if (processor->setProcessing(true) != kResultOk) return 8;
            processing = true;
        }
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
        events.clear();
        if (midi && b.continuous == 0) {
            for (auto& n : held) {
                if (!n.on) continue;
                Event e{};
                e.type = Event::kNoteOffEvent;
                e.ppqPosition = time.quarter;
                e.noteOff.channel = n.channel;
                e.noteOff.pitch = n.key;
                e.noteOff.noteId = n.id;
                if (events.addEvent(e) != kResultOk) return 8;
                n.on = 0;
            }
        }
        for (uint32_t i = 0; midi && i < b.count; ++i) {
            const auto n = b.notes[i];
            if (n.id < 0 || n.id >= 128) return 8;
            held[n.id] = n;
            if (n.offset >= b.frames || n.key > 127 || n.channel >= 16 || n.velocity > 127) return 8;
            Event e{};
            e.sampleOffset = n.offset;
            e.ppqPosition = n.quarter;
            if (n.on) {
                e.type = Event::kNoteOnEvent;
                e.noteOn.channel = n.channel;
                e.noteOn.pitch = n.key;
                e.noteOn.noteId = n.id;
                e.noteOn.velocity = n.velocity / 127.f;
            } else {
                e.type = Event::kNoteOffEvent;
                e.noteOff.channel = n.channel;
                e.noteOff.pitch = n.key;
                e.noteOff.noteId = n.id;
            }
            if (events.addEvent(e) != kResultOk) return 8;
        }
        AudioBusBuffers input[kMaxAudioInputs]{}, output[kMaxAudioOutputs]{};
        float* inputChannels[kMaxAudioInputs][2]{};
        float* outputChannels[kMaxAudioOutputs][2]{};
        for (int32 bus = 0; bus < inputs; ++bus) {
            input[bus].numChannels = 2;
            input[bus].channelBuffers32 = inputChannels[bus];
            if (!(inputMask & (1u << bus))) continue;
            const auto src = bus ? b.aux[bus - 1] : b.samples;
            for (int ch = 0; ch < 2; ++ch) {
                inputChannels[bus][ch] = in[bus][ch];
                for (uint32_t i = 0; i < b.frames; ++i) in[bus][ch][i] = src[i][ch];
            }
        }
        for (int32 bus = 0; bus < outputs; ++bus) {
            output[bus].numChannels = 2;
            output[bus].channelBuffers32 = outputChannels[bus];
            if (!(outputMask & (1u << bus))) continue;
            for (int ch = 0; ch < 2; ++ch) {
                outputChannels[bus][ch] = out[bus][ch];
                std::memset(out[bus][ch], 0, b.frames * sizeof(float));
            }
        }
        ProcessData data{};
        data.processMode = mode;
        data.symbolicSampleSize = kSample32;
        data.numSamples = b.frames;
        data.numInputs = inputs;
        data.inputs = instrument ? nullptr : input;
        data.numOutputs = outputs;
        data.outputs = output;
        data.inputEvents = midi ? &events : nullptr;
        data.inputParameterChanges = handler->drain(b, stage);
        if (!data.inputParameterChanges) return 8;
        data.processContext = &ctx;
        if (processor->process(data) != kResultOk || handler->blocked()) return 8;
        // Never echo a sidechain to a missing or inactive output.
        for (int bus = 0; bus < kMaxAudioOutputs; ++bus) {
            auto dst = bus ? b.aux[bus - 1] : b.samples;
            if (!(outputMask & (1u << bus))) {
                std::memset(dst, 0, b.frames * sizeof(*dst));
                continue;
            }
            for (uint32_t i = 0; i < b.frames; ++i)
                for (int ch = 0; ch < 2; ++ch)
                    dst[i][ch] = (output[bus].silenceFlags & (1ull << ch))
                        ? 0.f : out[bus][ch][i];
        }
        return 0;
    }
};

int32_t create(const char* path, const char* cid, uint32_t rate, uint32_t stage, uint32_t offline,
               uint32_t inputMask, uint32_t outputMask,
               State main, State ui, void** result) try {
    if (stage >= 16) return 8;
    if ((inputMask & 1u) || (inputMask >> kMaxAudioInputs)) return 12;
    if ((outputMask & 1u) || (outputMask >> kMaxAudioOutputs)) return 13;
    auto device = std::make_unique<Device>();
    if (!offline) device->apartment.result = OleInitialize(nullptr);
    device->stage = stage;
    device->inputMask = inputMask;
    device->outputMask = outputMask;
    device->mode = offline ? kOffline : kRealtime;
    if (auto err = device->init(path, cid, rate, main, ui)) return err;
    *result = device.release();
    return 0;
} catch (...) { return -1; }
int32_t parameter(void* ptr, int32_t index, Parameter* out) try {
    auto& d = *static_cast<Device*>(ptr);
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
    auto& d = *static_cast<Device*>(ptr);
    auto& h = *d.handler;
    if (!h.onOwner()) return WrongThread;
    if (query == Query::Reject) h.fail(InvalidStatus);
    status->flags = h.flags.load();
    if (const auto fault = h.fault.load()) return fault;
    status->latency = d.latency;
    status->tail = d.tail;
    status->instrument = d.instrument;
    status->audio_inputs = d.inputs;
    status->audio_outputs = d.outputs;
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
    // Claim only this batch. Notifications raised by the following SDK
    // calls stay pending for a bounded follow-up on the control thread.
    status->flags = h.flags.exchange(0);
    if (query == Query::Refresh) {
        if ((status->flags & kIoTitlesChanged) && !d.layout(false)) return IoChanged;
    } else {
        if (d.processing) return RecheckFailed;
        if (query == Query::Negotiate) {
            if (auto fault = d.negotiate(false)) return fault;
        } else if (!d.layout(false)) {
            return IoChanged;
        }
        if ((status->flags & (kRoutingInfoChanged | kIoChanged)) &&
            !d.routing(false, (status->flags & kRoutingInfoChanged) != 0)) return RoutingChanged;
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
        if (FAILED(d.apartment.result)) return int32_t(EditorResult::Ole);
        const auto result = d.editor->open(d.controller);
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
int32_t process(void* ptr, Block* block) try {
    auto& device = *static_cast<Device*>(ptr);
    if (block) {
        const auto code = device.process(*block);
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
    auto& d = *static_cast<Device*>(ptr);
    if (!d.handler->blocked()) return 0;
    // The worker leaves the packet queued and lets other instances stop too.
    // No retries, waits, metadata requests or allocations on this path.
    if (d.processing) process(ptr, nullptr);
    return 1;
}
void release(void* ptr) { delete static_cast<Device*>(ptr); }
void pump() noexcept { Editor::pump(pendingGestures); }
int32_t capture(void* ptr, uint32_t mode, void* context, StateSink sink) try {
    return static_cast<Device*>(ptr)->capture(mode, context, sink);
} catch (...) {
    static_cast<Device*>(ptr)->handler->fail(Exception);
    return -1;
}
int32_t restore(void* ptr, State main, State ui) try {
    auto& d = *static_cast<Device*>(ptr);
    auto& h = *d.handler;
    if (h.blocked() || h.editing || h.pending) return -1;
    const bool muted = h.muted;
    h.muted = true;
    // The worker has exclusive access. Discard points from the old revision.
    h.tail.store(h.head.load());
    const bool restored = d.restore(main, ui);
    h.muted = muted;
    return restored && !h.fault && !(h.flags & fatalFlags) ? 0 : -1;
} catch (...) {
    static_cast<Device*>(ptr)->handler->fail(Exception);
    return -1;
}
void bindings(void* ptr, uint64_t epoch, const Shortcut* map, uint32_t count) noexcept {
    static_cast<Device*>(ptr)->editor->bindings(epoch, map, count);
}
}

// The launcher and engine inspect this export without loading the bridge.
extern "C" __declspec(dllexport) void velto_vst3_abi_7() {}

extern "C" __declspec(dllexport) const Api* velto_vst3_api() {
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    static const Api api{7, sizeof(Api), sizeof(Block), sizeof(Status), create, parameter, inspect, editor,
                         process, release, pump, capture, restore, bindings, ready};
    return &api;
}

// Required alongside the ABI 7 table. Report the view's content-scale
// capability separately from whether its worker-owned frame can be placed.
extern "C" __declspec(dllexport) int32_t velto_vst3_editor_scale_v1(
    void* ptr, uint32_t dpi, float zoom) try {
    if (!ptr) return -1;
    auto& editor = static_cast<Device*>(ptr)->editor;
    if (!editor || !editor->window(0, 0)) return -1;
    return editor->scale(dpi, zoom);
} catch (...) { return -1; }

// Required alongside the ABI 7 table.
// Borrow only our own frame on its UI thread. Zero dimensions query without resizing.
extern "C" __declspec(dllexport) HWND velto_vst3_editor_window_v2(
    void* ptr, uint32_t width, uint32_t height) try {
    return ptr ? static_cast<Device*>(ptr)->editor->window(width, height) : nullptr;
} catch (...) { return nullptr; }

// Optional exports alongside ABI 7.
extern "C" __declspec(dllexport) int32_t velto_vst3_version_v1(void* ptr, char* out, uint32_t size) try {
    const auto& version = static_cast<Device*>(ptr)->provider->getClassInfo().version();
    if (version.empty() || version.size() > size) return -1;
    std::memcpy(out, version.data(), version.size());
    return int32_t(version.size());
} catch (...) { return -1; }

// The frame handle never crosses the worker boundary.
extern "C" __declspec(dllexport) int32_t velto_vst3_read_range_v1(
    void* ptr, const wchar_t* id, double minimum, double maximum, double* value) try {
    if (!ptr || !id || !value) return -1;
    auto& d = *static_cast<Device*>(ptr);
    return d.editor->readRange(id, minimum, maximum, *value) ? 0 : -1;
} catch (...) { return -1; }

// Use only the approved factory. A zero-sample parameter flush on a private
// processor leaves the live controller, its queue and the timeline untouched.
struct MappedParameter {
    uint32_t id, index;
    double value;
};
static_assert(sizeof(MappedParameter) == 16);
extern "C" __declspec(dllexport) int32_t velto_vst3_stage_v1(
    void* ptr, State main, State ui, const MappedParameter* edits, uint32_t count,
    void* context, StateSink sink) try {
    auto& live = *static_cast<Device*>(ptr);
    if (!count || count > 64 || !main.data || !live.controller || live.handler->blocked() ||
        live.handler->editing || live.handler->pending || !live.handler->tracking) return -1;
    auto storage = std::make_unique<Device>();
    auto& staged = *storage;
    staged.module = live.module;
    staged.provider = std::make_unique<PlugProvider>(live.module->getFactory(), live.provider->getClassInfo());
    staged.inputMask = live.inputMask;
    staged.outputMask = live.outputMask;
    if (staged.prepare(live.rate, main, ui, &live) || staged.handler->blocked()) return -1;
    Handler::Point points[64]{};
    ParameterChanges changes{64};
    for (uint32_t i = 0; i < count; ++i) {
        const auto& edit = edits[i];
        ParameterInfo info{};
        int32 index{};
        if (!(edit.value >= 0. && edit.value <= 1.) ||
            staged.controller->getParameterInfo(edit.index, info) != kResultOk ||
            info.id != edit.id || info.stepCount != 0 ||
            !(info.flags & ParameterInfo::kCanAutomate) ||
            (info.flags & (ParameterInfo::kIsReadOnly | ParameterInfo::kIsHidden)) ||
            staged.controller->setParamNormalized(edit.id, edit.value) != kResultOk) return -1;
        points[i] = {edit.id, edit.value};
        auto queue = changes.addParameterData(edit.id, index);
        if (!queue || queue->addPoint(0, edit.value, index) != kResultOk) return -1;
    }
    // Keep bus indices intact. The SDK permits zero channels during a flush.
    AudioBusBuffers inputs[kMaxAudioInputs]{}, outputs[kMaxAudioOutputs]{};
    ProcessData data{};
    data.processMode = kRealtime;
    data.symbolicSampleSize = kSample32;
    data.numInputs = staged.inputs;
    data.numOutputs = staged.outputs;
    data.inputs = inputs;
    data.outputs = outputs;
    data.inputParameterChanges = &changes;
    // Only this private thread may process the detached device. Join before
    // reading its state on the controller owner. Never use the live DSP queue.
    bool flushed = false;
    std::thread flush([&] {
        try {
            if (staged.processor->setProcessing(true) != kResultOk) return;
            const auto result = staged.processor->process(data);
            flushed = staged.processor->setProcessing(false) == kResultOk && result == kResultOk;
        } catch (...) { flushed = false; }
    });
    flush.join();
    if (!flushed || live.handler->blocked() || staged.handler->blocked()) return -1;
    return staged.capture(0, context, sink, points, count, &live);
} catch (...) { return -1; }
