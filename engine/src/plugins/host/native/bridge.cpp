#include "editor.h"
#include "public.sdk/source/common/memorystream.h"
#include "public.sdk/source/vst/hosting/eventlist.h"
#include "public.sdk/source/vst/hosting/hostclasses.h"
#include "public.sdk/source/vst/hosting/parameterchanges.h"
#include "public.sdk/source/vst/hosting/plugprovider.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivstprocesscontext.h"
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

// The UI producer can only publish bounded normalized values. State streams
// never enter the parameter queue or the shared processing buffers.
struct Handler final : U::Implements<U::Directly<IComponentHandler>> {
    struct Point { ParamID id; ParamValue value; };
    Point queue[128]{};
    std::atomic<uint32_t> head{}, tail{};
    std::atomic<bool> invalid{};
    ParameterChanges changes{128};
    const std::thread::id owner = std::this_thread::get_id();
    bool muted{true}, tracking{}, editing{}, changed{}, pending{};
    Point latest{};

    bool onOwner() {
        if (std::this_thread::get_id() == owner) return true;
        invalid = true;
        return false;
    }
    tresult reject() {
        invalid = true;
        return kResultFalse;
    }

    Handler() {
        // Allocate each input queue and its single offset-zero point here.
        int32 index{};
        for (uint32_t i = 0; i < 128; ++i)
            changes.addParameterData(i, index)->addPoint(0, 0., index);
        changes.clearQueue();
    }
    tresult PLUGIN_API beginEdit(ParamID id) override {
        if (!onOwner()) return kResultFalse;
        if (muted || !tracking) return kResultOk;
        if (editing || pending) return reject();
        latest.id = id;
        editing = true;
        changed = false;
        return kResultOk;
    }
    tresult PLUGIN_API endEdit(ParamID id) override {
        if (!onOwner()) return kResultFalse;
        if (muted || !tracking) return kResultOk;
        if (!editing || latest.id != id) return reject();
        editing = false;
        pending = changed;
        if (pending) ++pendingGestures;
        return kResultOk;
    }
    tresult PLUGIN_API performEdit(ParamID id, ParamValue value) override {
        if (!onOwner()) return kResultFalse;
        if (muted) return kResultOk;
        auto pos = head.load();
        if ((tracking && (!editing || latest.id != id)) || !(value >= 0 && value <= 1) || pos - tail.load() >= 128)
            return reject();
        latest.value = value;
        changed = true;
        queue[pos % 128] = {id, value};
        head.store(pos + 1);
        return kResultOk;
    }
    tresult PLUGIN_API restartComponent(int32 flags) override {
        if (flags & (kLatencyChanged | kIoChanged | kReloadComponent | kIoTitlesChanged))
            invalid.store(true);
        return kResultOk;
    }
    IParameterChanges* drain() {
        changes.clearQueue();
        auto pos = tail.load();
        auto end = head.load();
        for (; pos != end; ++pos) {
            const auto point = queue[pos % 128];
            int32 index{};
            auto q = changes.addParameterData(point.id, index);
            q->addPoint(0, point.value, index);
        }
        tail.store(pos);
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

struct Device {
    Module::Ptr module;
    IPtr<Handler> handler = owned(new Handler);
    IPtr<Editor> editor = owned(new Editor);
    std::unique_ptr<PlugProvider> provider;
    IPtr<IComponent> component;
    IPtr<IEditController> controller;
    IPtr<IAudioProcessor> processor;
    EventList events{256};
    Note held[128]{};
    bool instrument{}, midi{}, active{}, processing{};
    uint32_t rate{}, latency{};
    float in[2][128]{}, out[2][128]{};

    ~Device() {
        editor->close();
        if (active) component->setActive(false);
        if (controller) controller->setComponentHandler(nullptr);
    }

    bool restore(State main, State ui, const Handler::Point* point = nullptr) {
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
            if (point && controller->getParamNormalized(point->id) != point->value) return false;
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
        return (!point || (controller && controller->getParamNormalized(point->id) == point->value))
            && component->getState(&readback) == kResultOk && equal(readback, main);
    }

    // Serialize only on the worker's owning thread. The detached provider
    // uses the already approved factory and never acquires a view or handler.
    int32_t capture(uint32_t mode, void* context, StateSink sink) {
        if (handler->invalid) return -1;
        if (mode == 1 && !handler->pending) return 1;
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
            Device probe;
            probe.provider = std::make_unique<PlugProvider>(module->getFactory(), provider->getClassInfo());
            if (!probe.provider->initialize()) return -1;
            probe.component = probe.provider->getComponentPtr();
            probe.controller = probe.provider->getControllerPtr();
            if (!probe.component || probe.component == component ||
                (controller && probe.controller == controller)) return -1;
            const auto point = mode == 1 ? &handler->latest : nullptr;
            if (point && (!controller || controller->getParamNormalized(point->id) != point->value))
                return -1;
            if (!probe.restore(a, b, point)) return -1;
        }
        if (handler->invalid || sink(context, a, b) != 0) return -1;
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
        if (!provider || !provider->initialize()) return 2;
        component = provider->getComponentPtr();
        controller = provider->getControllerPtr();
        processor = U::cast<IAudioProcessor>(component);
        if (!processor || processor->canProcessSampleSize(kSample32) != kResultOk) return 3;
        if (!restore(main, ui)) return 4;
        if (controller && controller->setComponentHandler(handler) != kResultOk) return 5;
        int32 inputs = component->getBusCount(kAudio, kInput);
        instrument = inputs == 0;
        midi = component->getBusCount(kEvent, kInput) > 0;
        if ((instrument && !midi) || inputs < 0 || inputs > 1 ||
            component->getBusCount(kAudio, kOutput) != 1) return 6;
        SpeakerArrangement stereo = SpeakerArr::kStereo;
        if (processor->setBusArrangements(inputs ? &stereo : nullptr, inputs, &stereo, 1) != kResultOk ||
            component->activateBus(kAudio, kOutput, 0, true) != kResultOk ||
            (inputs && component->activateBus(kAudio, kInput, 0, true) != kResultOk) ||
            (midi && component->activateBus(kEvent, kInput, 0, true) != kResultOk)) return 6;
        rate = hz;
        ProcessSetup setup{kRealtime, kSample32, 128, double(rate)};
        if (processor->setupProcessing(setup) != kResultOk || component->setActive(true) != kResultOk)
            return 7;
        active = true;
        latency = processor->getLatencySamples();
        handler->invalid = false;
        return 0;
    }

    int32_t process(Block& b) {
        if (!b.frames || b.frames > 128 || b.count > 256 || handler->invalid) return 8;
        if (!processing) {
            if (processor->setProcessing(true) != kResultOk) return 8;
            processing = true;
        }
        ProcessContext ctx{};
        ctx.sampleRate = rate;
        ctx.projectTimeSamples = b.project;
        ctx.continousTimeSamples = b.continuous;
        ctx.tempo = b.tempo;
        ctx.timeSigNumerator = b.numerator;
        ctx.timeSigDenominator = b.denominator;
        ctx.projectTimeMusic = b.quarter;
        ctx.barPositionMusic = b.bar;
        ctx.cycleStartMusic = b.cycle_start;
        ctx.cycleEndMusic = b.cycle_end;
        ctx.state = ProcessContext::kContTimeValid | ProcessContext::kTempoValid |
            ProcessContext::kTimeSigValid | ProcessContext::kProjectTimeMusicValid |
            ProcessContext::kBarPositionValid;
        if (b.playing) ctx.state |= ProcessContext::kPlaying;
        if (b.cycling) ctx.state |= ProcessContext::kCycleActive | ProcessContext::kCycleValid;
        events.clear();
        if (midi && b.continuous == 0) {
            for (auto& n : held) {
                if (!n.on) continue;
                Event e{};
                e.type = Event::kNoteOffEvent;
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
            e.ppqPosition = ctx.projectTimeMusic + n.offset * ctx.tempo / (60 * ctx.sampleRate);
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
        for (uint32_t i = 0; i < b.frames; ++i) {
            in[0][i] = b.samples[i][0]; in[1][i] = b.samples[i][1];
            out[0][i] = out[1][i] = 0.f;
        }
        float* leftRightIn[] = {in[0], in[1]};
        float* leftRightOut[] = {out[0], out[1]};
        AudioBusBuffers input{}, output{};
        input.numChannels = output.numChannels = 2;
        input.channelBuffers32 = leftRightIn;
        output.channelBuffers32 = leftRightOut;
        ProcessData data{};
        data.processMode = kRealtime;
        data.symbolicSampleSize = kSample32;
        data.numSamples = b.frames;
        data.numInputs = instrument ? 0 : 1;
        data.inputs = instrument ? nullptr : &input;
        data.numOutputs = 1;
        data.outputs = &output;
        data.inputEvents = midi ? &events : nullptr;
        data.inputParameterChanges = handler->drain();
        data.processContext = &ctx;
        if (processor->process(data) != kResultOk) return 8;
        for (uint32_t i = 0; i < b.frames; ++i)
            for (int ch = 0; ch < 2; ++ch)
                b.samples[i][ch] = (output.silenceFlags & (1ull << ch)) ? 0.f : out[ch][i];
        return 0;
    }
};

int32_t create(const char* path, const char* cid, uint32_t rate, State main, State ui, void** result) try {
    auto device = std::make_unique<Device>();
    if (auto err = device->init(path, cid, rate, main, ui)) return err;
    *result = device.release();
    return 0;
} catch (...) { return -1; }
int32_t inspect(void* ptr, Status* status) try {
    auto& d = *static_cast<Device*>(ptr);
    if (d.handler->invalid) return 9;
    status->latency = d.latency;
    status->instrument = d.instrument;
    d.editor->inspect(*status);
    if (!status->open) {
        d.handler->muted = true;
        if (d.handler->editing) return 9;
    }
    return 0;
} catch (...) { return -1; }
int32_t editor(void* ptr, uint32_t op) try {
    auto& d = *static_cast<Device*>(ptr);
    if (op == 1) {
        if (!d.editor->open(d.controller)) return 10;
        d.handler->muted = false;
        return 0;
    }
    if (op == 2) {
        d.editor->close();
        d.handler->muted = true;
        if (d.handler->editing) d.handler->invalid = true;
        return 0;
    }
    return op == 3 && d.editor->focus() ? 0 : 10;
} catch (...) { return -1; }
int32_t process(void* ptr, Block* block) try {
    auto& device = *static_cast<Device*>(ptr);
    if (block) return device.process(*block);
    if (device.processing) {
        device.processing = false;
        device.processor->setProcessing(false);
    }
    return 0;
} catch (...) { return -1; }
void release(void* ptr) { delete static_cast<Device*>(ptr); }
void pump() noexcept { Editor::pump(pendingGestures); }
int32_t capture(void* ptr, uint32_t mode, void* context, StateSink sink) try {
    return static_cast<Device*>(ptr)->capture(mode, context, sink);
} catch (...) { return -1; }
int32_t restore(void* ptr, State main, State ui) try {
    auto& d = *static_cast<Device*>(ptr);
    auto& h = *d.handler;
    if (h.invalid || h.editing || h.pending) return -1;
    const bool muted = h.muted;
    h.muted = true;
    // The worker has exclusive access. Discard points from the old revision.
    h.tail.store(h.head.load());
    if (!d.restore(main, ui) || h.invalid) return -1;
    h.muted = muted;
    return 0;
} catch (...) { return -1; }
}

extern "C" __declspec(dllexport) const Api* velto_vst3_api() {
    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    static const Api api{2, sizeof(Api), sizeof(Block), sizeof(Status), create, inspect, editor,
                         process, release, pump, capture, restore};
    return &api;
}
