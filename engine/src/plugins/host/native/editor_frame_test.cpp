// A hidden Win32 frame with a deterministic tracking limit. No vendor view,
// worker, audio device or visible desktop window is needed.
#include "frame_size.h"
#undef NDEBUG
#include <cassert>

namespace {
velto_vst3::FrameSize fit;
constexpr POINT maximum{3866, 2186};

LRESULT CALLBACK dispatch(HWND window, UINT message, WPARAM w, LPARAM l) {
    if (message == WM_GETMINMAXINFO) {
        auto& limits = *reinterpret_cast<MINMAXINFO*>(l);
        limits.ptMaxTrackSize = maximum;
        const auto minimum = limits.ptMinTrackSize;
        fit.allowRequestedSize(limits);
        assert(limits.ptMinTrackSize.x == minimum.x && limits.ptMinTrackSize.y == minimum.y);
        return 0;
    }
    return DefWindowProcW(window, message, w, l);
}

void verify(HWND window, LONG width, LONG height) {
    RECT actual{};
    assert(GetWindowRect(window, &actual));
    assert(actual.right - actual.left == width && actual.bottom - actual.top == height);
    assert(!IsWindowVisible(window));
}
}

int main() {
    assert(SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2));
    WNDCLASSW wc{};
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = L"Velto.Test.VST3.Frame";
    wc.lpfnWndProc = dispatch;
    assert(RegisterClassW(&wc));
    const auto window = CreateWindowW(wc.lpszClassName, L"", WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        0, 0, 640, 480, nullptr, nullptr, wc.hInstance, nullptr);
    assert(window);
    auto ordinaryResize = [&] {
        assert(SetWindowPos(window, nullptr, 0, 0, 3445, 2189, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE));
        verify(window, 3445, 2186);
    };
    ordinaryResize();
    RECT clipped{}, fitted{};
    assert(GetClientRect(window, &clipped));
    assert(fit.set(window, 3445, 2189));
    verify(window, 3445, 2189);
    assert(GetClientRect(window, &fitted));
    assert(fitted.right == clipped.right && fitted.bottom == clipped.bottom + 3);
    assert(fit.set(window, 3869, 600));
    verify(window, 3869, 600);
    ordinaryResize();
    assert(DestroyWindow(window));
    assert(UnregisterClassW(wc.lpszClassName, wc.hInstance));
}
