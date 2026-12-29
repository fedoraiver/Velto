use super::hit_test::{Hit, Layout, Window, screen_point};
use egui::{Context, Id, Rect, ResizeDirection, ViewportId};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    System::Threading::GetCurrentThreadId,
    UI::{
        HiDpi::GetDpiForWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GWL_STYLE, GetClientRect, GetCursorPos, GetWindowLongW, GetWindowRect,
            GetWindowThreadProcessId, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT,
            HTMAXBUTTON, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed, WM_NCDESTROY,
            WM_NCHITTEST, WS_CHILD, WS_MAXIMIZEBOX, WS_THICKFRAME, WindowFromPoint,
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

fn key() -> Id {
    Id::new("velto-main-window-frame")
}

/// Called once in the root app creator, with the default decorations still enabled.
pub(crate) fn install(cc: &eframe::CreationContext<'_>) {
    let Some(window) = cc.winit_window() else {
        return;
    };
    let Ok(RawWindowHandle::Win32(handle)) = cc.window_handle().map(|w| w.as_raw()) else {
        return;
    };
    let hwnd = handle.hwnd.get() as HWND;
    let required = WS_THICKFRAME | WS_MAXIMIZEBOX;
    // SAFETY: cc owns the live root window. Subclass helpers require its owning thread.
    unsafe {
        if ROOT.get().is_some()
            || GetWindowThreadProcessId(hwnd, null_mut()) != GetCurrentThreadId()
            || GetWindowLongW(hwnd, GWL_STYLE) as u32 & (WS_CHILD | required) != required
            || GetDpiForWindow(hwnd) == 0
            || SetWindowSubclass(hwnd, Some(subclass), SUBCLASS, 0) == 0
        {
            return;
        }
    }

    // winit keeps the native sizing and maximize styles and handles WM_NCCALCSIZE,
    // including the work area of the destination monitor when maximized.
    ROOT.set(Some(Root { hwnd, layout: None }));
    window.set_decorations(false);
    if window.is_decorated() || !client_covers_frame(hwnd) {
        uninstall(hwnd);
        window.set_decorations(true);
        return;
    }
    cc.egui_ctx
        .data_mut(|d| d.insert_temp(key(), hwnd as isize));
}

fn client_covers_frame(hwnd: HWND) -> bool {
    let mut client = RECT::default();
    let mut outer = RECT::default();
    // SAFETY: Both rectangles are writable. Maximized frames extend beyond the work area.
    unsafe {
        GetClientRect(hwnd, &mut client) != 0
            && GetWindowRect(hwnd, &mut outer) != 0
            && (IsZoomed(hwnd) != 0
                || (client.right == outer.right - outer.left
                    && client.bottom == outer.bottom - outer.top))
    }
}

fn uninstall(hwnd: HWND) {
    if ROOT.get().is_some_and(|r| r.hwnd == hwnd) {
        ROOT.set(None);
    }
    // SAFETY: Called on the window thread at rollback or WM_NCDESTROY. A callback
    // remaining after a failed removal has no snapshot and just forwards messages.
    unsafe { RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS) };
}

fn root(ctx: &Context) -> Option<Root> {
    ROOT.get().filter(|r| {
        ctx.viewport_id() == ViewportId::ROOT
            && ctx.data(|d| d.get_temp::<isize>(key())) == Some(r.hwnd as isize)
    })
}

pub(crate) fn active(ctx: &Context) -> bool {
    root(ctx).is_some()
}

/// Publish after drawing the title bar. None clears the previous button target.
pub(crate) fn update(ctx: &Context, maximize: Option<Rect>) {
    if let Some(mut root) = root(ctx) {
        root.layout = ctx.input(|i| {
            Layout::new(
                i.viewport_rect(),
                i.pixels_per_point(),
                i.viewport().native_pixels_per_point?,
                maximize,
            )
        });
        ROOT.set(Some(root));
    }
}

pub(crate) fn maximize_hovered(ctx: &Context) -> bool {
    let Some(root) = root(ctx) else {
        return false;
    };
    let mut point = POINT::default();
    // SAFETY: A non-client mouse move bypasses egui. Query the pointer without
    // synthesizing mouse events or highlighting through another window.
    unsafe {
        GetCursorPos(&mut point) != 0
            && root.hit(point) == Some(Hit::Maximize)
            && WindowFromPoint(point) == root.hwnd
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
                return None;
            }
            let style = GetWindowLongW(self.hwnd, GWL_STYLE) as u32;
            Window {
                size: [client.right, client.bottom],
                dpi: GetDpiForWindow(self.hwnd),
                can_resize: style & WS_THICKFRAME != 0 && IsZoomed(self.hwnd) == 0,
                can_maximize: style & WS_MAXIMIZEBOX != 0,
            }
        };
        window.hit([point.x, point.y], self.layout)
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
        if let Some(hit) = root.hit(POINT { x, y }) {
            use ResizeDirection::*;
            let code = match hit {
                Hit::Client => HTCLIENT,
                Hit::Maximize => HTMAXBUTTON,
                Hit::Resize(North) => HTTOP,
                Hit::Resize(NorthEast) => HTTOPRIGHT,
                Hit::Resize(East) => HTRIGHT,
                Hit::Resize(SouthEast) => HTBOTTOMRIGHT,
                Hit::Resize(South) => HTBOTTOM,
                Hit::Resize(SouthWest) => HTBOTTOMLEFT,
                Hit::Resize(West) => HTLEFT,
                Hit::Resize(NorthWest) => HTTOPLEFT,
            };
            return code as LRESULT;
        }
    }
    // SAFETY: Forward the original message exactly once. Windows owns the native
    // button clicks, Snap and resizing. winit still receives WM_CLOSE and DPI changes.
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}
