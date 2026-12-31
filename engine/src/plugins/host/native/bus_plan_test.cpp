// Metadata only. No vendor object, window, processor or audio device is created.
#include "bus_plan.h"
#undef NDEBUG
#include <cassert>

using namespace vst3_bus;

namespace {
void sparseBusSelection() {
    uint32_t inputs[]{2, 63}, outputs[]{31};
    Plan plan;
    assert(plan.prepare(64, 32, true, {{inputs, 2}, {outputs, 1}}) == Ok);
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
        assert(plan.input.describe(i, 1, 1, plan.budget) == Ok);
    for (uint32_t i = 0; i < plan.output.count; ++i)
        assert(plan.output.describe(i, 2, 3, plan.budget) == Ok);
    assert(plan.input.channels == 67 && plan.output.channels == 64);
    assert(plan.input.buses[1].channels == 1 && plan.input.buses[1].silenceMask() == 1);
    assert(plan.input.buses[63].channels == 2 && plan.input.buses[63].silenceMask() == 0);
    assert(plan.output.buses[31].first == 62 && plan.output.buses[30].first == 60);
    assert(plan.budget.remaining == Budget::limit - 96 * busBytes - 5 * sizeof(uint32_t)
           - 22 * sizeof(Route) - 131 * channelBytes);
    auto* requested = plan.output.requested();
    requested[31] = 0;
    assert(plan.output.requested()[31] == Steinberg::Vst::SpeakerArr::kStereo);

    Plan detached;
    assert(detached.prepare(64, 32, true,
        {plan.input.auxiliary(), plan.output.auxiliary()}) == Ok);
    assert(detached.input.ids.get() != plan.input.ids.get() && detached.input.ids[2] == 63);
    assert(detached.output.ids[1] == 31);
}

void declarationAndSelectionErrors() {
    assert(Plan{}.prepare(-1, 1, false, {}) == InvalidDeclaration);
    assert(Plan{}.prepare(0, 0, true, {}) == InvalidDeclaration);
    uint32_t zero[]{0}, duplicate[]{1, 1}, unsorted[]{3, 2}, outside[]{32}, huge[]{UINT32_MAX};
    assert(Plan{}.prepare(4, 32, false, {{nullptr, 1}, {}}) == InvalidInput);
    assert(Plan{}.prepare(4, 32, false, {{zero, 1}, {}}) == InvalidInput);
    assert(Plan{}.prepare(4, 32, false, {{}, {duplicate, 2}}) == InvalidOutput);
    assert(Plan{}.prepare(4, 32, false, {{unsorted, 2}, {}}) == InvalidInput);
    assert(Plan{}.prepare(4, 32, false, {{}, {outside, 1}}) == InvalidOutput);
    assert(Plan{}.prepare(4, 32, false, {{}, {huge, 1}}) == InvalidOutput);
    assert(Plan{}.prepare(0, 32, true, {{outside, 1}, {}}) == InvalidInput);

    Plan instrument;
    assert(instrument.prepare(0, 65, true, {}) == Ok);
    assert(!instrument.input.active && !instrument.input.requested());
    assert(instrument.output.active == 1 && instrument.validPacket(nullptr, 0));
    assert(instrument.output.describe(0, 0, 0, instrument.budget) == InvalidDeclaration);
    assert(instrument.output.describe(0, 2, 3, instrument.budget) == Ok);
    assert(instrument.output.describe(1, 65, 0, instrument.budget) == InvalidDeclaration);
    assert(instrument.output.describe(1, 2, 1, instrument.budget) == InvalidDeclaration);
    assert(instrument.output.describe(1, 64, UINT64_MAX, instrument.budget) == Ok);
    assert(instrument.output.buses[1].silenceMask() == UINT64_MAX);
}

void metadataAndPlaneBudget() {
    Budget budget;
    assert(!budget.take(SIZE_MAX, sizeof(Route)) && budget.remaining == Budget::limit);
    assert(budget.take(Budget::limit, 1) && !budget.take(1, 1));
    assert(Plan{}.prepare(INT32_MAX, INT32_MAX, false, {}) == InsufficientStorage);
    uint32_t id = 1;
    assert(Plan{}.prepare(1, 2, false, {{}, {&id, UINT32_MAX}}) == InsufficientStorage);
    Plan plan;
    assert(plan.prepare(1, 2, false, {}) == Ok);
    plan.budget.remaining = 2 * channelBytes;
    assert(plan.output.describe(0, 2, 3, plan.budget) == Ok && !plan.budget.remaining);
    assert(plan.output.describe(1, 1, 1, plan.budget) == InsufficientStorage);
    assert(!plan.output.planes && !plan.output.pointers);
}
}

int main() {
    sparseBusSelection();
    declarationAndSelectionErrors();
    metadataAndPlaneBudget();
}
