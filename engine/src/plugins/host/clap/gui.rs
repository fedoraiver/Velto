//! An embedded CLAP view keeps its own keystrokes. Only the worker main
//! thread owns the frame. Host callbacks merely post bounded requests.
use super::{Handle, Host};
#[cfg(target_os = "macos")]
use crate::plugins::clap_ffi::CLAP_WINDOW_API_COCOA as PLATFORM;
#[cfg(windows)]
use crate::plugins::clap_ffi::CLAP_WINDOW_API_WIN32 as PLATFORM;
pub(super) use crate::plugins::clap_ffi::clap_plugin_gui as Api;
use crate::plugins::clap_ffi::{
    clap_host_gui as HostApi, clap_window as Parent, clap_window__bindgen_ty_1 as View,
};
use std::{
    ffi::c_void,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

impl Api {
    pub(super) fn supported(&self, plugin: Handle) -> bool {
        // SAFETY: called only after plugin.init on the owning thread.
        self.create.is_some()
            && self.destroy.is_some()
            && self.get_size.is_some()
            && self.set_parent.is_some()
            && self.show.is_some()
            && self.hide.is_some()
            && self
                .is_api_supported
                .is_some_and(|f| unsafe { f(plugin, PLATFORM.as_ptr(), false) })
    }
}

#[derive(Default)]
pub(super) struct Requests {
    active: AtomicBool,
    close: AtomicBool,
    size: AtomicU64,
}

unsafe fn requests<'a>(host: *const Host) -> &'a Requests {
    // SAFETY: CLAP passes the host from create. Its stable allocation outlives destroy.
    unsafe { &(*(*host).host_data.cast::<super::Requests>()).view }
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
        resize_hints_changed: Some(hints),
        request_resize: Some(resize),
        request_show: Some(show),
        request_hide: Some(hide),
        closed: Some(closed),
    };
    (&raw const API).cast()
}

#[cfg(windows)]
include!("win32.rs");

#[cfg(target_os = "macos")]
include!("cocoa.rs");
