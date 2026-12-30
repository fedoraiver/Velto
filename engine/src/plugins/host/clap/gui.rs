//! An embedded CLAP view keeps its own keystrokes. Only the worker main
//! thread owns the frame. Host callbacks merely post bounded requests.
use super::{Handle, Host};
use std::{
    ffi::{c_char, c_void},
    ptr::{null, null_mut},
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    w,
};

#[repr(C)]
struct Parent {
    api: *const c_char,
    hwnd: HWND,
}

type ViewCall = unsafe extern "C" fn(Handle) -> bool;
type Unused = Option<unsafe extern "C" fn()>;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Api {
    supports: Option<unsafe extern "C" fn(Handle, *const c_char, bool) -> bool>,
    preferred: Unused,
    create: Option<unsafe extern "C" fn(Handle, *const c_char, bool) -> bool>,
    destroy: Option<unsafe extern "C" fn(Handle)>,
    scale: Option<unsafe extern "C" fn(Handle, f64) -> bool>,
    size: Option<unsafe extern "C" fn(Handle, *mut u32, *mut u32) -> bool>,
    can_resize: Option<ViewCall>,
    hints: Unused,
    adjust: Option<unsafe extern "C" fn(Handle, *mut u32, *mut u32) -> bool>,
    set_size: Option<unsafe extern "C" fn(Handle, u32, u32) -> bool>,
    parent: Option<unsafe extern "C" fn(Handle, *const Parent) -> bool>,
    transient: Unused,
    title: Unused,
    show: Option<ViewCall>,
    hide: Option<ViewCall>,
}

impl Api {
    pub(super) fn supported(&self, plugin: Handle) -> bool {
        // SAFETY: called only after plugin.init on the owning thread.
        self.create.is_some()
            && self.destroy.is_some()
            && self.size.is_some()
            && self.parent.is_some()
            && self.show.is_some()
            && self.hide.is_some()
            && self
                .supports
                .is_some_and(|f| unsafe { f(plugin, c"win32".as_ptr(), false) })
    }
}

#[repr(C)]
struct HostApi {
    hints: extern "C" fn(*const Host),
    resize: unsafe extern "C" fn(*const Host, u32, u32) -> bool,
    show: extern "C" fn(*const Host) -> bool,
    hide: unsafe extern "C" fn(*const Host) -> bool,
    closed: unsafe extern "C" fn(*const Host, bool),
}

#[derive(Default)]
pub(super) struct Requests {
    active: AtomicBool,
    close: AtomicBool,
    size: AtomicU64,
}

unsafe fn requests<'a>(host: *const Host) -> &'a Requests {
    // SAFETY: CLAP passes the host from create. Its stable allocation outlives destroy.
    unsafe { &(*(*host).data.cast::<super::Requests>()).view }
}

extern "C" fn hints(_: *const Host) {}
extern "C" fn show(_: *const Host) -> bool {
    // Only a new local decision can open a view.
    false
}
unsafe extern "C" fn hide(host: *const Host) -> bool {
    let req = unsafe { requests(host) };
    if !req.active.load(Ordering::Acquire) {
        return false;
    }
    req.close.store(true, Ordering::Release);
    true
}
unsafe extern "C" fn closed(host: *const Host, _: bool) {
    unsafe {
        hide(host);
    }
}
fn valid(w: u32, h: u32) -> bool {
    (1..=8192).contains(&w) && (1..=8192).contains(&h)
}
unsafe extern "C" fn resize(host: *const Host, w: u32, h: u32) -> bool {
    let req = unsafe { requests(host) };
    if !valid(w, h) || !req.active.load(Ordering::Acquire) {
        return false;
    }
    req.size
        .store((u64::from(w) << 32) | u64::from(h), Ordering::Release);
    true
}
pub(super) fn host() -> *const c_void {
    static API: HostApi = HostApi {
        hints,
        resize,
        show,
        hide,
        closed,
    };
    (&raw const API).cast()
}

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
            if !api.create.unwrap()(plugin, c"win32".as_ptr(), false) {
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
                        api: c"win32".as_ptr(),
                        hwnd,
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
            ShowWindow(hwnd, SW_SHOW);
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
