#include "editor.h"
#include "pluginterfaces/gui/iplugviewcontentscalesupport.h"
#include <algorithm>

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

void Editor::scale(UINT dpi) {
    if (auto v = U::cast<IPlugViewContentScaleSupport>(view))
        v->setContentScaleFactor(static_cast<float>(dpi) / 96.f);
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
        AdjustWindowRectExForDpi(&bounds, GetWindowLongW(hwnd, GWL_STYLE), FALSE, 0, GetDpiForWindow(hwnd));
        SetWindowPos(hwnd, nullptr, 0, 0, bounds.right - bounds.left, bounds.bottom - bounds.top,
                     SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    Rect current{};
    if ((fromView || attached) && (view->getSize(&current) != kResultOk ||
        current.right != rect.right || current.bottom != rect.bottom || fromView))
        view->onSize(&rect);
    resizing = false;
    return true;
}

tresult PLUGIN_API Editor::resizeView(View* sender, Rect* rect) {
    return sender == view.get() && rect && size(*rect, true) ? kResultOk : kResultFalse;
}

LRESULT CALLBACK Editor::dispatch(HWND window, UINT msg, WPARAM w, LPARAM l) {
    auto self = reinterpret_cast<Editor*>(GetWindowLongPtrW(window, GWLP_USERDATA));
    if (self && self->view) {
        switch (msg) {
        case WM_CLOSE:
            self->close();
            return 0;
        case WM_ACTIVATE:
            self->view->onFocus(LOWORD(w) != WA_INACTIVE);
            break;
        case WM_DPICHANGED: {
            const auto rect = *reinterpret_cast<const RECT*>(l);
            self->scale(HIWORD(w));
            SetWindowPos(window, nullptr, rect.left, rect.top, rect.right - rect.left,
                         rect.bottom - rect.top, SWP_NOZORDER | SWP_NOACTIVATE);
            return 0;
        }
        case WM_SIZE:
            if (w != SIZE_MINIMIZED && self->attached && !self->resizing) {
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
    scale(GetDpiForWindow(hwnd));
    Rect rect{};
    if (view->getSize(&rect) != kResultOk || !size(rect, false) ||
        view->attached(hwnd, kPlatformTypeHWND) != kResultOk) {
        close();
        return false;
    }
    attached = true;
    ShowWindow(hwnd, SW_SHOW);
    return true;
}

bool Editor::focus() {
    if (!hwnd) return false;
    if (IsIconic(hwnd)) ShowWindow(hwnd, SW_RESTORE);
    SetForegroundWindow(hwnd);
    return true;
}

void Editor::close() {
    if (!hwnd) return;
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    if (attached) view->removed();
    attached = false;
    view->setFrame(nullptr);
    view.reset();
    DestroyWindow(hwnd);
    hwnd = nullptr;
    count = 0;
}

void Editor::inspect(Status& out) {
    out.open = attached;
    out.focused = attached && GetForegroundWindow() == hwnd;
    out.text = out.focused && textInput(hwnd);
    out.count = count;
    std::copy_n(keys, count, out.keys);
    count = 0;
}

void Editor::key(const MSG& msg) {
    // Only report input directed at our own frame. Unknown plug-in child
    // controls may implement custom text editors. Never intercept their keys.
    if (count >= 32 || msg.hwnd != hwnd || GetFocus() != hwnd || textInput(hwnd)) return;
    auto down = [](int vk) { return (GetKeyState(vk) & 0x8000) != 0; };
    uint32_t flags = uint32_t(down(VK_CONTROL)) | (down(VK_MENU) << 1) | (down(VK_SHIFT) << 2) |
        ((down(VK_LWIN) || down(VK_RWIN)) << 3) | (((msg.lParam >> 30) & 1) << 4);
    keys[count++] = {static_cast<uint32_t>(msg.wParam), uint32_t((msg.lParam >> 16) & 511), flags};
}

void Editor::pump(const uint32_t& pendingGestures) {
    MSG msg;
    for (int i = 0; i < 256 && !pendingGestures && PeekMessageW(&msg, nullptr, 0, 0, PM_REMOVE); ++i) {
        if (msg.hwnd && (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN) &&
            GetClassLongPtrW(msg.hwnd, GCLP_WNDPROC) == reinterpret_cast<ULONG_PTR>(dispatch)) {
            auto frame = reinterpret_cast<Editor*>(GetWindowLongPtrW(msg.hwnd, GWLP_USERDATA));
            if (frame) frame->key(msg);
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}
