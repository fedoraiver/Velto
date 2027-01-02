// Only declaration records and private memory. No vendor object, window,
// processing call, audio device or file is involved.
#include "bus_plan.h"
#undef NDEBUG
#include <cassert>
#include <type_traits>

using namespace vst3_bus;

namespace {
using namespace Steinberg::Vst;

using Create = int32_t (*)(const char*, const char*, uint32_t, uint32_t, uint32_t,
                           const uint32_t*, uint32_t, const uint32_t*, uint32_t, State, State, void**);
using Process = int32_t (*)(void*, Block*, float (*)[128][2], uint32_t);
static_assert(std::is_same_v<decltype(Api::create), Create>);
static_assert(std::is_same_v<decltype(Api::process), Process>);
static_assert(UnsupportedLayout == 6 && ActivationFailed == 7 && InvalidDeclaration == 11 &&
              InvalidInput == 12 && InvalidOutput == 13 && InsufficientStorage == 14);

BusInfo audio(int32_t channels) {
    BusInfo info{};
    info.mediaType = kAudio;
    info.busType = kMain;
    info.channelCount = channels;
    return info;
}

void sparseBusSelection() {
    uint32_t inputs[]{2, 63}, outputs[]{31};
    Plan plan;
    assert(plan.prepare(64, 32, 1, 0, {{inputs, 2}, {outputs, 1}}) == Ok);
    inputs[1] = outputs[0] = 1;
    assert(plan.input.active == 3 && plan.output.active == 2 && plan.slotCount() == 2);
    assert(plan.input.ids[0] == 0 && plan.input.ids[1] == 2 && plan.input.ids[2] == 63);
    assert(plan.output.ids[0] == 0 && plan.output.ids[1] == 31);
    assert(plan.input.buses[0].enabled && !plan.input.buses[1].enabled);
    assert(plan.output.buses[31].enabled && !plan.output.buses[30].enabled);
    AuxBuffer aux[2]{};
    assert(!plan.validPacket(nullptr, 2) && !plan.validPacket(aux, 1));
    assert(plan.validPacket(aux, 2) && !plan.validPacket(aux, 63));

    for (uint32_t i = 0; i < plan.input.count; ++i)
        assert(plan.input.describe(i, audio(1), 1, &plan.budget) == Ok);
    for (uint32_t i = 0; i < plan.output.count; ++i)
        assert(plan.output.describe(i, audio(2), 3, &plan.budget) == Ok);
    assert(plan.input.channels == 67 && plan.output.channels == 64);
    assert(plan.input.buses[1].channels == 1 && plan.input.buses[1].silenceMask() == 1);
    assert(plan.input.buses[63].channels == 2 && plan.input.buses[63].silenceMask() == 0);
    assert(plan.output.buses[31].first == 62 && plan.output.buses[30].first == 60);
    assert(plan.budget.remaining == Budget::limit - sizeof(Plan) - 96 * busBytes - 5 * sizeof(uint32_t)
           - sizeof(EventBus) - 22 * sizeof(Route) - 131 * channelBytes);
    auto* requested = plan.output.requested();
    requested[31] = 0;
    assert(plan.output.requested()[31] == Steinberg::Vst::SpeakerArr::kStereo);

    Plan detached;
    assert(detached.prepare(64, 32, 1, 0,
        {plan.input.auxiliary(), plan.output.auxiliary()}) == Ok);
    assert(detached.input.ids.get() != plan.input.ids.get() && detached.input.ids[2] == 63);
    assert(detached.output.ids[1] == 31);

    assert(plan.allocateChannels() == Ok);
    // Tags distinguish buffer addresses and test compact ordering. Deliberately
    // corrupt writable headers, pointer tables and inactive input memory.
    Block block{};
    block.frames = 2;
    block.samples[1][0] = 1;
    aux[0][1][0] = 2;
    aux[1][0][1] = 3;
    aux[1][2][1] = 4;
    plan.readInputs(block, aux);
    auto* in = plan.input.bind(true, block.frames);
    auto* out = plan.output.bind(false, block.frames);
    assert(in[0].channelBuffers32[0][1] == 1 && in[2].channelBuffers32[0][1] == 2);
    assert(in[63].channelBuffers32[1][0] == 3 && in[1].silenceFlags == 1);
    assert(out[0].channelBuffers32[0] != in[0].channelBuffers32[0]);
    assert(out[30].channelBuffers32[0] != out[30].channelBuffers32[1]);
    assert(out[30].channelBuffers32[0] != out[29].channelBuffers32[0]);
    assert(out[30].channelBuffers32[1] != out[31].channelBuffers32[0]);
    out[0].channelBuffers32[0][0] = 5;
    out[30].channelBuffers32[0][0] = 6;
    out[31].channelBuffers32[0][0] = 7;
    out[31].channelBuffers32[1][0] = 8;
    out[31].silenceFlags = 2;
    out[31].channelBuffers32[0] = nullptr;
    out[31].channelBuffers32 = nullptr;
    out[31].numChannels = 0;
    in[1].channelBuffers32[0][1] = 9;
    plan.writeOutputs(block, aux);
    assert(block.samples[0][0] == 5 && aux[0][0][0] == 7 && aux[0][0][1] == 0);
    assert(aux[0][1][0] == 0 && aux[1][0][1] == 0 && aux[1][2][1] == 4);
    assert(in[63].channelBuffers32[1][0] == 3);
    plan.input.bind(true, block.frames);
    plan.output.bind(false, block.frames);
    assert(in[1].channelBuffers32[0][1] == 0 && out[31].numChannels == 2);
    assert(out[31].channelBuffers32[0] == plan.output.planes[62].data());
    assert(out[31].channelBuffers32[0][0] == 0 && out[31].silenceFlags == 0);
}

void declarationAndSelectionErrors() {
    assert(Plan{}.prepare(-1, 1, 0, 0, {}) == InvalidDeclaration);
    assert(Plan{}.prepare(0, 0, 1, 0, {}) == InvalidDeclaration);
    assert(Plan{}.prepare(1, 1, -1, 0, {}) == InvalidDeclaration);
    assert(Plan{}.prepare(1, 1, 0, -1, {}) == InvalidDeclaration);
    assert(Plan{}.prepare(0, 1, 0, 0, {}) == UnsupportedLayout);
    uint32_t zero[]{0}, duplicate[]{1, 1}, unsorted[]{3, 2}, outside[]{32}, huge[]{UINT32_MAX};
    assert(Plan{}.prepare(4, 32, 0, 0, {{nullptr, 1}, {}}) == InvalidInput);
    assert(Plan{}.prepare(4, 32, 0, 0, {{zero, 1}, {}}) == InvalidInput);
    assert(Plan{}.prepare(4, 32, 0, 0, {{}, {duplicate, 2}}) == InvalidOutput);
    assert(Plan{}.prepare(4, 32, 0, 0, {{unsorted, 2}, {}}) == InvalidInput);
    assert(Plan{}.prepare(4, 32, 0, 0, {{}, {outside, 1}}) == InvalidOutput);
    assert(Plan{}.prepare(4, 32, 0, 0, {{}, {huge, 1}}) == InvalidOutput);
    assert(Plan{}.prepare(0, 32, 1, 0, {{outside, 1}, {}}) == InvalidInput);

    Plan instrument;
    assert(instrument.prepare(0, 65, 1, 0, {}) == Ok);
    assert(!instrument.input.active && !instrument.input.requested());
    assert(instrument.output.active == 1 && instrument.validPacket(nullptr, 0));
    assert(instrument.output.describe(0, audio(0), 0, &instrument.budget) == InvalidDeclaration);
    assert(instrument.output.describe(0, audio(2), 1, &instrument.budget) == InvalidDeclaration);
    auto cv = audio(2);
    cv.flags = BusInfo::kIsControlVoltage;
    assert(instrument.output.describe(0, cv, 3, &instrument.budget) == UnsupportedLayout);
    assert(instrument.output.describe(0, audio(2), 3, &instrument.budget) == Ok);
    assert(instrument.output.describe(1, audio(65), 0, &instrument.budget) == InvalidDeclaration);
    assert(instrument.output.describe(1, audio(2), 1, &instrument.budget) == InvalidDeclaration);
    assert(instrument.output.describe(1, audio(64), UINT64_MAX, &instrument.budget) == Ok);
    assert(instrument.output.buses[1].silenceMask() == UINT64_MAX);
    for (uint32_t i = 2; i < instrument.output.count; ++i)
        assert(instrument.output.describe(i, audio(1), 1, &instrument.budget) == Ok);
    assert(instrument.allocateChannels() == Ok);
    Block block{};
    block.frames = 128;
    instrument.readInputs(block, nullptr);
    assert(!instrument.input.bind(true, block.frames));
    auto* outputs = instrument.output.bind(false, block.frames);
    assert(outputs[1].numChannels == 64 && outputs[64].numChannels == 1);
    assert(outputs[1].channelBuffers32[63] != outputs[2].channelBuffers32[0]);
    outputs[64].channelBuffers32[0][127] = 1;
    instrument.writeOutputs(block, nullptr);
    assert(block.samples[127][0] == 0);
}

// Declaration access only. This fixture has no process, state or view API.
struct Declarations {
    int32_t outputs = 258;
    int32_t eventChannels = 8;
    int32_t activations{};
    bool negotiated{}, setup{}, refuse{}, changeInactive{}, changeSetup{}, failActivation{}, partial{};

    int32_t getBusCount(MediaType media, BusDirection direction) const {
        if (media == kEvent) return direction == kInput ? 2 : 1;
        return direction == kInput ? 66 : outputs;
    }

    static bool connected(BusDirection direction, int32_t index) {
        return !index || (direction == kInput ? index == 65 : index == 3 || index == 257);
    }

    Steinberg::tresult getBusInfo(MediaType media, BusDirection direction, int32_t index,
                                 BusInfo& info) const {
        info.mediaType = media;
        info.direction = direction;
        if (!partial || index != 0) info.busType = index ? kAux : kMain;
        info.flags = BusInfo::kDefaultActive;
        if (media == kEvent) info.channelCount = eventChannels;
        else if (connected(direction, index)) info.channelCount = negotiated ? 2 : 1;
        else info.channelCount = 3;
        return Steinberg::kResultOk;
    }

    Steinberg::tresult getBusArrangement(BusDirection direction, int32_t index,
                                        SpeakerArrangement& layout) const {
        if (connected(direction, index)) layout = negotiated ? SpeakerArr::kStereo : 1;
        else layout = changeInactive && direction == kOutput && index == 256 ? 7 : 21;
        return Steinberg::kResultOk;
    }

    Steinberg::tresult setBusArrangements(SpeakerArrangement* in, int32_t inputs,
                                         SpeakerArrangement* out, int32_t count) {
        assert(inputs == 66 && count == 258);
        assert(in[0] == SpeakerArr::kStereo && in[65] == SpeakerArr::kStereo && in[64] == 21);
        assert(out[0] == SpeakerArr::kStereo && out[3] == SpeakerArr::kStereo);
        assert(out[257] == SpeakerArr::kStereo && out[256] == 21);
        in[65] = out[256] = 0;
        negotiated = true;
        return refuse ? Steinberg::kResultFalse : Steinberg::kResultOk;
    }

    Steinberg::tresult setupProcessing(ProcessSetup& requested) {
        assert(negotiated && requested.maxSamplesPerBlock == 128);
        setup = true;
        if (changeSetup) requested.maxSamplesPerBlock = 256;
        return Steinberg::kResultOk;
    }

    Steinberg::tresult activateBus(MediaType media, BusDirection direction, int32_t index, bool enabled) {
        assert(setup);
        ++activations;
        if (media == kAudio) assert(enabled == connected(direction, index));
        else assert(enabled == (direction == kInput && index == 0));
        return failActivation ? Steinberg::kResultFalse : Steinberg::kResultOk;
    }
};

void negotiationAndRecheck() {
    const uint32_t in[]{65}, out[]{3, 257};
    const Request request{{in, 1}, {out, 2}};
    const ProcessSetup setup{kRealtime, kSample32, 128, 48000.};
    Plan plan;
    Declarations info;
    assert(plan.prepare(66, 258, 2, 1, request) == Ok && plan.slotCount() == 2);
    assert(plan.layout(info, info, true) == Ok && plan.midiChannels() == 8);
    assert(plan.routableInputs() == 66);
    const auto remaining = plan.budget.remaining;
    assert(plan.configure(info, info, setup) == Ok && info.activations == 327);
    assert(plan.layout(info, info) == Ok && plan.budget.remaining == remaining);
    assert(plan.configure(info, info, setup) == Ok && info.activations == 654);
    assert(plan.budget.remaining == remaining);

    Declarations changed;
    changed.partial = true;
    assert(plan.layout(changed, changed) == InvalidDeclaration);
    changed.partial = false;
    changed.refuse = true;
    assert(plan.configure(changed, changed, setup) == UnsupportedLayout && !changed.setup);
    changed.refuse = false;
    changed.changeInactive = true;
    assert(plan.configure(changed, changed, setup) == UnsupportedLayout && !changed.activations);
    changed.changeInactive = false;
    changed.changeSetup = true;
    assert(plan.configure(changed, changed, setup) == UnsupportedLayout && !changed.activations);
    changed.changeSetup = false;
    changed.failActivation = true;
    assert(plan.configure(changed, changed, setup) == ActivationFailed && changed.activations == 1);
    changed.eventChannels = 4;
    assert(plan.layout(changed, changed) == UnsupportedLayout);
    changed.eventChannels = 0;
    assert(plan.layout(changed, changed) == InvalidDeclaration);
    changed.outputs = 257;
    assert(plan.layout(changed, changed) == UnsupportedLayout);
    changed.outputs = -1;
    assert(plan.layout(changed, changed) == InvalidDeclaration);

    Plan staged;
    assert(staged.prepare(66, 258, 2, 1, request) == Ok);
    assert(staged.layout(info, info, true) == Ok && staged.output.matches(plan.output));
    assert(staged.output.buffers.get() != plan.output.buffers.get());
    assert(staged.output.buffers[257].numChannels == 0);
    staged.output.buses[256].layout = 7;
    assert(!staged.output.matches(plan.output));
    assert(plan.validTarget({kAudio, 257, -1}) && plan.validTarget({kAudio, 257, 1}));
    assert(!plan.validTarget({kAudio, 258, 0}) && !plan.validTarget({kAudio, 257, 2}));
    assert(!plan.validTarget({kAudio, -1, 0}) && !plan.validTarget({kEvent, 0, -2}));
    assert(plan.validTarget({kEvent, 0, 7}) && !plan.validTarget({kEvent, 0, 8}));
}

// The first audio input can be a sidechain even when there is no main input.
struct InstrumentBuses {
    int32_t inputs = 1, eventInputs = 1, mainInput = -1;
    bool mainOutput = true;
    int activations{};

    int32_t getBusCount(MediaType media, BusDirection direction) const {
        if (media == kEvent) return direction == kInput ? eventInputs : 0;
        return direction == kInput ? inputs : 3;
    }

    Steinberg::tresult getBusInfo(MediaType media, BusDirection direction, int32_t index,
                                 BusInfo& info) const {
        info.mediaType = media;
        info.direction = direction;
        const bool main = direction == kInput ? index == mainInput : mainOutput && !index;
        info.busType = media == kEvent || main ? kMain : kAux;
        info.channelCount = media == kEvent ? 16 : direction == kInput && index ? 1 : 2;
        return Steinberg::kResultOk;
    }

    Steinberg::tresult getBusArrangement(BusDirection direction, int32_t index,
                                        SpeakerArrangement& layout) const {
        layout = direction == kInput && index ? SpeakerArr::kMono : SpeakerArr::kStereo;
        return Steinberg::kResultOk;
    }

    Steinberg::tresult setBusArrangements(SpeakerArrangement* in, int32_t count,
                                         SpeakerArrangement* out, int32_t outputs) {
        assert(count == inputs && outputs == 3 && in[0] == SpeakerArr::kStereo);
        if (inputs == 2) assert(in[1] == SpeakerArr::kMono);
        for (int i = 0; i < outputs; ++i) assert(out[i] == SpeakerArr::kStereo);
        return Steinberg::kResultOk;
    }

    Steinberg::tresult setupProcessing(ProcessSetup&) { return Steinberg::kResultOk; }

    Steinberg::tresult activateBus(MediaType media, BusDirection direction, int32_t index, bool enabled) {
        assert(enabled == (media == kEvent || (direction == kOutput && !index)));
        ++activations;
        return Steinberg::kResultOk;
    }
};

void instrumentWithAuxiliaryInputsOnly() {
    const ProcessSetup setup{kRealtime, kSample32, 128, 48000.};
    for (int inputs : {1, 2}) {
        InstrumentBuses info;
        info.inputs = inputs;
        Plan plan;
        assert(plan.prepare(inputs, 3, 1, 0, {}) == Ok);
        assert(plan.layout(info, info, true) == Ok);
        assert(plan.input.count == uint32_t(inputs) && !plan.input.active && !plan.routableInputs());
        assert(plan.midiChannels() == 16 && plan.validPacket(nullptr, 0));
        assert(plan.allocateChannels() == Ok);
        assert(plan.configure(info, info, setup) == Ok && info.activations == inputs + 4);
        assert(plan.layout(info, info) == Ok);

        Block block{};
        block.frames = 1;
        block.samples[0][0] = 1;
        plan.readInputs(block, nullptr);
        assert(plan.input.planes[0][0] == 0);
        plan.input.planes[0][0] = 2;
        auto* in = plan.input.bind(true, block.frames);
        assert(in[0].numChannels == 2 && in[0].silenceFlags == 3 && in[0].channelBuffers32[0][0] == 0);
        if (inputs == 2) assert(in[1].numChannels == 1 && in[1].silenceFlags == 1);

        info.mainInput = 0;
        assert(plan.layout(info, info) == UnsupportedLayout && !plan.input.active);
    }

    auto discover = [](InstrumentBuses info, Request request = {}) {
        Plan plan;
        assert(plan.prepare(info.inputs, 3, info.eventInputs, 0, request) == Ok);
        return plan.layout(info, info, true);
    };
    InstrumentBuses info;
    info.eventInputs = 0;
    assert(discover(info) == UnsupportedLayout);
    info.eventInputs = 1;
    info.mainOutput = false;
    assert(discover(info) == UnsupportedLayout);
    info.mainOutput = true;
    info.inputs = 2;
    const uint32_t id = 1;
    assert(discover(info, {{&id, 1}, {}}) == InvalidInput);
    info.mainInput = 1;
    assert(discover(info) == UnsupportedLayout);
}

void metadataAndPlaneBudget() {
    Budget budget;
    assert(!budget.take(SIZE_MAX, sizeof(Route)) && budget.remaining == Budget::limit);
    assert(budget.take(Budget::limit, 1) && !budget.take(1, 1));
    assert(Plan{}.prepare(INT32_MAX, INT32_MAX, 0, 0, {}) == InsufficientStorage);
    assert(Plan{}.prepare(1, 1, INT32_MAX, INT32_MAX, {}) == InsufficientStorage);
    Plan many;
    assert(many.prepare(1, int32_t(Budget::limit / channelBytes), 0, 0, {}) == InsufficientStorage);
    assert(!many.output.buses && !many.input.buses);
    uint32_t id = 1;
    assert(Plan{}.prepare(1, 2, 0, 0, {{}, {&id, UINT32_MAX}}) == InsufficientStorage);
    Plan plan;
    assert(plan.prepare(1, 2, 0, 0, {}) == Ok);
    plan.budget.remaining = 2 * channelBytes;
    assert(plan.output.describe(0, audio(2), 3, &plan.budget) == Ok && !plan.budget.remaining);
    assert(plan.output.describe(1, audio(1), 1, &plan.budget) == InsufficientStorage);
    assert(!plan.output.planes && !plan.output.pointers);
}
}

int main() {
    sparseBusSelection();
    declarationAndSelectionErrors();
    negotiationAndRecheck();
    instrumentWithAuxiliaryInputsOnly();
    metadataAndPlaneBudget();
}
