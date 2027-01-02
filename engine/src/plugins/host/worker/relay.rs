//! Native Win32 interaction replaces synthesized client messages. The only
//! synchronous notification at a forced handoff cancels an existing gesture
//! inside the same verified frame. No input is queued for the next mode.
use super::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture};

fn belongs(root: HWND, window: HWND) -> bool {
    // SAFETY: only query borrowed handles. Never follow an owned dialog.
    unsafe {
        !window.is_null()
            && GetWindowThreadProcessId(window, null_mut()) == GetCurrentThreadId()
            && GetAncestor(window, GA_ROOT) == root
    }
}

pub(super) fn cancel(instance: &Instance, root: HWND) -> bool {
    if frame(instance) != Some(root) {
        return false;
    }
    // SAFETY: cancel only this instance's same-thread capture. The
    // callback can release or transfer it, or destroy the entire view.
    unsafe {
        let target = GetCapture();
        if belongs(root, target) {
            SendMessageW(target, WM_CANCELMODE, 0, 0);
            if frame(instance) != Some(root) {
                return false;
            }
            if GetCapture() == target && belongs(root, target) {
                ReleaseCapture();
            }
        }
    }
    frame(instance) == Some(root)
}
