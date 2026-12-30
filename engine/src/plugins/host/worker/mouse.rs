//! Observe client presses without taking messages from the native pump.
//! This worker has one UI thread and at most one instrument, in slot zero.
use super::{EditorActivity, pointer::Pointer};
use std::{cell::Cell, ptr::null_mut, time::Instant};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::*,
};

thread_local! {
    static FRAME: Cell<HWND> = const { Cell::new(null_mut()) };
    static RELAY: Cell<Pointer> = Cell::default();
    static NATIVE: Cell<Pointer> = Cell::default();
}

/// Synchronous child messages bypass WH_MOUSE. Only the selected instrument
/// frame may renew the existing bounded activity signal.
pub(super) fn relay(frame: HWND, down: bool) {
    if !frame.is_null() && FRAME.get() == frame {
        let mut pointer = RELAY.get();
        pointer.button(Instant::now(), true, down);
        RELAY.set(pointer);
    }
}

fn belongs_to(frame: HWND, window: HWND) -> bool {
    // SAFETY: these are borrowed handles from our UI thread. GA_ROOT keeps
    // the owned popup separate from its desktop owner in embedded mode.
    unsafe {
        !frame.is_null()
            && !window.is_null()
            && GetAncestor(window, GA_ROOT) == frame
            && GetWindowThreadProcessId(window, null_mut()) == GetCurrentThreadId()
            && IsWindowVisible(window) != 0
            && IsIconic(frame) == 0
    }
}

unsafe extern "system" fn observe(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    // SAFETY: forward every message unchanged. WH_MOUSE supplies the target
    // only for a removed mouse message with HC_ACTION.
    let result = unsafe { CallNextHookEx(null_mut(), code, message, data) };
    if result == 0
        && code == HC_ACTION as i32
        && data != 0
        && matches!(
            message as u32,
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_LBUTTONUP
        )
    {
        let window = unsafe { (*(data as *const MOUSEHOOKSTRUCT)).hwnd };
        if belongs_to(FRAME.get(), window) {
            let mut pointer = NATIVE.get();
            pointer.button(Instant::now(), true, message as u32 != WM_LBUTTONUP);
            NATIVE.set(pointer);
        }
    }
    result
}

#[derive(Default)]
pub(super) struct Observer {
    hook: HHOOK,
}

impl Observer {
    pub(super) fn target(&mut self, frame: Option<HWND>) {
        let frame = frame.unwrap_or(null_mut());
        if FRAME.replace(frame) == frame {
            return;
        }
        NATIVE.set(Pointer::default());
        RELAY.set(Pointer::default());
        // SAFETY: observe only this worker's own window thread. Failure
        // disables preview for this view and never blocks vendor input.
        unsafe {
            if !self.hook.is_null() {
                UnhookWindowsHookEx(self.hook);
                self.hook = null_mut();
            }
            if !frame.is_null() {
                self.hook =
                    SetWindowsHookExW(WH_MOUSE, Some(observe), null_mut(), GetCurrentThreadId());
            }
        }
    }

    pub(super) fn poll(&self) -> EditorActivity {
        let now = Instant::now();
        // Native messages for other windows on this thread must neither
        // shorten a relayed hold nor extend its independent 30-second cap.
        let mut relay = RELAY.get();
        let relayed = relay.poll(now, true);
        RELAY.set(relay);
        let mut pointer = NATIVE.get();
        let captured = pointer.held() && {
            let mut gui = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: query capture on this UI thread only, with a sized buffer.
            unsafe {
                GetGUIThreadInfo(GetCurrentThreadId(), &mut gui) != 0
                    && belongs_to(FRAME.get(), gui.hwndCapture)
            }
        };
        let activity = pointer.poll(now, captured);
        NATIVE.set(pointer);
        activity.max(relayed)
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        self.target(None);
    }
}
