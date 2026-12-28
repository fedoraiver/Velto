#pragma once
#include "bridge.h"
#include <algorithm>

// Per-frame, UI-thread only. Keep a mask of remaining bindings, never the
// user's input. One completion spends this epoch even after inspect drains it.
class Shortcuts {
    Shortcut map[64]{};
    uint64_t epoch = 0, remaining = 0, deadline = 0, continuation = 0, match = 0;
    uint32_t size = 0, step = 0;
    bool spent = false;

    void cancel() {
        remaining = 0;
        step = 0;
    }
public:
    void clear() {
        cancel();
        size = 0;
        epoch = 0;
        match = 0;
        spent = false;
    }
    void install(uint64_t id, const Shortcut* bindings, uint32_t count, uint64_t now) {
        if (!id || !bindings || !count || count > 64) { clear(); return; }
        if (epoch != id || now >= deadline) {
            clear();
            epoch = id;
            size = count;
            std::copy_n(bindings, count, map);
        }
        deadline = now + 400;
    }
    bool active(uint64_t now) const { return size && !spent && now < deadline; }

    bool press(uint32_t logical, uint32_t physical, uint64_t now) {
        if (!active(now)) return false;
        if (now >= continuation) cancel();
        uint64_t longer = 0;
        uint32_t exact = 0;
        for (uint32_t i = 0; i < size; ++i) {
            const uint64_t bit = uint64_t(1) << i;
            if (step && !(remaining & bit)) continue;
            auto code = map[i].steps[step];
            if (!code || (code != logical && code != physical)) continue;
            if (step < 7 && map[i].steps[step + 1]) longer |= bit;
            else if (exact) { cancel(); return false; } // Ambiguous layout.
            else exact = i + 1;
        }
        if (longer) {
            remaining = longer;
            continuation = now + 2000;
            ++step;
            return true;
        }
        // A miss cancels the sequence and passes through without retrying
        // the same stroke as a new shortcut.
        cancel();
        if (!exact) return false;
        match = exact;
        spent = true;
        return true;
    }
    void inspect(Status& out, uint64_t now) {
        if (now >= deadline) clear();
        out.count = match ? 1 : 0;
        if (match) out.keys[0] = {uint32_t(epoch), uint32_t(epoch >> 32), uint32_t(match - 1)};
        match = 0;
    }
};
