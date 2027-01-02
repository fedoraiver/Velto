#pragma once
#include <windows.h>
#include <algorithm>

namespace velto_vst3 {
// DefWindowProc checks the outer dimensions against the desktop's tracking
// limits during SetWindowPos. A validated client can fit while its title bar
// and borders take the frame over that limit.
class FrameSize {
    SIZE requested{};

public:
    bool set(HWND window, LONG width, LONG height) {
        struct Reset {
            SIZE& size;
            ~Reset() { size = {}; }
        } reset{requested};
        requested = {width, height};
        return SetWindowPos(window, nullptr, 0, 0, width, height,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE) != FALSE;
    }

    bool allowRequestedSize(MINMAXINFO& limits) const {
        if (!requested.cx) return false;
        auto& maximum = limits.ptMaxTrackSize;
        if (maximum.x >= requested.cx && maximum.y >= requested.cy) return false;
        maximum.x = std::max(maximum.x, requested.cx);
        maximum.y = std::max(maximum.y, requested.cy);
        return true;
    }
};
}
