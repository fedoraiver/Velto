//! A retained frame is never represented by a caller-supplied integer.
use super::{EditorMetrics, Input, metrics};
use std::{ffi::c_void, ptr::NonNull};

unsafe extern "C" {
    fn velto_editor_new(clap: bool) -> *mut c_void;
    fn velto_editor_drop(frame: *mut c_void);
    fn velto_editor_parent(frame: *mut c_void) -> *mut c_void;
    fn velto_editor_size(frame: *mut c_void, width: u32, height: u32) -> bool;
    fn velto_editor_measure(frame: *mut c_void, size: *mut f64) -> bool;
    fn velto_editor_visible(frame: *mut c_void, show: bool, focus: bool) -> bool;
    fn velto_editor_focused(frame: *mut c_void) -> bool;
    fn velto_editor_front(pid: u32) -> bool;
    fn velto_editor_cancel(frame: *mut c_void);
    fn velto_editor_input(
        frame: *mut c_void,
        kind: u8,
        code: u16,
        mods: u8,
        x: f64,
        y: f64,
    ) -> bool;
    fn velto_editor_copy(frame: *mut c_void, width: u32, height: u32, pixels: *mut u8) -> bool;
    fn velto_editor_pump();
}

pub(in super::super) fn pump() {
    // SAFETY: the worker calls this only on its main thread.
    unsafe {
        velto_editor_pump();
    }
}

// NonNull keeps this owner !Send and !Sync. Only the constructor can create it.
pub(in super::super) struct Window(NonNull<c_void>);

impl Window {
    pub(in super::super) fn new(format: &str) -> Option<Self> {
        // SAFETY: the adapter refuses a non-main thread and returns one retain.
        NonNull::new(unsafe { velto_editor_new(format == "CLAP") }).map(Self)
    }

    pub(in super::super) fn parent(&self) -> Option<*mut c_void> {
        // SAFETY: the view is owned by the retained window through detach.
        NonNull::new(unsafe { velto_editor_parent(self.0.as_ptr()) }).map(NonNull::as_ptr)
    }

    pub(in super::super) fn resize(&self, width: u32, height: u32) -> bool {
        // SAFETY: all adapter calls borrow a live retain on the creating thread.
        (1..=8192).contains(&width)
            && (1..=8192).contains(&height)
            && unsafe { velto_editor_size(self.0.as_ptr(), width, height) }
    }

    pub(in super::super) fn metrics(&self, zoom: Option<f32>) -> Option<EditorMetrics> {
        let mut size = [0.; 3];
        // SAFETY: the adapter writes three doubles after checking attachment.
        if !unsafe { velto_editor_measure(self.0.as_ptr(), size.as_mut_ptr()) } {
            return None;
        }
        metrics([size[0], size[1]], size[2], zoom)
    }

    pub(in super::super) fn live(&self) -> bool {
        self.metrics(None).is_some()
    }

    pub(in super::super) fn show(&self, visible: bool) -> bool {
        // SAFETY: the caller has verified this view's placement.
        unsafe { velto_editor_visible(self.0.as_ptr(), visible, false) }
    }

    pub(in super::super) fn focus(&self) -> bool {
        // SAFETY: focus is requested only for a visible standalone view.
        unsafe { velto_editor_visible(self.0.as_ptr(), true, true) }
    }

    pub(in super::super) fn focused(&self) -> bool {
        // SAFETY: read only this frame, without changing application focus.
        unsafe { velto_editor_focused(self.0.as_ptr()) }
    }

    pub(in super::super) fn cancel(&self) {
        // SAFETY: called before detachment while the parent is retained.
        unsafe {
            velto_editor_cancel(self.0.as_ptr());
        }
    }

    pub(in super::super) fn front(&self, pid: u32) -> bool {
        // SAFETY: identity check only. No external window is messaged.
        unsafe { velto_editor_front(pid) }
    }

    pub(in super::super) fn input(&self, event: Input, [w, h]: [u32; 2]) -> bool {
        let fraction = |pos: i16, size: u32| (f64::from(pos) + 0.5) / f64::from(size);
        // SAFETY: Route checked the event and this exact image. The adapter
        // rechecks live descendants before dispatching an AppKit event.
        unsafe {
            velto_editor_input(
                self.0.as_ptr(),
                event.kind,
                event.code,
                event.modifiers,
                fraction(event.x, w),
                fraction(event.y, h),
            )
        }
    }

    pub(in super::super) fn copy(&self, [w, h]: [u32; 2], pixels: &mut Vec<u8>) -> bool {
        let Some(bytes) = (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            .filter(|n| (4..=64 * 1024 * 1024).contains(n))
        else {
            return false;
        };
        pixels.resize(bytes, 0);
        // SAFETY: the adapter checks and copies exactly w*h BGRA pixels.
        unsafe { velto_editor_copy(self.0.as_ptr(), w, h, pixels.as_mut_ptr()) }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: consume exactly the constructor's retain, after vendor detach.
        unsafe {
            velto_editor_drop(self.0.as_ptr());
        }
    }
}
