#pragma once
#include <memory>
#include <stdint.h>

namespace velto_vst3 {
// Some providers post work to the owner thread during initialization. Keep
// even a partially initialized verifier alive until its owner stops pumping.
template <class T>
class CaptureVerifier {
    std::unique_ptr<T> instance;
    bool ready{}, hasControllerState{};
public:
    template <class Initialize, class Restore>
    bool verify(bool withControllerState, Initialize initialize, Restore restore) {
        const bool reused = bool(instance);
        if (reused && (!ready || withControllerState != hasControllerState)) return false;
        // A failed or throwing restore may leave a partially applied state.
        // Reject reentry and never replace such an instance under the pump.
        ready = false;
        if (!reused) {
            instance = std::make_unique<T>();
            hasControllerState = withControllerState;
            if (!initialize(*instance)) return false;
        }
        ready = restore(*instance, reused);
        return ready;
    }
};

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
