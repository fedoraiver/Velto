//! The rack pumps Win32 messages. The worker owns this frame and calls the
//! editor only on its main thread. The plug-in retains keyboard focus.
use super::{Component, Host, abi::*};
use std::{
    ptr::{null, null_mut},
    sync::{Arc, OnceLock, atomic::Ordering},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    w,
};

const CLASS: *const u16 = w!("Velto.VST2.Frame");
const STYLE: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;

unsafe extern "system" fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: defer close until the current plug-in callback has returned.
    unsafe {
        if msg == WM_CLOSE {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
            return 0;
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

pub(super) struct Frame {
    pub(super) hwnd: HWND,
    handle: Handle,
    host: Arc<Host>,
    size: (i32, i32),
}

impl Frame {
    pub fn open(plugin: &Component) -> Option<Self> {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        // SAFETY: the component and DLL outlive the frame. After EditorOpen,
        // the frame pairs every exit (including a bad size) with EditorClose.
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let module = GetModuleHandleW(null());
            if !*REGISTERED.get_or_init(|| {
                RegisterClassW(&WNDCLASSW {
                    hInstance: module,
                    lpszClassName: CLASS,
                    lpfnWndProc: Some(dispatch),
                    hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                    ..Default::default()
                }) != 0
            }) {
                return None;
            }
            let hwnd = CreateWindowExW(
                0,
                CLASS,
                w!("Velto · VST2"),
                STYLE,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                640,
                480,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            if hwnd.is_null() {
                return None;
            }
            let mut frame = Self {
                hwnd,
                handle: plugin.handle,
                host: plugin.host.clone(),
                size: (0, 0),
            };
            frame.host.size.store(0, Ordering::Release);
            frame.host.editing.store(true, Ordering::Release);
            let result = frame.handle.send(Op::EditorOpen, 0, 0, hwnd, 0.);
            if result <= 0 && GetWindow(hwnd, GW_CHILD).is_null() {
                return None;
            }
            // Some editors know their size only after attaching to the parent.
            let mut rect: *const Rect = null();
            frame
                .handle
                .send(Op::EditorRect, 0, 0, (&raw mut rect).cast(), 0.);
            let size = frame.host.size.swap(0, Ordering::AcqRel);
            let (width, height) = if size != 0 {
                ((size >> 32) as i32, size as i32)
            } else {
                let r = rect.as_ref()?;
                (
                    i32::from(r.right) - i32::from(r.left),
                    i32::from(r.bottom) - i32::from(r.top),
                )
            };
            if !frame.resize(width, height) {
                return None;
            }
            ShowWindow(hwnd, SW_SHOW);
            Some(frame)
        }
    }

    fn resize(&mut self, width: i32, height: i32) -> bool {
        if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
            return false;
        }
        let mut r = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        // SAFETY: the client size is bounded and this thread owns the parent.
        let resized = unsafe {
            AdjustWindowRectExForDpi(
                &mut r,
                GetWindowLongW(self.hwnd, GWL_STYLE) as u32,
                0,
                GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32,
                GetDpiForWindow(self.hwnd),
            ) != 0
                && SetWindowPos(
                    self.hwnd,
                    null_mut(),
                    0,
                    0,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOACTIVATE,
                ) != 0
        };
        if resized {
            self.size = (width, height);
        }
        resized
    }

    pub(super) fn restore_size(&mut self) -> bool {
        self.resize(self.size.0, self.size.1)
    }

    pub fn refresh(&mut self) -> bool {
        // SAFETY: a close request only sets the frame's private marker.
        if unsafe { IsWindow(self.hwnd) == 0 || GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) != 0 } {
            return false;
        }
        self.handle.command(Op::EditorIdle, 0, 0);
        let size = self.host.size.swap(0, Ordering::AcqRel);
        size == 0 || self.resize((size >> 32) as i32, size as i32)
    }

    pub fn focus(&self) -> bool {
        // SAFETY: only reachable for an already open frame.
        unsafe {
            if IsIconic(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_RESTORE);
            }
            SetForegroundWindow(self.hwnd) != 0
        }
    }

    pub fn focused(&self) -> bool {
        unsafe { GetForegroundWindow() == self.hwnd }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        self.host.editing.store(false, Ordering::Release);
        self.handle.command(Op::EditorClose, 0, 0);
        // SAFETY: release the parent after the plug-in has detached its view.
        unsafe { DestroyWindow(self.hwnd) };
    }
}
