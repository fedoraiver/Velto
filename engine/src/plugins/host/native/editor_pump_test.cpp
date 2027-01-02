// Exercise the production bridge with a message-only window and no plug-in.
#include "bridge.h"
#include <chrono>
#include <thread>
#include <windows.h>
#undef NDEBUG
#include <cassert>

extern "C" __declspec(dllimport) const Api* velto_vst3_api();

namespace {
constexpr UINT work = WM_APP + 1;
unsigned delivered{};

LRESULT CALLBACK dispatch(HWND window, UINT message, WPARAM w, LPARAM l) {
    if (message != work) return DefWindowProcW(window, message, w, l);
    ++delivered;
    assert(w == delivered);
    if (delivered <= 2) {
        // Elapsed time counts even when the callback uses no CPU.
        const auto start = std::chrono::steady_clock::now();
        std::this_thread::sleep_until(start + std::chrono::milliseconds(12));
    }
    return 0;
}
}

int main() {
    const auto* api = velto_vst3_api();
    assert(api && api->version == 9 && api->size == sizeof(Api) && api->pump);
    WNDCLASSW wc{};
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = L"Velto.Test.VST3.Pump";
    wc.lpfnWndProc = dispatch;
    assert(RegisterClassW(&wc));
    const auto window = CreateWindowExW(0, wc.lpszClassName, L"", 0, 0, 0, 0, 0,
                                        HWND_MESSAGE, nullptr, wc.hInstance, nullptr);
    assert(window);
    api->pump();
    constexpr unsigned total = 2 + 257;
    for (unsigned i = 1; i <= total; ++i) assert(PostMessageW(window, work, i, 0));

    // Both slow calls must yield with the next message still in the queue.
    MSG next{};
    for (unsigned i = 1; i <= 2; ++i) {
        api->pump();
        assert(delivered == i);
        assert(PeekMessageW(&next, window, work, work, PM_NOREMOVE));
        assert(next.wParam == i + 1);
    }
    // A busy machine may exhaust the time budget before the count limit.
    for (unsigned turn = 0; delivered < total && turn < 2 * total; ++turn) {
        const auto before = delivered;
        api->pump();
        assert(delivered - before <= 256);
    }
    assert(delivered == total);
    assert(!PeekMessageW(&next, window, work, work, PM_NOREMOVE));
    assert(DestroyWindow(window));
    assert(UnregisterClassW(wc.lpszClassName, wc.hInstance));
}
