#pragma once
#include "bridge.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivstcomponent.h"
#include "pluginterfaces/vst/vstspeaker.h"
#include <algorithm>
#include <array>
#include <memory>
#include <new>

// The controller owns this plan. The SDK indexes its full bus arrays by
// declaration order. Only connected IDs consume slots in the worker packet.
namespace vst3_bus {
using Steinberg::Vst::AudioBusBuffers;
using Steinberg::Vst::BusDirection;
using Steinberg::Vst::BusInfo;
using Steinberg::Vst::RoutingInfo;
using Steinberg::Vst::SpeakerArrangement;

// Api::create results, shared with the worker's startup diagnostics.
enum Result : int32_t {
    Ok = 0, UnsupportedLayout = 6, ActivationFailed = 7, InvalidDeclaration = 11,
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
struct EventBus {
    int32_t type{}, channels{};
};

struct Bus {
    SpeakerArrangement layout{};
    int32_t type{}, channels{};
    size_t first{};
    bool enabled{}, control{};

    uint64_t silenceMask() const {
        return enabled || !channels ? 0 : UINT64_MAX >> (64 - channels);
    }

    bool matches(const Bus& other) const {
        return type == other.type && channels == other.channels && layout == other.layout &&
            enabled == other.enabled && control == other.control;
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
    uint32_t count{}, active{}, eventCount{};
    size_t channels{};
    std::unique_ptr<EventBus[]> events;
    std::unique_ptr<uint32_t[]> ids;
    std::unique_ptr<Bus[]> buses;
    std::unique_ptr<SpeakerArrangement[]> arrangements;
    std::unique_ptr<AudioBusBuffers[]> buffers;
    std::unique_ptr<float*[]> pointers;
    std::unique_ptr<Plane[]> planes;

    Selection auxiliary() const {
        return active > 1 ? Selection{ids.get() + 1, active - 1} : Selection{};
    }

    void allocate(uint32_t declared, uint32_t eventBuses, Selection selection) {
        eventCount = eventBuses;
        if (eventCount) events = std::make_unique<EventBus[]>(eventCount);
        if (!declared) return;
        count = declared;
        active = selection.count + 1;
        ids = std::make_unique<uint32_t[]>(active);
        buses = std::make_unique<Bus[]>(count);
        arrangements = std::make_unique<SpeakerArrangement[]>(count);
        buffers = std::make_unique<AudioBusBuffers[]>(count);
        // Reserve slot zero until discovery confirms a main bus.
        for (uint32_t i = 0; i < selection.count; ++i) ids[i + 1] = selection.ids[i];
        for (uint32_t i = 0; i < active; ++i) buses[ids[i]].enabled = true;
    }

    // Validate even the original layout of a bus we will ask to change.
    // Only connected buses carry ordinary stereo audio in the graph.
    Result describe(uint32_t index, const BusInfo& info, SpeakerArrangement layout, Budget* budget) {
        if (index >= count || info.channelCount <= 0 || info.channelCount > 64)
            return InvalidDeclaration;
        int32_t speakers = 0;
        for (auto bits = layout; bits; bits &= bits - 1) ++speakers;
        if (speakers != info.channelCount) return InvalidDeclaration;
        auto& bus = buses[index];
        const bool control = (info.flags & BusInfo::kIsControlVoltage) != 0;
        if (!budget) {
            return bus.type == info.busType && bus.control == control &&
                bus.channels == info.channelCount && bus.layout == layout ? Ok : UnsupportedLayout;
        }
        if (bus.channels) return InvalidDeclaration;
        if (!index && info.busType != Steinberg::Vst::kMain) {
            // An instrument may declare only auxiliary audio inputs. Keep
            // their SDK slots, but never feed the track into a sidechain.
            if (info.direction != Steinberg::Vst::kInput || info.busType != Steinberg::Vst::kAux ||
                !eventCount) return UnsupportedLayout;
            if (active > 1) return InvalidInput;
            active = 0;
            bus.enabled = false;
        }
        // A main bus cannot follow an auxiliary bus.
        if (!active && info.busType != Steinberg::Vst::kAux) return UnsupportedLayout;
        int32_t width = info.channelCount;
        if (bus.enabled) {
            if (control) return UnsupportedLayout;
            layout = Steinberg::Vst::SpeakerArr::kStereo;
            width = 2;
        }
        if (!budget->take(width, channelBytes)) return InsufficientStorage;
        bus.type = info.busType;
        bus.control = control;
        bus.layout = layout;
        bus.channels = width;
        bus.first = channels;
        channels += width;
        return Ok;
    }

    // Supply the budget exactly once, during discovery. Later reads compare
    // every declaration against the frozen plan without allocating or mutating it.
    template<class Component, class Processor>
    Result read(Component& component, Processor& processor, BusDirection direction, Budget* budget) {
        using namespace Steinberg::Vst;
        auto valid = [&](MediaType media, uint32_t index, BusInfo& info) {
            // Zero is a valid audio, input and main identifier. A partial
            // response must not silently acquire any of those identities.
            info.mediaType = -1;
            info.direction = -1;
            info.busType = -1;
            return component.getBusInfo(media, direction, index, info) == Steinberg::kResultOk &&
                info.mediaType == media && info.direction == direction &&
                (info.busType == kMain || info.busType == kAux) && info.channelCount > 0;
        };
        for (uint32_t i = 0; i < count; ++i) {
            BusInfo info{};
            SpeakerArrangement layout{};
            if (!valid(kAudio, i, info) || info.channelCount > 64) return InvalidDeclaration;
            if (processor.getBusArrangement(direction, i, layout) != Steinberg::kResultOk)
                return UnsupportedLayout;
            if (auto error = describe(i, info, layout, budget)) return error;
        }
        for (uint32_t i = 0; i < eventCount; ++i) {
            BusInfo info{};
            if (!valid(kEvent, i, info) || (info.flags & BusInfo::kIsControlVoltage))
                return InvalidDeclaration;
            if (budget) events[i] = {info.busType, info.channelCount};
            else if (events[i].type != info.busType || events[i].channels != info.channelCount)
                return UnsupportedLayout;
        }
        return Ok;
    }

    template<class Component>
    Result activate(Component& component, BusDirection direction) const {
        using namespace Steinberg::Vst;
        for (uint32_t i = 0; i < count; ++i)
            if (component.activateBus(kAudio, direction, i, buses[i].enabled) != Steinberg::kResultOk)
                return ActivationFailed;
        for (uint32_t i = 0; i < eventCount; ++i) {
            const bool enabled = direction == kInput && i == 0;
            if (component.activateBus(kEvent, direction, i, enabled) != Steinberg::kResultOk)
                return ActivationFailed;
        }
        return Ok;
    }

    bool matches(const Side& other) const {
        if (count != other.count || eventCount != other.eventCount) return false;
        for (uint32_t i = 0; i < count; ++i)
            if (!buses[i].matches(other.buses[i])) return false;
        for (uint32_t i = 0; i < eventCount; ++i)
            if (events[i].type != other.events[i].type || events[i].channels != other.events[i].channels)
                return false;
        return true;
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

    // Restore the writable SDK headers and pointer tables on each call. Give
    // even inactive channels distinct storage independent of the worker packet.
    AudioBusBuffers* bind(bool input, uint32_t frames) {
        for (uint32_t i = 0; i < count; ++i) {
            const auto& bus = buses[i];
            auto& header = buffers[i];
            header.numChannels = bus.channels;
            header.silenceFlags = input ? bus.silenceMask() : 0;
            header.channelBuffers32 = pointers.get() + bus.first;
            for (int32_t ch = 0; ch < bus.channels; ++ch) {
                auto* plane = planes[bus.first + ch].data();
                header.channelBuffers32[ch] = plane;
                if (input ? !bus.enabled : bus.enabled) std::fill_n(plane, frames, 0.f);
            }
        }
        return buffers.get();
    }
};

struct Plan {
    Side input, output;
    std::unique_ptr<Route[]> routes;
    Budget budget;

    Result prepare(int32_t inputs, int32_t outputs, int32_t eventInputs, int32_t eventOutputs,
                   Request request) try {
        if (inputs < 0 || outputs < 1 || eventInputs < 0 || eventOutputs < 0)
            return InvalidDeclaration;
        if (auto result = validate(request)) return result;
        const auto in = request.inputs, out = request.outputs;
        if (in.count && in.ids[in.count - 1] >= uint32_t(inputs)) return InvalidInput;
        if (out.count && out.ids[out.count - 1] >= uint32_t(outputs)) return InvalidOutput;
        if (!inputs && !eventInputs) return UnsupportedLayout;

        const size_t declared = size_t(inputs) + size_t(outputs);
        const size_t connectedInputs = inputs ? size_t(in.count) + 1 : 0;
        const size_t connected = connectedInputs + out.count + 1;
        const size_t routeCount = 2 * connectedInputs + (eventInputs ? 16 : 0);
        if (!budget.take(1, sizeof(Plan)) || !budget.take(declared, busBytes) ||
            !budget.take(connected, sizeof(uint32_t)) ||
            !budget.take(size_t(eventInputs) + size_t(eventOutputs), sizeof(EventBus)) ||
            !budget.take(routeCount, sizeof(Route))) return InsufficientStorage;
        // At least one plane per disconnected bus and two per connected bus.
        // Charge the real widths in describe before allocating any samples.
        auto minimum = budget;
        if (!minimum.take(declared + connected, channelBytes)) return InsufficientStorage;
        input.allocate(inputs, eventInputs, in);
        output.allocate(outputs, eventOutputs, out);
        if (routeCount) routes = std::make_unique<Route[]>(routeCount);
        return Ok;
    } catch (const std::bad_alloc&) { return InsufficientStorage; }

    template<class Component>
    Result counts(Component& component) const {
        using namespace Steinberg::Vst;
        const auto ins = component.getBusCount(kAudio, kInput);
        const auto outs = component.getBusCount(kAudio, kOutput);
        const auto eventIns = component.getBusCount(kEvent, kInput);
        const auto eventOuts = component.getBusCount(kEvent, kOutput);
        if (ins < 0 || outs < 1 || eventIns < 0 || eventOuts < 0) return InvalidDeclaration;
        return uint32_t(ins) == input.count && uint32_t(outs) == output.count &&
            uint32_t(eventIns) == input.eventCount && uint32_t(eventOuts) == output.eventCount
            ? Ok : UnsupportedLayout;
    }

    template<class Component, class Processor>
    Result layout(Component& component, Processor& processor, bool initial = false) {
        if (auto error = counts(component)) return error;
        auto* charge = initial ? &budget : nullptr;
        if (auto error = input.read(component, processor, Steinberg::Vst::kInput, charge)) return error;
        return output.read(component, processor, Steinberg::Vst::kOutput, charge);
    }

    // Only the owner may negotiate, with processing stopped and the component
    // inactive. Validate both directions before changing any bus activation.
    template<class Component, class Processor>
    Result configure(Component& component, Processor& processor, Steinberg::Vst::ProcessSetup setup) {
        if (auto error = counts(component)) return error;
        if (processor.setBusArrangements(input.requested(), input.count,
                                         output.requested(), output.count) != Steinberg::kResultOk)
            return UnsupportedLayout;
        if (auto error = layout(component, processor)) return error;
        auto requested = setup;
        if (processor.setupProcessing(requested) != Steinberg::kResultOk ||
            requested.processMode != setup.processMode ||
            requested.symbolicSampleSize != setup.symbolicSampleSize ||
            requested.maxSamplesPerBlock != setup.maxSamplesPerBlock ||
            requested.sampleRate != setup.sampleRate)
            return UnsupportedLayout;
        if (auto error = layout(component, processor)) return error;
        if (auto error = input.activate(component, Steinberg::Vst::kInput)) return error;
        return output.activate(component, Steinberg::Vst::kOutput);
    }

    // Host bus addresses require a main input at zero. The SDK still gets
    // the complete input array, including an instrument's inactive inputs.
    uint32_t routableInputs() const {
        return input.active ? input.count : 0;
    }

    int32_t midiChannels() const {
        return input.eventCount ? std::min<int32_t>(16, input.events[0].channels) : 0;
    }

    bool validTarget(const RoutingInfo& target) const {
        if (target.busIndex < 0 || target.channel < -1) return false;
        const auto index = uint32_t(target.busIndex);
        if (target.mediaType == Steinberg::Vst::kAudio)
            return index < output.count && target.channel < output.buses[index].channels;
        return target.mediaType == Steinberg::Vst::kEvent && index < output.eventCount &&
            target.channel < output.events[index].channels;
    }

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

    // Only compact packet slots are shared across directions. Stage all
    // inputs in private planes before writing through any output slot.
    void readInputs(const Block& block, const AuxBuffer* aux) {
        for (uint32_t slot = 0; slot < input.active; ++slot) {
            const auto first = input.buses[input.ids[slot]].first;
            const auto src = slot ? aux[slot - 1] : block.samples;
            for (uint32_t i = 0; i < block.frames; ++i)
                for (int ch = 0; ch < 2; ++ch)
                    input.planes[first + ch][i] = src[i][ch];
        }
    }

    void writeOutputs(Block& block, AuxBuffer* aux) const {
        for (uint32_t slot = 0; slot < output.active; ++slot) {
            const auto bus = output.ids[slot];
            const auto first = output.buses[bus].first;
            auto dst = slot ? aux[slot - 1] : block.samples;
            for (uint32_t i = 0; i < block.frames; ++i)
                for (int ch = 0; ch < 2; ++ch)
                    dst[i][ch] = (output.buffers[bus].silenceFlags & (1ull << ch))
                        ? 0.f : output.planes[first + ch][i];
        }
        for (uint32_t slot = output.auxiliary().count; slot < slotCount(); ++slot)
            for (uint32_t i = 0; i < block.frames; ++i)
                aux[slot][i][0] = aux[slot][i][1] = 0.f;
    }
};
}
