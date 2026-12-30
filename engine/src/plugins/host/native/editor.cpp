#include "editor.h"
#include "pluginterfaces/gui/iplugviewcontentscalesupport.h"
#include <algorithm>

using namespace Steinberg;

namespace {
constexpr auto windowClass = L"Velto.VST3.Frame";
constexpr float contentScale(UINT dpi, float zoom) {
    return static_cast<float>(dpi) / 96.f * zoom;
}
static_assert(contentScale(144, 1.25f) == 1.875f && contentScale(192, 0.5f) == 1.f);

bool textInput(HWND window) {
    const auto focus = GetFocus();
    if (!focus || focus == window || !IsChild(window, focus)) return false;
    wchar_t name[128]{};
    GetClassNameW(focus, name, 128);
    return !_wcsicmp(name, L"Edit") || !_wcsnicmp(name, L"RichEdit", 8) ||
           (SendMessageW(focus, WM_GETDLGCODE, 0, 0) & (DLGC_WANTCHARS | DLGC_WANTALLKEYS));
}
}

int32_t Editor::scale(UINT dpi, float zoom) try {
    if (!view || !hwnd || !dpi || !(zoom >= 0.25f && zoom <= 8.f)) return -1;
    if (dpi == lastDpi && zoom == lastZoom) return scaleResult;
    lastDpi = dpi;
    lastZoom = zoom;
    scaleResult = -1;

    // A missing extension or an unimplemented method is a capability limit.
    // A failed call on a supported view must remain distinguishable.
    IPlugViewContentScaleSupport* raw = nullptr;
    const auto queried = view->queryInterface(IPlugViewContentScaleSupport::iid,
                                               reinterpret_cast<void**>(&raw));
    if (queried == kNoInterface || queried == kNotImplemented) return scaleResult = 1;
    if (queried != kResultOk || !raw) return -1;
    auto support = owned(raw);
    const auto before = resizeSerial;
    const auto result = support->setContentScaleFactor(contentScale(dpi, zoom));
    if (result == kNotImplemented || result == kResultFalse) return scaleResult = 1;
    if (result != kResultOk || !view || !hwnd) return -1;

    // A synchronous resizeView already established the new client. Avoid
    // undoing it if the view updates its getSize result on the next pump.
    Rect rect{};
    if (attached && before == resizeSerial &&
        (view->getSize(&rect) != kResultOk || !size(rect, false))) return -1;
    return scaleResult = 0;
} catch (...) {
    return scaleResult = -1;
}

bool Editor::size(Rect rect, bool fromView) {
    if (!view || !hwnd || resizing || rect.left || rect.top ||
        rect.right <= 0 || rect.bottom <= 0 || rect.right > 16384 || rect.bottom > 16384)
        return false;
    resizing = true;
    RECT client{};
    GetClientRect(hwnd, &client);
    if (client.right != rect.right || client.bottom != rect.bottom) {
        RECT bounds{0, 0, rect.right, rect.bottom};
        if (!AdjustWindowRectExForDpi(&bounds, GetWindowLongW(hwnd, GWL_STYLE), FALSE,
                                      GetWindowLongW(hwnd, GWL_EXSTYLE), GetDpiForWindow(hwnd)) ||
            !SetWindowPos(hwnd, nullptr, 0, 0, bounds.right - bounds.left, bounds.bottom - bounds.top,
                          SWP_NOMOVE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE)) {
            resizing = false;
            return false;
        }
    }
    Rect current{};
    bool accepted = true;
    if (view && (fromView || attached) && (view->getSize(&current) != kResultOk ||
        current.right != rect.right || current.bottom != rect.bottom || fromView))
        accepted = view->onSize(&rect) == kResultOk;
    resizing = false;
    return hwnd && accepted;
}

tresult PLUGIN_API Editor::resizeView(View* sender, Rect* rect) {
    if (sender != view.get() || !rect || !size(*rect, true)) return kResultFalse;
    ++resizeSerial;
    return kResultOk;
}

LRESULT CALLBACK Editor::dispatch(HWND window, UINT msg, WPARAM w, LPARAM l) {
    auto self = reinterpret_cast<Editor*>(GetWindowLongPtrW(window, GWLP_USERDATA));
    if (self && self->view) {
        switch (msg) {
        case WM_CLOSE:
            self->close();
            return 0;
        case WM_DESTROY:
            // Owner teardown can bypass WM_CLOSE. Detach before the children die.
            SetWindowLongPtrW(window, GWLP_USERDATA, 0);
            self->hwnd = nullptr;
            self->close();
            break;
        case WM_ACTIVATE:
            if (LOWORD(w) == WA_INACTIVE) self->shortcuts.clear();
            self->view->onFocus(LOWORD(w) != WA_INACTIVE);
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
            if (GetWindowLongW(window, GWL_STYLE) & WS_POPUP) return 0;
            self->scale(HIWORD(w), 1.f);
            if (self->hwnd == window)
                SetWindowPos(window, nullptr, rect.left, rect.top, 0, 0,
                             SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            return 0;
        }
        case WM_SIZE:
            if (w != SIZE_MINIMIZED && self->attached && !self->resizing &&
                !(GetWindowLongW(window, GWL_STYLE) & WS_POPUP)) {
                Rect rect{0, 0, LOWORD(l), HIWORD(l)};
                if (self->view->canResize() == kResultTrue)
                    self->view->checkSizeConstraint(&rect);
                else self->view->getSize(&rect);
                self->size(rect, false);
            }
            break;
        }
    }
    return DefWindowProcW(window, msg, w, l);
}

bool Editor::open(Vst::IEditController* controller) {
    if (hwnd) return focus();
    if (!controller) return false;
    view = owned(controller->createView(Vst::ViewType::kEditor));
    if (!view || view->isPlatformTypeSupported(kPlatformTypeHWND) != kResultTrue) {
        view.reset();
        return false;
    }
    WNDCLASSW wc{};
    wc.hInstance = GetModuleHandleW(nullptr);
    wc.lpszClassName = windowClass;
    wc.lpfnWndProc = dispatch;
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    RegisterClassW(&wc);
    DWORD style = WS_OVERLAPPEDWINDOW;
    if (view->canResize() != kResultTrue) style &= ~(WS_MAXIMIZEBOX | WS_THICKFRAME);
    hwnd = CreateWindowW(windowClass, L"Velto · VST3", style, CW_USEDEFAULT, CW_USEDEFAULT,
                         640, 480, nullptr, nullptr, wc.hInstance, nullptr);
    if (!hwnd) { view.reset(); return false; }
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(this));
    if (view->setFrame(this) != kResultOk) { close(); return false; }
    scale(GetDpiForWindow(hwnd), 1.f);
    Rect rect{};
    const auto before = resizeSerial;
    if (!view || view->getSize(&rect) != kResultOk || !size(rect, false) ||
        view->attached(hwnd, kPlatformTypeHWND) != kResultOk || !hwnd) {
        close();
        return false;
    }
    attached = true;
    // A view can reject scaling until it has a parent.
    if (scaleResult != 0) lastDpi = 0;
    // Some views settle on a different size during attachment.
    if (before == resizeSerial && view->getSize(&rect) == kResultOk) size(rect, false);
    if (!attached || !hwnd) return false;
    ShowWindow(hwnd, SW_SHOW);
    return true;
}

HWND Editor::window(uint32_t width, uint32_t height) {
    if (!attached || !hwnd || GetWindowThreadProcessId(hwnd, nullptr) != GetCurrentThreadId() ||
        GetWindowLongPtrW(hwnd, GWLP_USERDATA) != reinterpret_cast<LONG_PTR>(this)) return nullptr;
    if (width && height && (GetWindowLongW(hwnd, GWL_STYLE) & WS_POPUP)) {
        Rect rect{0, 0, int32_t(std::min(width, 16384u)), int32_t(std::min(height, 16384u))};
        // Fixed or constrained views keep their own dimensions inside the worker clip.
        if (view->canResize() != kResultTrue || view->checkSizeConstraint(&rect) != kResultOk ||
            !size(rect, false)) {
            if (!view || view->getSize(&rect) != kResultOk || !size(rect, false)) return nullptr;
        }
    }
    return hwnd;
}

bool Editor::focus() {
    if (!hwnd) return false;
    if (IsIconic(hwnd)) ShowWindow(hwnd, SW_RESTORE);
    SetForegroundWindow(hwnd);
    return true;
}

void Editor::close() {
    if (!view) return;
    if (hwnd) SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    if (attached) view->removed();
    attached = false;
    lastDpi = 0;
    view->setFrame(nullptr);
    view.reset();
    if (hwnd) DestroyWindow(hwnd);
    hwnd = nullptr;
    composing = false;
    shortcuts.clear();
}

bool Editor::eligible() const {
    GUITHREADINFO info{sizeof(GUITHREADINFO)};
    return attached && hwnd && !composing && GetFocus() == hwnd && GetForegroundWindow() == hwnd &&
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
    out.open = attached;
    out.focused = attached && GetForegroundWindow() == hwnd;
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
    MSG msg;
    for (int i = 0; i < 256 && !pendingGestures && PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE); ++i) {
        if (msg.hwnd && (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN) &&
            GetClassLongPtrW(msg.hwnd, GCLP_WNDPROC) == reinterpret_cast<ULONG_PTR>(dispatch)) {
            auto frame = reinterpret_cast<Editor*>(GetWindowLongPtrW(msg.hwnd, GWLP_USERDATA));
            if (frame && frame->key(msg)) continue;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}
