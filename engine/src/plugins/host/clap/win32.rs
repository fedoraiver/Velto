use std::{
    ptr::{null, null_mut},
    sync::OnceLock,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    w,
};

const STYLE: u32 = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
const CLASS: *const u16 = w!("Velto.CLAP.Frame");
unsafe extern "system" fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: this class belongs to the worker. Defer destruction until callbacks return.
    unsafe {
        if msg == WM_CLOSE {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
            return 0;
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

pub(in super::super) fn pump_messages() {
    // SAFETY: no other pump exists in CLAP-only racks.
    unsafe {
        let mut msg = MSG::default();
        for _ in 0..256 {
            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

pub(super) struct Frame {
    pub(super) hwnd: HWND,
    plugin: Handle,
    api: Api,
    req: *const Requests,
    shown: bool,
    size: (u32, u32),
    dpi: u32,
}

impl Frame {
    pub(super) fn open(api: Api, plugin: Handle, req: &Requests) -> Option<Self> {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        // SAFETY: Instance retains the DLL, host requests and plug-in for the
        // frame lifetime. After create, every failure drops the partial view.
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
                w!("Velto · CLAP"),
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
            if !api.create.unwrap()(plugin, PLATFORM.as_ptr(), false) {
                DestroyWindow(hwnd);
                return None;
            }
            let mut frame = Self {
                hwnd,
                api,
                plugin,
                req,
                shown: false,
                size: (0, 0),
                dpi: 0,
            };
            req.close.store(false, Ordering::Release);
            req.size.store(0, Ordering::Release);
            req.active.store(true, Ordering::Release);
            if !frame.scale()
                || !api.parent.unwrap()(
                    plugin,
                    &Parent {
                        api: PLATFORM.as_ptr(),
                        view: hwnd,
                    },
                )
                || !api.show.unwrap()(plugin)
            {
                return None;
            }
            frame.shown = true;
            if !frame.refresh() {
                return None;
            }
            Some(frame)
        }
    }

    fn scale(&mut self) -> bool {
        // SAFETY: the CLAP win32 API measures the embedded area in physical pixels.
        unsafe {
            self.dpi = GetDpiForWindow(self.hwnd).max(1);
            if let Some(set) = self.api.scale {
                set(self.plugin, f64::from(self.dpi) / 96.);
            }
            let (mut w, mut h) = (0, 0);
            self.api.size.unwrap()(self.plugin, &mut w, &mut h) && self.resize(w, h)
        }
    }

    pub(super) fn scale_editor(
        &mut self,
        dpi: u32,
        zoom: f32,
    ) -> velto_protocol::editor_surface::ScaleStatus {
        use velto_protocol::editor_surface::ScaleStatus;
        self.dpi = dpi;
        let Some(set) = self.api.scale else {
            return ScaleStatus::Unsupported;
        };
        // SAFETY: the embedded view and GUI extension live on this thread.
        unsafe {
            if !set(self.plugin, f64::from(dpi) / 96. * f64::from(zoom)) {
                return ScaleStatus::Unsupported;
            }
            let (mut w, mut h) = (0, 0);
            if self.api.size.unwrap()(self.plugin, &mut w, &mut h) && self.resize(w, h) {
                ScaleStatus::Applied
            } else {
                ScaleStatus::Error
            }
        }
    }

    pub(super) fn fit(&mut self, width: u32, height: u32) -> bool {
        // SAFETY: the embedded view and GUI extension live on this thread.
        // A refused resize is normal. Keep the last accepted size and clip.
        unsafe {
            // Leaving a Wrapper also resets its zoom on the same monitor.
            if !self.scale() {
                return false;
            }
            let (mut w, mut h) = (width.min(8192), height.min(8192));
            if self.api.can_resize.is_some_and(|can| can(self.plugin))
                && self
                    .api
                    .adjust
                    .is_some_and(|adjust| adjust(self.plugin, &mut w, &mut h))
                && valid(w, h)
                && (w, h) != self.size
                && self.api.set_size.is_some_and(|set| set(self.plugin, w, h))
            {
                return self.resize(w, h);
            }
        }
        self.resize(self.size.0, self.size.1)
    }

    fn resize(&mut self, w: u32, h: u32) -> bool {
        if !valid(w, h) {
            return false;
        }
        let mut bounds = RECT {
            left: 0,
            top: 0,
            right: w as i32,
            bottom: h as i32,
        };
        // SAFETY: this thread owns the frame. The client dimensions are bounded.
        unsafe {
            if AdjustWindowRectExForDpi(
                &mut bounds,
                GetWindowLongW(self.hwnd, GWL_STYLE) as u32,
                0,
                GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32,
                self.dpi,
            ) == 0
                || SetWindowPos(
                    self.hwnd,
                    null_mut(),
                    0,
                    0,
                    bounds.right - bounds.left,
                    bounds.bottom - bounds.top,
                    SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOACTIVATE,
                ) == 0
            {
                return false;
            }
        }
        self.size = (w, h);
        true
    }

    pub(super) fn refresh(&mut self) -> bool {
        // SAFETY: requests remain allocated until after Frame::drop.
        unsafe {
            let req = &*self.req;
            if req.close.load(Ordering::Acquire)
                || IsWindow(self.hwnd) == 0
                || GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) != 0
            {
                return false;
            }
            if GetWindowLongW(self.hwnd, GWL_STYLE) as u32 & WS_POPUP == 0
                && GetDpiForWindow(self.hwnd) != self.dpi
                && !self.scale()
            {
                return false;
            }
            let next = req.size.swap(0, Ordering::AcqRel);
            if next != 0 && !self.resize((next >> 32) as u32, next as u32) {
                return self
                    .api
                    .set_size
                    .is_some_and(|set| set(self.plugin, self.size.0, self.size.1));
            }
        }
        true
    }
    pub(super) fn focus(&self) -> bool {
        // SAFETY: only the owning worker invokes this method.
        unsafe {
            if IsIconic(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_RESTORE);
            }
            SetForegroundWindow(self.hwnd) != 0
        }
    }
    pub(super) fn focused(&self) -> bool {
        unsafe { GetForegroundWindow() == self.hwnd }
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: the worker drops the child view before its parent and the plug-in.
        unsafe {
            let req = &*self.req;
            req.active.store(false, Ordering::Release);
            if self.shown && !req.close.load(Ordering::Acquire) {
                self.api.hide.unwrap()(self.plugin);
            }
            self.api.destroy.unwrap()(self.plugin);
            DestroyWindow(self.hwnd);
        }
    }
}
