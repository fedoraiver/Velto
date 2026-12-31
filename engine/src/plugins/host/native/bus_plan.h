#pragma once
#include "bridge.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include <algorithm>
#include <array>
#include <memory>

// The controller owns this plan. The SDK indexes its full bus arrays by
// declaration order. Only connected IDs consume slots in the worker packet.
namespace vst3_bus {
using Steinberg::Vst::AudioBusBuffers;
using Steinberg::Vst::RoutingInfo;
using Steinberg::Vst::SpeakerArrangement;

// Api::create results, shared with the worker's startup diagnostics.
enum Result : int32_t {
    Ok = 0, UnsupportedLayout = 6, InvalidDeclaration = 11,
    InvalidInput = 12, InvalidOutput = 13, InsufficientStorage = 14
};

struct Selection {
    const uint32_t* ids{};
    uint32_t count{};
};

struct Request {
    Selection inputs, outputs;
};

struct Budget {
    static constexpr size_t limit = 64u * 1024 * 1024;
    size_t remaining = limit;

    bool take(size_t count, size_t bytes) {
        if (!bytes || count > remaining / bytes) return false;
        remaining -= count * bytes;
        return true;
    }
};

struct Route {
    Steinberg::tresult result{};
    RoutingInfo target{};
};

using Plane = std::array<float, 128>;
struct Bus {
    SpeakerArrangement layout{};
    int32_t type{}, channels{};
    size_t first{};
    bool enabled{};

    uint64_t silenceMask() const {
        return enabled ? 0 : UINT64_MAX >> (64 - channels);
    }
};

constexpr size_t busBytes = sizeof(Bus) + sizeof(SpeakerArrangement) + sizeof(AudioBusBuffers);
constexpr size_t channelBytes = sizeof(float*) + sizeof(Plane);

inline Result validate(Selection selection, Result invalid) {
    if (selection.count && !selection.ids) return invalid;
    // Even the smallest valid active bus needs two channels. Reject impossible
    // lengths before walking a caller's array or entering the vendor module.
    if (selection.count > Budget::limit / (busBytes + 2 * channelBytes + sizeof(uint32_t)))
        return InsufficientStorage;
    uint32_t previous = 0;
    for (uint32_t i = 0; i < selection.count; ++i) {
        const auto id = selection.ids[i];
        if (id <= previous || id >= INT32_MAX) return invalid;
        previous = id;
    }
    return Ok;
}

inline Result validate(Request request) {
    if (auto result = validate(request.inputs, InvalidInput)) return result;
    return validate(request.outputs, InvalidOutput);
}

struct Side {
    uint32_t count{}, active{};
    size_t channels{};
    std::unique_ptr<uint32_t[]> ids;
    std::unique_ptr<Bus[]> buses;
    std::unique_ptr<SpeakerArrangement[]> arrangements;
    std::unique_ptr<AudioBusBuffers[]> buffers;
    std::unique_ptr<float*[]> pointers;
    std::unique_ptr<Plane[]> planes;

    Selection auxiliary() const {
        return active > 1 ? Selection{ids.get() + 1, active - 1} : Selection{};
    }

    void allocate(uint32_t declared, Selection selection) {
        if (!declared) return;
        count = declared;
        active = selection.count + 1;
        ids = std::make_unique<uint32_t[]>(active);
        buses = std::make_unique<Bus[]>(count);
        arrangements = std::make_unique<SpeakerArrangement[]>(count);
        buffers = std::make_unique<AudioBusBuffers[]>(count);
        // Zero-initialized slot zero selects the main bus.
        for (uint32_t i = 0; i < selection.count; ++i) ids[i + 1] = selection.ids[i];
        for (uint32_t i = 0; i < active; ++i) buses[ids[i]].enabled = true;
    }

    // Called once per declared bus in SDK order. Keep a disconnected layout
    // intact even when it differs from the stereo layout used by the graph.
    Result describe(uint32_t index, int32_t declared, SpeakerArrangement layout, Budget& budget) {
        if (index >= count || declared <= 0 || declared > 64) return InvalidDeclaration;
        auto& bus = buses[index];
        if (bus.channels) return InvalidDeclaration;
        if (bus.enabled) {
            layout = Steinberg::Vst::SpeakerArr::kStereo;
            declared = 2;
        } else {
            int32_t speakers = 0;
            for (auto bits = layout; bits; bits &= bits - 1) ++speakers;
            if (speakers != declared) return InvalidDeclaration;
        }
        if (!budget.take(declared, channelBytes)) return InsufficientStorage;
        bus.layout = layout;
        bus.channels = declared;
        bus.first = channels;
        channels += declared;
        return Ok;
    }

    void allocateChannels() {
        if (!channels) return;
        pointers = std::make_unique<float*[]>(channels);
        planes = std::make_unique<Plane[]>(channels);
    }

    // The plug-in may modify its arrangement arguments. Keep the expected
    // layouts separate and rebuild the arguments for every negotiation.
    SpeakerArrangement* requested() {
        for (uint32_t i = 0; i < count; ++i) arrangements[i] = buses[i].layout;
        return arrangements.get();
    }
};

struct Plan {
    Side input, output;
    std::unique_ptr<Route[]> routes;
    Budget budget;

    Result prepare(int32_t inputs, int32_t outputs, bool midi, Request request) try {
        if (inputs < 0 || outputs < 1) return InvalidDeclaration;
        if (auto result = validate(request)) return result;
        const auto in = request.inputs, out = request.outputs;
        if (in.count && in.ids[in.count - 1] >= uint32_t(inputs)) return InvalidInput;
        if (out.count && out.ids[out.count - 1] >= uint32_t(outputs)) return InvalidOutput;

        const size_t declared = size_t(inputs) + size_t(outputs);
        const size_t connectedInputs = inputs ? size_t(in.count) + 1 : 0;
        const size_t connected = connectedInputs + out.count + 1;
        const size_t routeCount = 2 * connectedInputs + (midi ? 16 : 0);
        if (!budget.take(declared, busBytes) || !budget.take(connected, sizeof(uint32_t)) ||
            !budget.take(routeCount, sizeof(Route))) return InsufficientStorage;
        // At least one plane per disconnected bus and two per connected bus.
        // Charge the real widths in describe before allocating any samples.
        auto minimum = budget;
        if (!minimum.take(declared + connected, channelBytes)) return InsufficientStorage;
        input.allocate(inputs, in);
        output.allocate(outputs, out);
        if (routeCount) routes = std::make_unique<Route[]>(routeCount);
        return Ok;
    } catch (const std::bad_alloc&) { return InsufficientStorage; }

    Result allocateChannels() try {
        input.allocateChannels();
        output.allocateChannels();
        return Ok;
    } catch (const std::bad_alloc&) { return InsufficientStorage; }

    uint32_t slotCount() const {
        return std::max(input.auxiliary().count, output.auxiliary().count);
    }

    bool validPacket(const AuxBuffer* aux, uint32_t count) const {
        return count == slotCount() && (!count || aux);
    }
};
}
