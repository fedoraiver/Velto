//! An embedded CLAP view keeps its own keystrokes. Only the worker main
//! thread owns the frame. Host callbacks merely post bounded requests.
use super::{Handle, Host};
use std::{
    ffi::{c_char, c_void},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
#[cfg(windows)]
const PLATFORM: &std::ffi::CStr = c"win32";
#[cfg(target_os = "macos")]
const PLATFORM: &std::ffi::CStr = c"cocoa";

#[repr(C)]
struct Parent {
    api: *const c_char,
    view: *mut c_void,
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
                .is_some_and(|f| unsafe { f(plugin, PLATFORM.as_ptr(), false) })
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

#[cfg(windows)]
include!("win32.rs");

#[cfg(target_os = "macos")]
include!("cocoa.rs");
