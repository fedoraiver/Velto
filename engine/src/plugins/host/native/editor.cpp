#include "editor.h"
#include <algorithm>
#include <chrono>

using namespace Steinberg;

namespace {
constexpr auto windowClass = L"Velto.VST3.Frame";

bool textInput(HWND window) {
    const auto focus = GetFocus();
    if (!focus || focus == window || !IsChild(window, focus)) return false;
    wchar_t name[128]{};
    GetClassNameW(focus, name, 128);
    return !_wcsicmp(name, L"Edit") || !_wcsnicmp(name, L"RichEdit", 8) ||
           (SendMessageW(focus, WM_GETDLGCODE, 0, 0) & (DLGC_WANTCHARS | DLGC_WANTALLKEYS));
}
}

EditorResult Editor::createFrame(bool resizable) {
    WNDCLASSW wc{};
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = windowClass;
    wc.lpfnWndProc = dispatch;
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    if (!RegisterClassW(&wc)) {
        WNDCLASSW existing{};
        if (GetLastError() != ERROR_CLASS_ALREADY_EXISTS ||
            !GetClassInfoW(wc.hInstance, windowClass, &existing) || existing.lpfnWndProc != dispatch)
            return EditorResult::WindowClass;
    }
    DWORD style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
    if (!resizable) style &= ~(WS_MAXIMIZEBOX | WS_THICKFRAME);
    hwnd = CreateWindowW(windowClass, L"Velto · VST3", style, CW_USEDEFAULT, CW_USEDEFAULT,
                         640, 480, nullptr, nullptr, wc.hInstance, nullptr);
    if (!hwnd) return EditorResult::WindowCreation;
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(this));
    if (!ownsFrame()) {
        DestroyWindow(hwnd);
        hwnd = nullptr;
        return EditorResult::WindowBinding;
    }
    return EditorResult::Ok;
}

bool Editor::ownsFrame() const {
    return hwnd && GetCurrentThreadId() == owner && GetWindowThreadProcessId(hwnd, nullptr) == owner &&
           GetWindowLongPtrW(hwnd, GWLP_USERDATA) == reinterpret_cast<LONG_PTR>(this);
}

UINT Editor::frameDpi() const { return GetDpiForWindow(hwnd); }

bool Editor::fitClient(Rect rect) {
    RECT client{};
    if (!GetClientRect(hwnd, &client)) return false;
    if (client.right == rect.right && client.bottom == rect.bottom) return true;
    RECT bounds{0, 0, rect.right, rect.bottom};
    return AdjustWindowRectExForDpi(&bounds, GetWindowLongW(hwnd, GWL_STYLE), FALSE,
                                     GetWindowLongW(hwnd, GWL_EXSTYLE), frameDpi()) &&
           frameSize.set(hwnd, bounds.right - bounds.left, bounds.bottom - bounds.top) &&
           ownsFrame() && GetClientRect(hwnd, &client) &&
           client.right == rect.right && client.bottom == rect.bottom;
}

void Editor::destroyFrame() {
    if (ownsFrame()) {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        DestroyWindow(hwnd);
    }
    hwnd = nullptr;
}

LRESULT CALLBACK Editor::dispatch(HWND window, UINT msg, WPARAM w, LPARAM l) {
    auto self = reinterpret_cast<Editor*>(GetWindowLongPtrW(window, GWLP_USERDATA));
    if (self && self->hwnd == window && self->view) {
        switch (msg) {
        case WM_CLOSE:
            self->close();
            return 0;
        case WM_GETMINMAXINFO:
            if (l && self->frameSize.allowRequestedSize(*reinterpret_cast<MINMAXINFO*>(l)))
                return 0;
            break;
        case WM_WINDOWPOSCHANGING:
            // The worker decides whether to show or embed the measured
            // frame. A nested vendor call must not reveal it during setup.
            if (self->opening && l)
                reinterpret_cast<WINDOWPOS*>(l)->flags &= ~SWP_SHOWWINDOW;
            break;
        case WM_DESTROY:
            // Owner teardown can bypass WM_CLOSE. Detach before the children die.
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            self->hwnd = nullptr;
            self->close();
            break;
        case WM_ACTIVATE:
            if (LOWORD(w) == WA_INACTIVE) self->shortcuts.clear();
            if (self->attached && !self->opening) self->view->onFocus(LOWORD(w) != WA_INACTIVE);
            break;
        case WM_IME_STARTCOMPOSITION:
            self->composing = true;
            self->shortcuts.clear();
            break;
        case WM_IME_ENDCOMPOSITION:
        case WM_KILLFOCUS:
            self->composing = false;
            [[fallthrough]];
        case WM_CANCELMODE:
        case WM_INPUTLANGCHANGE:
        case WM_ENTERMENULOOP:
        case WM_ENTERSIZEMOVE:
            self->shortcuts.clear();
            break;
        case WM_DPICHANGED: {
            const auto rect = *reinterpret_cast<const RECT*>(l);
            // A scrolled popup may straddle monitors. Its verified desktop
            // owner supplies the DPI and zoom together from the worker.
            if (self->opening || (GetWindowLongW(window, GWL_STYLE) & WS_POPUP)) return 0;
            self->scale(HIWORD(w), 1.f);
            if (self->hwnd == window)
                SetWindowPos(window, nullptr, rect.left, rect.top, 0, 0,
                             SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            return 0;
        }
        case WM_SIZE:
            if (w != SIZE_MINIMIZED && self->attached && !self->opening && !self->resizing &&
                !(GetWindowLongW(window, GWL_STYLE) & WS_POPUP)) {
                auto active = self->view;
                Rect rect{0, 0, LOWORD(l), HIWORD(l)};
                const auto before = self->resizeSerial;
                const bool resizable = active->canResize() == kResultTrue;
                if (!self->current()) break;
                if (resizable) active->checkSizeConstraint(&rect);
                else if (active->getSize(&rect) != kResultOk) break;
                if (before == self->resizeSerial) self->size(rect, false);
            }
            break;
        }
    }
    return DefWindowProcW(window, msg, w, l);
}

HWND Editor::window(uint32_t width, uint32_t height) {
    if (GetCurrentThreadId() != owner || !attached || opening || !current()) return nullptr;
    if (width && height && (GetWindowLongW(hwnd, GWL_STYLE) & WS_POPUP)) {
        Rect rect{0, 0, int32_t(std::min(width, 16384u)), int32_t(std::min(height, 16384u))};
        // Fixed or constrained views keep their own dimensions inside the worker clip.
        auto active = view;
        if (active->canResize() != kResultTrue || !current() ||
            active->checkSizeConstraint(&rect) != kResultOk ||
            size(rect, false) != EditorResult::Ok) {
            if (!current() || active->getSize(&rect) != kResultOk ||
                size(rect, false) != EditorResult::Ok) return nullptr;
        }
    }
    return current() ? hwnd : nullptr;
}

bool Editor::focus() {
    if (!attached || opening || !current() || !IsWindowVisible(hwnd)) return false;
    if (IsIconic(hwnd)) ShowWindow(hwnd, SW_RESTORE);
    return current() && SetForegroundWindow(hwnd) && current();
}

bool Editor::eligible() const {
    GUITHREADINFO info{sizeof(GUITHREADINFO)};
    return attached && !opening && current() && !composing && GetFocus() == hwnd &&
           GetForegroundWindow() == hwnd &&
           IsWindowEnabled(hwnd) && IsWindowVisible(hwnd) && !IsIconic(hwnd) &&
           GetLastActivePopup(hwnd) == hwnd && GetWindow(hwnd, GW_ENABLEDPOPUP) == hwnd &&
           GetGUIThreadInfo(GetCurrentThreadId(), &info) && !info.hwndCaret &&
           !info.hwndCapture && !(info.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE |
                                                 GUI_SYSTEMMENUMODE | GUI_INMOVESIZE));
}

void Editor::bindings(uint64_t epoch, const Shortcut* map, uint32_t count) {
    if (eligible()) shortcuts.install(epoch, map, count, GetTickCount64());
    else shortcuts.clear();
}

void Editor::inspect(Status& out) {
    out.open = attached && !opening && current();
    out.focused = out.open && GetForegroundWindow() == hwnd;
    out.text = out.focused && textInput(hwnd);
    if (!eligible()) shortcuts.clear();
    shortcuts.inspect(out, GetTickCount64());
}

bool Editor::key(const MSG& msg) {
    const auto now = GetTickCount64();
    if (msg.hwnd != hwnd || !shortcuts.active(now)) return false;
    if (!eligible()) { shortcuts.clear(); return false; }
    if (msg.lParam & (1u << 30)) return false;
    switch (msg.wParam) {
        case VK_SHIFT: case VK_CONTROL: case VK_MENU:
        case VK_LSHIFT: case VK_RSHIFT: case VK_LCONTROL: case VK_RCONTROL:
        case VK_LMENU: case VK_RMENU: return false;
    }
    auto down = [](int vk) { return (GetKeyState(vk) & 0x8000) != 0; };
    if (down(VK_LWIN) || down(VK_RWIN) || (down(VK_RMENU) && down(VK_CONTROL)) ||
        msg.wParam == VK_ESCAPE || msg.wParam == VK_PROCESSKEY || msg.wParam == VK_PACKET)
        return shortcuts.press(0, 0, now);
    const uint32_t flags = (uint32_t(down(VK_CONTROL)) | (down(VK_MENU) << 1) |
                            (down(VK_SHIFT) << 2)) << 10;
    return shortcuts.press(flags | uint32_t(msg.wParam & 255),
                           flags | 0x200 | uint32_t((msg.lParam >> 16) & 511), now);
}

void Editor::pump(const uint32_t& pendingGestures) {
    using Clock = std::chrono::steady_clock;
    const auto deadline = Clock::now() + std::chrono::milliseconds(4);
    MSG msg;
    for (int i = 0; i < 256 && !pendingGestures; ++i) {
        // Give control requests a turn after a slow callback. Check before
        // removing the next message, including after a consumed shortcut.
        if (i && Clock::now() >= deadline) break;
        if (!PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE)) break;
        if (msg.hwnd && (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN) &&
            GetClassLongPtrW(msg.hwnd, GCLP_WNDPROC) == reinterpret_cast<ULONG_PTR>(dispatch)) {
            auto frame = reinterpret_cast<Editor*>(GetWindowLongPtrW(msg.hwnd, GWLP_USERDATA));
            if (frame && frame->key(msg)) continue;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}
