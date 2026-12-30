use super::{
    Mode,
    hit_test::{Hit, Layout, Window, screen_point},
};
use egui::{Context, ResizeDirection};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
        ScreenToClient,
    },
    System::Threading::GetCurrentThreadId,
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GWL_STYLE, GetClientRect, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
            HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HTNOWHERE, HTRIGHT, HTTOP,
            HTTOPLEFT, HTTOPRIGHT, IsZoomed, WM_NCDESTROY, WM_NCHITTEST, WS_CHILD, WS_MAXIMIZEBOX,
            WS_THICKFRAME,
        },
    },
};

#[derive(Clone, Copy)]
struct Root {
    hwnd: HWND,
    layout: Option<Layout>,
}

// One main window per UI thread. Copy the snapshot before calling Win32, which
// can re-enter the subclass. No borrowed pointers or egui locks enter the callback.
thread_local! {
    static ROOT: Cell<Option<Root>> = const { Cell::new(None) };
}

const SUBCLASS: usize = 1;

/// Called once in the root app creator, with the default decorations still enabled.
pub(crate) fn install(cc: &eframe::CreationContext<'_>) -> Mode {
    let Some(window) = cc.winit_window() else {
        return Mode::Native;
    };
    let Ok(RawWindowHandle::Win32(handle)) = cc.window_handle().map(|w| w.as_raw()) else {
        return Mode::Native;
    };
    let hwnd = handle.hwnd.get() as HWND;
    let required = WS_THICKFRAME | WS_MAXIMIZEBOX;
    // SAFETY: cc owns the live root window. Only change our own top-level frame.
    unsafe {
        if GetWindowThreadProcessId(hwnd, null_mut()) != GetCurrentThreadId()
            || GetWindowLongW(hwnd, GWL_STYLE) as u32 & (WS_CHILD | required) != required
        {
            return Mode::Native;
        }
    }

    // winit keeps the native sizing and maximize styles and handles WM_NCCALCSIZE,
    // including the work area of the destination monitor when maximized.
    Mode::configure(
        |enabled| window.set_decorations(enabled),
        || !window.is_decorated() && client_covers_frame(hwnd),
        || install_resize(hwnd),
    )
}

fn install_resize(hwnd: HWND) -> Option<isize> {
    // SAFETY: The verified root is live and this is its owning thread.
    unsafe {
        if ROOT.get().is_some()
            || GetDpiForWindow(hwnd) == 0
            || SetWindowSubclass(hwnd, Some(subclass), SUBCLASS, 0) == 0
        {
            return None;
        }
    }
    ROOT.set(Some(Root { hwnd, layout: None }));
    Some(hwnd as isize)
}

fn client_covers_frame(hwnd: HWND) -> bool {
    let mut client = RECT::default();
    let mut expected = RECT::default();
    let mut origin = POINT::default();
    // SAFETY: All outputs are local. Winit fits a maximized client to the
    // monitor work area, while the outer frame can extend beyond it.
    unsafe {
        if IsZoomed(hwnd) != 0 {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if monitor.is_null() || GetMonitorInfoW(monitor, &mut info) == 0 {
                return false;
            }
            expected = info.rcWork;
        } else if GetWindowRect(hwnd, &mut expected) == 0 {
            return false;
        }
        GetClientRect(hwnd, &mut client) != 0
            && ClientToScreen(hwnd, &mut origin) != 0
            && origin.x == expected.left
            && origin.y == expected.top
            && client.right == expected.right - expected.left
            && client.bottom == expected.bottom - expected.top
    }
}

fn uninstall(hwnd: HWND) {
    if ROOT.get().is_some_and(|r| r.hwnd == hwnd) {
        ROOT.set(None);
    }
    // SAFETY: Called on the window thread at WM_NCDESTROY. A callback
    // remaining after a failed removal has no snapshot and just forwards messages.
    unsafe { RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS) };
}

pub(super) fn update(hwnd: isize, ctx: &Context) {
    if let Some(mut root) = ROOT.get().filter(|r| r.hwnd as isize == hwnd) {
        root.layout = ctx.input(|i| {
            Layout::new(
                i.viewport_rect(),
                i.pixels_per_point(),
                i.viewport().native_pixels_per_point?,
            )
        });
        ROOT.set(Some(root));
    }
}

impl Root {
    fn hit(self, mut point: POINT) -> Option<Hit> {
        let mut client = RECT::default();
        // SAFETY: The snapshot belongs to this thread's live root. Both outputs are local.
        let window = unsafe {
            if ScreenToClient(self.hwnd, &mut point) == 0
                || GetClientRect(self.hwnd, &mut client) == 0
            {
                return Some(Hit::Client);
            }
            let style = GetWindowLongW(self.hwnd, GWL_STYLE) as u32;
            Window {
                size: [client.right, client.bottom],
                dpi: GetDpiForWindow(self.hwnd),
                can_resize: style & WS_THICKFRAME != 0 && IsZoomed(self.hwnd) == 0,
            }
        };
        window.hit([point.x, point.y], self.layout)
    }
}

pub(super) fn hit_code(hit: Option<Hit>) -> u32 {
    use ResizeDirection::*;
    match hit {
        None => HTNOWHERE,
        Some(Hit::Client) => HTCLIENT,
        Some(Hit::Resize(North)) => HTTOP,
        Some(Hit::Resize(NorthEast)) => HTTOPRIGHT,
        Some(Hit::Resize(East)) => HTRIGHT,
        Some(Hit::Resize(SouthEast)) => HTBOTTOMRIGHT,
        Some(Hit::Resize(South)) => HTBOTTOM,
        Some(Hit::Resize(SouthWest)) => HTBOTTOMLEFT,
        Some(Hit::Resize(West)) => HTLEFT,
        Some(Hit::Resize(NorthWest)) => HTTOPLEFT,
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        uninstall(hwnd);
    } else if message == WM_NCHITTEST
        && let Some(root) = ROOT.get().filter(|r| r.hwnd == hwnd)
    {
        let [x, y] = screen_point(lparam);
        return hit_code(root.hit(POINT { x, y })) as LRESULT;
    }
    // SAFETY: Forward the original message exactly once, including WM_CLOSE
    // and DPI changes. All title bar buttons receive ordinary client input.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
