//! Route semantic input to this editor's children, never to the global desktop.
#[path = "input_policy.rs"]
mod input_policy;

use super::capture::Capture;
use input_policy::{Dispatch, Windows, live_frame};
use std::ptr::null_mut;
use velto_local::editor::Input;
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{ClientToScreen, ScreenToClient},
    System::Threading::GetCurrentThreadId,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Default)]
pub(super) struct Relay(Dispatch);

impl Relay {
    pub(super) fn cancel(&mut self, frame: HWND) {
        self.0.cancel(&mut Native {
            frame,
            owner: null_mut(),
            capture: None,
        });
    }

    pub(super) fn pump(&mut self, frame: HWND, owner: HWND, capture: &Capture) -> bool {
        let channel = &capture.channel;
        self.0.pump(
            &mut Native {
                frame,
                owner,
                capture: Some(capture),
            },
            channel.size(),
            |apply| channel.drain(apply),
            || channel.cancel(),
        )
    }
}

struct Native<'a> {
    frame: HWND,
    owner: HWND,
    capture: Option<&'a Capture>,
}

impl Native<'_> {
    fn screen(&self, event: Input) -> Option<POINT> {
        let mut point = POINT {
            x: event.x.into(),
            y: event.y.into(),
        };
        // SAFETY: the input is relative to the full, verified frame client.
        (unsafe { ClientToScreen(self.frame, &mut point) } != 0).then_some(point)
    }
}

impl Windows for Native<'_> {
    fn active_owner(&self) -> Option<HWND> {
        let capture = self.capture?;
        let channel = &capture.channel;
        let mut client = RECT::default();
        // SAFETY: placement verified the studio PID, class and caption. Check
        // again after callbacks that can activate a dialog or resize the view
        // while the remaining events still refer to the old client pixels.
        (live_frame(channel, capture.input_publications())
            && !self.owner.is_null()
            && self.usable(self.frame)
            && unsafe {
                GetForegroundWindow() == self.owner
                    && GetWindow(self.frame, GW_OWNER) == self.owner
                    && IsWindowVisible(self.owner) != 0
                    && IsWindowEnabled(self.owner) != 0
                    && IsIconic(self.owner) == 0
                    && IsIconic(self.frame) == 0
                    && GetClientRect(self.frame, &mut client) != 0
                    && [client.right as u32, client.bottom as u32] == channel.size()
            })
        .then_some(self.owner)
    }

    fn owns(&self, target: HWND) -> bool {
        // SAFETY: exclude owned dialogs, reparented children, other instances
        // on this thread and vendor windows running on their own threads.
        unsafe {
            !self.frame.is_null()
                && !target.is_null()
                && GetWindowThreadProcessId(target, null_mut()) == GetCurrentThreadId()
                && GetAncestor(target, GA_ROOT) == self.frame
                && (target == self.frame
                    || GetWindowThreadProcessId(self.frame, null_mut()) == GetCurrentThreadId())
        }
    }

    fn usable(&self, target: HWND) -> bool {
        // SAFETY: these queries borrow a live window on this thread.
        self.owns(target) && unsafe { IsWindowVisible(target) != 0 && IsWindowEnabled(target) != 0 }
    }

    fn capture(&self) -> HWND {
        // SAFETY: read this UI thread's capture without acquiring it.
        unsafe { GetCapture() }
    }

    fn release(&mut self, target: HWND) {
        // SAFETY: a cancel or button-up handler may have transferred capture.
        if self.owns(target) && self.capture() == target {
            unsafe { ReleaseCapture() };
        }
    }

    fn hit(&self, event: Input) -> Option<HWND> {
        let screen = self.screen(event)?;
        let mut target = self.frame;
        for _ in 0..32 {
            let mut point = screen;
            // SAFETY: descend one level of our visible hierarchy at a time.
            let child = unsafe {
                if !self.usable(target) || ScreenToClient(target, &mut point) == 0 {
                    return None;
                }
                ChildWindowFromPointEx(
                    target,
                    point,
                    CWP_SKIPDISABLED | CWP_SKIPINVISIBLE | CWP_SKIPTRANSPARENT,
                )
            };
            if child == target {
                return Some(target);
            }
            target = child;
        }
        None
    }

    fn point(&self, target: HWND, event: Input) -> Option<[i32; 2]> {
        let mut point = self.screen(event)?;
        // SAFETY: wheel messages keep screen coordinates. Other messages
        // need the receiving child's origin, including after a capture transfer.
        if !matches!(event.kind, Input::WHEEL | Input::HORIZONTAL)
            && unsafe { ScreenToClient(target, &mut point) } == 0
        {
            return None;
        }
        Some([point.x, point.y])
    }

    fn scan(&self, key: u16) -> u32 {
        // SAFETY: keyboard-layout lookup only.
        unsafe { MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC_EX) }
    }

    fn send(&mut self, target: HWND, message: u32, wp: usize, lp: isize) {
        // SAFETY: recheck even cleanup messages. The peer cannot choose a
        // HWND, a message number or a pointer. All payloads are scalars.
        if self.owns(target) {
            unsafe { SendMessageW(target, message, wp, lp) };
        }
    }

    fn preview(&mut self, down: bool) {
        super::super::super::mouse::relay(self.frame, down);
    }
}
