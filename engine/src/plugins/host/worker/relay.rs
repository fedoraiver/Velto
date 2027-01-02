//! Route semantic input to this editor's children, never to the global desktop.
#[path = "input_policy.rs"]
mod input_policy;

use super::{
    capture::{self, Capture},
    placement::{FrameSpace, Studio},
};
use input_policy::{Dispatch, Windows, live_frame, wheel};
use std::{cell::Cell, ptr::null_mut};
use velto_local::editor::Input;
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{ClientToScreen, ScreenToClient},
    System::Threading::GetCurrentThreadId,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Default)]
pub(super) struct Relay(Dispatch);

impl Relay {
    pub(super) fn cancel(&mut self, frame: HWND) {
        self.0.cancel(&mut Native {
            frame,
            source: None,
            mapping_failed: Cell::new(false),
        });
    }

    pub(super) fn pump(&mut self, frame: HWND, studio: Studio, capture: &Capture) -> Option<bool> {
        let channel = &capture.channel;
        let mut ui = Native {
            frame,
            source: Some((studio, capture)),
            mapping_failed: Cell::new(false),
        };
        let interacted = self.0.pump(
            &mut ui,
            channel.size(),
            |apply| channel.drain(apply),
            || channel.cancel(),
        );
        (!ui.mapping_failed.get()).then_some(interacted)
    }
}

struct Native<'a> {
    frame: HWND,
    source: Option<(Studio, &'a Capture)>,
    mapping_failed: Cell<bool>,
}

struct ScreenPoint {
    point: POINT,
    space: FrameSpace,
}

impl Native<'_> {
    fn screen(&self, event: Input) -> Option<ScreenPoint> {
        if !self.usable(self.frame) {
            return None;
        }
        let [width, height] = self.source?.1.channel.size();
        let Some(space) = FrameSpace::enter(self.frame, (width as i32, height as i32)) else {
            self.mapping_failed.set(true);
            return None;
        };
        let [x, y] = space.pixels.point(event.x, event.y);
        let mut point = POINT { x, y };
        // SAFETY: the point and frame origin now use the same units.
        if unsafe { ClientToScreen(self.frame, &mut point) } == 0 {
            self.mapping_failed.set(space.virtualized());
            return None;
        }
        Some(ScreenPoint { point, space })
    }

    fn location(&self, screen: &ScreenPoint, target: HWND, client: bool) -> Option<POINT> {
        if !self.usable(target) {
            return None;
        }
        let mut point = screen.point;
        let virtualized = screen.space.virtualized();
        // SAFETY: use only same-thread descendants of the checked frame.
        // A mixed-awareness child cannot consume its parent's logical point.
        unsafe {
            if (virtualized
                && AreDpiAwarenessContextsEqual(
                    GetWindowDpiAwarenessContext(target),
                    DPI_AWARENESS_CONTEXT_UNAWARE,
                ) == 0)
                || (client && ScreenToClient(target, &mut point) == 0)
            {
                self.mapping_failed.set(virtualized);
                return None;
            }
        }
        Some(point)
    }
}

impl Windows for Native<'_> {
    fn active_owner(&self) -> Option<HWND> {
        let (studio, capture) = self.source?;
        let owner = studio.hwnd;
        let channel = &capture.channel;
        let mut client = RECT::default();
        // SAFETY: placement verified the studio PID, class and caption. Check
        // again after callbacks that can activate a dialog or resize the view
        // while the remaining events still refer to the old client pixels.
        (live_frame(channel, capture.input_publications())
            && self.usable(self.frame)
            && studio.verifies(self.frame)
            && capture::cloaked(self.frame) == Some(true)
            && unsafe {
                GetForegroundWindow() == owner
                    && IsWindowVisible(owner) != 0
                    && IsWindowEnabled(owner) != 0
                    && IsIconic(owner) == 0
                    && IsIconic(self.frame) == 0
                    && GetClientRect(self.frame, &mut client) != 0
                    && [client.right as u32, client.bottom as u32] == channel.size()
            })
        .then_some(owner)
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
            let point = self.location(&screen, target, true)?;
            // SAFETY: descend one level of our visible hierarchy at a time.
            let child = unsafe {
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
        let screen = self.screen(event)?;
        // Wheel messages keep screen coordinates. Other messages
        // need the receiving child's origin, including after a capture transfer.
        let point = self.location(&screen, target, !wheel(event))?;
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
