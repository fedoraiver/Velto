//! JUCE verifies a hit with WindowFromPoint. Only an uncloaked, correctly
//! clipped client can satisfy that check and receive the real input sequence.
use super::*;
use surface::Viewport;
use velto_local::editor::Mailbox;
use velto_protocol::editor_surface::EditorStream;
use windows_sys::Win32::{
    Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, RGN_DIFF, SetWindowRgn},
    UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture},
};

pub(super) struct Direct {
    child: HWND,
    stream: Option<(EditorStream, Mailbox)>,
    region: Option<(EditorSurface, Viewport)>,
}

fn belongs(root: HWND, window: HWND) -> bool {
    // SAFETY: only query borrowed handles. Never follow an owned dialog.
    unsafe {
        !window.is_null()
            && GetWindowThreadProcessId(window, null_mut()) == GetCurrentThreadId()
            && GetAncestor(window, GA_ROOT) == root
    }
}

fn foreground(studio: Studio, root: HWND) -> bool {
    // SAFETY: neither foreground nor capture is acquired during placement.
    let active = unsafe { GetForegroundWindow() };
    active == studio.hwnd || active == root
}

impl Direct {
    pub(super) fn detect(root: HWND) -> Option<Self> {
        let client = info(root)?.rcClient;
        // SAFETY: inspect only immediate children. The parent can still be
        // hidden during open_embedded, so check the child's own visible bit.
        unsafe {
            let mut child = GetWindow(root, GW_CHILD);
            for _ in 0..32 {
                if child.is_null() {
                    break;
                }
                if belongs(root, child)
                    && surface::juce(class(child, &mut [0; 64]))
                    && let Some(details) = info(child)
                    && details.dwStyle & (WS_VISIBLE | WS_CHILD) == WS_VISIBLE | WS_CHILD
                    && same_rect(details.rcWindow, client)
                {
                    return Some(Self {
                        child,
                        stream: None,
                        region: None,
                    });
                }
                child = GetWindow(child, GW_HWNDNEXT);
            }
        }
        None
    }

    pub(super) fn suspend(
        &mut self,
        instance: &Instance,
        root: HWND,
        handoff: &mut Handoff,
    ) -> bool {
        if let Some((key, channel)) = &self.stream
            && channel.closed()
        {
            handoff.missing(*key);
            self.stream = None;
        }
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
        frame(instance) == Some(root) && visibility(root, false) && frame(instance) == Some(root)
    }

    pub(super) fn clear_region(&mut self, root: HWND) -> bool {
        if self.region.is_some() {
            // SAFETY: the original frame was verified to have no window region.
            unsafe {
                if SetWindowRgn(root, null_mut(), 1) == 0 {
                    return false;
                }
            }
            self.region = None;
        }
        true
    }

    fn clip(&mut self, root: HWND, surface: EditorSurface, view: Viewport) -> bool {
        let (left, top, right, bottom) = view.bounds;
        // SAFETY: assemble every subtraction while hidden. Windows owns
        // only the final region, and only after SetWindowRgn succeeds.
        unsafe {
            let region = CreateRectRgn(left, top, right, bottom);
            if region.is_null() {
                return false;
            }
            let complete = surface.client_occlusions(view.bounds).all(|(l, t, r, b)| {
                let hole = CreateRectRgn(l, t, r, b);
                if hole.is_null() {
                    return false;
                }
                let result = CombineRgn(region, region, hole, RGN_DIFF);
                DeleteObject(hole);
                result != RGN_ERROR
            });
            if !complete || SetWindowRgn(root, region, 1) == 0 {
                DeleteObject(region);
                return false;
            }
            self.region = Some((surface, view));
        }
        true
    }
}

fn same_rect(a: RECT, b: RECT) -> bool {
    (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
}

fn positioned(root: HWND, view: Viewport, size: (i32, i32)) -> bool {
    info(root).is_some_and(|details| {
        let r = details.rcClient;
        same_rect(details.rcWindow, r)
            && (r.left, r.top) == view.origin
            && (r.right.checked_sub(r.left), r.bottom.checked_sub(r.top))
                == (Some(size.0), Some(size.1))
    })
}

fn above(studio: Studio, root: HWND) -> bool {
    // SAFETY: a Studio click can bring it above its unowned editor. Avoid
    // raising already visible editors over each other every pump.
    unsafe {
        let mut prev = studio.hwnd;
        for _ in 0..256 {
            prev = GetWindow(prev, GW_HWNDPREV);
            if prev.is_null() || GetWindowLongW(prev, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 {
                return false;
            }
            if prev == root {
                return true;
            }
        }
    }
    false
}

impl Popup {
    fn permitted(&self, plan: Plan) -> bool {
        self.direct
            .as_ref()
            .and_then(|d| d.stream.as_ref())
            .is_some_and(|(key, channel)| {
                Some(*key) == self.surface.stream && channel.native_permitted()
            })
            && foreground(self.studio, self.frame)
            && self.verified()
            && surface::plan(self.surface, true, info(self.studio.hwnd).as_ref()) == plan
    }

    pub(super) fn show_direct(
        &mut self,
        instance: &Instance,
        plan: Plan,
        key: EditorStream,
    ) -> bool {
        let root = self.frame;
        let size = (key.width as i32, key.height as i32);
        let Some(direct) = &mut self.direct else {
            return false;
        };
        let current = direct.stream.as_ref().map(|(k, c)| (*k, c.closed()));
        match self.handoff.select(
            Instant::now(),
            key,
            client_size(root) == Some(size),
            current,
        ) {
            Binding::Restore => return false,
            Binding::Wait => return self.suspend(instance),
            Binding::Start => {
                if !direct.suspend(instance, root, &mut self.handoff) {
                    return false;
                }
                direct.stream = None;
                let Some(channel) =
                    Mailbox::connect(key.nonce, [key.width, key.height], self.studio.pid)
                else {
                    self.handoff.missing(key);
                    return true;
                };
                if !channel.request_native() {
                    return channel.closed();
                }
                direct.stream = Some((key, channel));
            }
            Binding::Use => {}
        }
        self.handoff.ready();
        let Some(view) = surface::viewport(self.surface, plan, size) else {
            return self.suspend(instance);
        };
        if !belongs(root, direct.child) || !surface::juce(class(direct.child, &mut [0; 64])) {
            return false;
        }
        let changed = direct.region != Some((self.surface, view));
        if !self.permitted(plan) {
            return self.suspend(instance);
        }
        if changed || !positioned(root, view, size) {
            if !self.suspend(instance) {
                return false;
            }
            // SAFETY: reposition the full, hidden client. A DPI change can
            // synchronously resize the editor, invalidating this placement.
            if unsafe {
                SetWindowPos(
                    root,
                    null_mut(),
                    view.origin.0,
                    view.origin.1,
                    0,
                    0,
                    POSITION | SWP_NOSIZE,
                )
            } == 0
                || frame(instance) != Some(root)
            {
                return false;
            }
            if client_size(root) != Some(size) {
                return self.suspend(instance);
            }
            if !positioned(root, view, size)
                || !self.direct.as_mut().unwrap().clip(root, self.surface, view)
                || frame(instance) != Some(root)
            {
                return false;
            }
        }
        // SAFETY: only the verified, clipped worker frame can be raised,
        // without activation or topmost status. Never raise over another app.
        unsafe {
            if IsWindowVisible(root) == 0 || !above(self.studio, root) {
                if !self.permitted(plan) {
                    return self.suspend(instance);
                }
                if SetWindowPos(
                    root,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                ) == 0
                    || frame(instance) != Some(root)
                    || IsWindowVisible(root) == 0
                {
                    return false;
                }
                if !self.permitted(plan) || !positioned(root, view, size) {
                    return self.suspend(instance);
                }
            }
        }
        true
    }
}
