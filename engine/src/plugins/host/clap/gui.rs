//! An embedded CLAP view keeps its own keystrokes. Only the worker main
//! thread owns the frame. Host callbacks merely post bounded requests.
use super::{Handle, Host, reuse::Resume};
use std::{
    ffi::{c_char, c_void},
    ptr::{null, null_mut},
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering},
    },
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::{
            Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*,
        },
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
    // A retained GUI can be destroyed by its vendor while resize and
    // request_hide are disabled. It must never receive another show.
    unsafe { requests(host) }
        .close
        .store(true, Ordering::Release);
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
// Keep the identity in the window itself. A recycled HWND can have the right
// class and thread but belong to a different CLAP instance in this rack.
const CLOSING: isize = 1;
const HIDDEN: isize = 2;
const FLAGS: isize = CLOSING | HIDDEN;
unsafe extern "system" fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: this class belongs to the worker. Defer destruction until callbacks return.
    unsafe {
        if msg == WM_CLOSE {
            let tag = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, tag | CLOSING);
            return 0;
        }
        if msg == WM_WINDOWPOSCHANGING
            && lp != 0
            && GetWindowLongPtrW(hwnd, GWLP_USERDATA) & HIDDEN != 0
        {
            // Only placement can reveal the measured parent after open.
            (*(lp as *mut WINDOWPOS)).flags &= !SWP_SHOWWINDOW;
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
    hwnd: HWND,
    tag: isize,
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
        static NEXT: AtomicIsize = AtomicIsize::new(4);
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
            let tag = NEXT.fetch_add(4, Ordering::Relaxed);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, tag | HIDDEN);
            if tag == 0 || GetWindowLongPtrW(hwnd, GWLP_USERDATA) != (tag | HIDDEN) {
                DestroyWindow(hwnd);
                return None;
            }
            req.close.store(false, Ordering::Release);
            req.size.store(0, Ordering::Release);
            if !api.create.unwrap()(plugin, c"win32".as_ptr(), false) {
                if GetWindowLongPtrW(hwnd, GWLP_USERDATA) & !FLAGS == tag {
                    DestroyWindow(hwnd);
                }
                return None;
            }
            let mut frame = Self {
                hwnd,
                tag,
                api,
                plugin,
                req,
                shown: false,
                size: (0, 0),
                dpi: 0,
            };
            req.active.store(true, Ordering::Release);
            if !frame.live()
                || !frame.scale()
                || !api.parent.unwrap()(
                    plugin,
                    &Parent {
                        api: c"win32".as_ptr(),
                        hwnd,
                    },
                )
                || !frame.show()
                || !frame.ready_for_placement()
            {
                return None;
            }
            Some(frame)
        }
    }

    pub(super) fn window(&self) -> HWND {
        // SAFETY: read only the host's opaque identity on the owning thread.
        unsafe {
            if GetWindowThreadProcessId(self.hwnd, null_mut()) == GetCurrentThreadId()
                && GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) & !FLAGS == self.tag
            {
                self.hwnd
            } else {
                null_mut()
            }
        }
    }

    fn closing(&self) -> bool {
        // SAFETY: the instance owns requests until after the frame is dropped.
        unsafe {
            (*self.req).close.load(Ordering::Acquire)
                || GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) & !HIDDEN == (self.tag | CLOSING)
        }
    }

    fn live(&self) -> bool {
        !self.window().is_null() && !self.closing()
    }

    fn show(&mut self) -> bool {
        // SAFETY: this instance owns the created view. Keep its parent hidden
        // through show and any synchronous resize or close callbacks.
        unsafe {
            if !self.live() || !self.api.show.unwrap()(self.plugin) {
                return false;
            }
            self.shown = true;
            self.refresh()
        }
    }

    fn ready_for_placement(&self) -> bool {
        // SAFETY: release the visibility guard only once callbacks and input
        // checks have finished and the original parent is still hidden.
        unsafe {
            self.live()
                && IsWindowVisible(self.hwnd) == 0
                && SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, self.tag) == (self.tag | HIDDEN)
        }
    }

    fn owns_input(&self, target: HWND) -> bool {
        // SAFETY: never send cleanup to an owned dialog, another plug-in or
        // the studio, even when a handler transfers capture synchronously.
        unsafe {
            !target.is_null()
                && self.live()
                && GetWindowThreadProcessId(target, null_mut()) == GetCurrentThreadId()
                && GetAncestor(target, GA_ROOT) == self.hwnd
        }
    }

    fn idle(&self) -> bool {
        // SAFETY: a filtered peek includes the frame's children. Fall back to
        // destruction instead of removing messages from the worker's queue.
        unsafe {
            let mut msg = MSG::default();
            for (first, last) in [
                (WM_INPUT, WM_INPUT),
                (WM_KEYFIRST, WM_KEYLAST),
                (WM_IME_STARTCOMPOSITION, WM_IME_COMPOSITION),
                (WM_MOUSEFIRST, WM_MOUSELAST),
                (WM_NCMOUSEMOVE, WM_NCXBUTTONDBLCLK),
                (WM_NCMOUSEHOVER, WM_MOUSELEAVE),
                (WM_TOUCH, WM_TOUCH),
                (WM_POINTERUPDATE, WM_POINTERLEAVE),
                (WM_CLOSE, WM_CLOSE),
            ] {
                if !self.live() || PeekMessageW(&mut msg, self.hwnd, first, last, PM_NOREMOVE) != 0
                {
                    return false;
                }
            }
            self.inactive()
                && GetWindow(self.hwnd, GW_ENABLEDPOPUP) == self.hwnd
                && self.owns_children()
        }
    }

    fn owns_children(&self) -> bool {
        #[derive(Default)]
        struct Children {
            owned: bool,
            visible: bool,
        }
        unsafe extern "system" fn visit(child: HWND, data: LPARAM) -> i32 {
            // SAFETY: enumeration is synchronous. A foreign thread has its
            // own input queue, which this worker cannot check or cancel.
            unsafe {
                let children = &mut *(data as *mut Children);
                children.owned =
                    GetWindowThreadProcessId(child, null_mut()) == GetCurrentThreadId();
                // The host parent is still hidden, so check the child style.
                children.visible |= GetWindowLongW(child, GWL_STYLE) as u32 & WS_VISIBLE != 0;
                i32::from(children.owned)
            }
        }
        let mut children = Children::default();
        // SAFETY: the local state outlives all callbacks. Also decline a
        // parent with no remaining vendor child, even if hide returned true.
        unsafe { EnumChildWindows(self.hwnd, Some(visit), (&raw mut children) as LPARAM) };
        children.owned && (!self.shown || children.visible)
    }

    fn inactive(&self) -> bool {
        // SAFETY: check the host parent without calling the hidden plug-in.
        unsafe {
            self.live()
                && !self.owns_input(GetFocus())
                && !self.owns_input(GetCapture())
                && GetActiveWindow() != self.hwnd
                && GetWindow(self.hwnd, GW_OWNER).is_null()
                && GetWindowLongW(self.hwnd, GWL_STYLE) as u32
                    & (WS_CHILD | WS_POPUP | WS_DISABLED | WS_VISIBLE | WS_MINIMIZE | WS_MAXIMIZE)
                    == 0
        }
    }

    pub(super) fn parked(&self) -> bool {
        // SAFETY: a hidden GUI loses eligibility if its child disappears.
        self.inactive()
            && unsafe {
                GetWindowLongPtrW(self.hwnd, GWLP_USERDATA) == (self.tag | HIDDEN)
                    && !GetWindow(self.hwnd, GW_CHILD).is_null()
            }
    }

    pub(super) fn hide(&mut self) -> bool {
        // SAFETY: placement has already stopped the relay and hidden the
        // parent. Native focus and capture may still belong to a child.
        unsafe {
            if !self.live()
                || IsWindowVisible(self.hwnd) != 0
                || SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, self.tag | HIDDEN) != self.tag
            {
                return false;
            }
            let target = GetCapture();
            if self.owns_input(target) {
                SendMessageW(target, WM_CANCELMODE, 0, 0);
                if self.owns_input(target) && GetCapture() == target {
                    ReleaseCapture();
                }
            }
            if self.owns_input(GetFocus()) {
                SetFocus(null_mut());
            }
            if !self.idle() || !self.parked() {
                return false;
            }
            let req = &*self.req;
            req.active.store(false, Ordering::Release);
            req.size.store(0, Ordering::Release);
            self.shown = false;
            self.api.hide.unwrap()(self.plugin) && self.idle() && self.parked()
        }
    }

    pub(super) fn resume(&mut self) -> Resume {
        if !self.idle() || !self.parked() {
            return Resume::Recreate;
        }
        // SAFETY: the original instance and host still own this GUI. Refresh
        // native DPI and size before placement negotiates a new Wrapper zoom.
        unsafe {
            let req = &*self.req;
            req.size.store(0, Ordering::Release);
            req.active.store(true, Ordering::Release);
        }
        if self.scale() && self.parked() && self.show() && self.idle() && self.ready_for_placement()
        {
            Resume::Shown
        } else if self.closing() {
            Resume::Cancelled
        } else {
            Resume::Recreate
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
            self.live() && self.api.size.unwrap()(self.plugin, &mut w, &mut h) && self.resize(w, h)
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
        if !valid(w, h) || !self.live() {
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
        self.live()
    }

    pub(super) fn refresh(&mut self) -> bool {
        // SAFETY: requests remain allocated until after Frame::drop.
        unsafe {
            let req = &*self.req;
            if !self.live() {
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
        if !self.live() {
            return false;
        }
        // SAFETY: only the owning worker invokes this method.
        unsafe {
            if IsIconic(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_RESTORE);
            }
            self.live() && SetForegroundWindow(self.hwnd) != 0
        }
    }
    pub(super) fn focused(&self) -> bool {
        self.live() && unsafe { GetForegroundWindow() == self.hwnd }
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
            if !self.window().is_null() {
                DestroyWindow(self.hwnd);
            }
        }
    }
}
