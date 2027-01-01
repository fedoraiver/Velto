#pragma once
#include <stdint.h>

namespace velto_vst3 {
// A completed edit pauses the shared editor pump until its owner has read
// the final point. Only a deferred read may keep that notification pending.
template <class Read>
int32_t captureState(uint32_t mode, bool editing, bool& pending, uint32_t& pendingGestures, Read read) {
    if (mode == 1 && !pending) return 1;
    if (mode == 0 && (editing || pending)) return 1;
    if (editing || (mode != 1 && pending)) return -1;
    const auto result = read();
    if (mode == 1 && result != 1) {
        pending = false;
        --pendingGestures;
    }
    return result;
}
}
