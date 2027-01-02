//! JUCE verifies a hit with WindowFromPoint. Only an uncloaked, correctly
//! clipped client can satisfy that check and receive the real input sequence.
use super::*;
use surface::{FramePixels, Order, Viewport};
use velto_local::editor::Mailbox;
use velto_protocol::editor_surface::EditorStream;
use windows_sys::Win32::{
    Graphics::Gdi::{
        CombineRgn, CreateRectRgn, DeleteObject, GetWindowRgn, HRGN, NULLREGION, RGN_DIFF,
        SetWindowRgn,
    },
    UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture},
};

pub(super) struct Direct {
    child: HWND,
    stream: Option<(EditorStream, Mailbox)>,
    region: Option<AppliedRegion>,
    behind_since: Option<Instant>,
}

#[derive(Clone, Copy)]
struct AppliedRegion {
    surface: EditorSurface,
    requested: Viewport,
    origin: (i32, i32),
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
                        behind_since: None,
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
        self.behind_since = None;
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

    fn clip(
        &mut self,
        instance: &Instance,
        root: HWND,
        surface: EditorSurface,
        requested: Viewport,
        size: (i32, i32),
    ) -> Option<(i32, i32)> {
        // Measure after the hidden move, including any DPI quantization.
        let origin = client_origin(root, size)?;
        let pixels = FrameSpace::enter(root, size)?.pixels;
        let view = pixels.rebase(requested, origin)?;
        let physical = FramePixels::new(size, size)?;
        let allowed = if pixels == physical {
            None
        } else {
            Some(Region::build(surface, view, physical, 0)?)
        };
        // Windows can round the offset and extent separately. Only a proven
        // overshoot merits one tighter attempt, still hidden and revalidated.
        for guard in [0, 1] {
            let region = Region::build(surface, view, pixels, guard)?;
            // SAFETY: Windows owns the region only after a successful transfer.
            if unsafe { SetWindowRgn(root, region.0, 1) } == 0 {
                return None;
            }
            std::mem::forget(region);
            // Retain the cleanup obligation even if readback fails.
            self.region = Some(AppliedRegion {
                surface,
                requested,
                origin,
            });
            if frame(instance) != Some(root)
                || client_origin(root, size) != Some(origin)
                || unsafe { IsWindowVisible(root) != 0 }
            {
                return None;
            }
            if let Some(allowed) = &allowed
                && !allowed.contains_window(root)?
            {
                continue;
            }
            return Some(origin);
        }
        None
    }
}

struct Region(HRGN);

impl Region {
    fn rect((left, top, right, bottom): (i32, i32, i32, i32)) -> Option<Self> {
        // SAFETY: all coordinates are bounded by the verified client.
        let handle = unsafe { CreateRectRgn(left, top, right, bottom) };
        (!handle.is_null()).then(|| Self(handle))
    }

    fn build(
        surface: EditorSurface,
        view: Viewport,
        pixels: FramePixels,
        guard: i32,
    ) -> Option<Self> {
        let region = Self::rect(pixels.region(view.bounds, false, guard))?;
        // Scroll and clip in the original physical space before rounding.
        for bounds in surface.client_occlusions(view.bounds) {
            let hole = Self::rect(pixels.region(bounds, true, guard))?;
            // SAFETY: both regions are live and owned locally.
            if unsafe { CombineRgn(region.0, region.0, hole.0, RGN_DIFF) } == RGN_ERROR {
                return None;
            }
        }
        Some(region)
    }

    fn contains_window(&self, root: HWND) -> Option<bool> {
        let actual = Self::rect((0, 0, 0, 0))?;
        // SAFETY: GetWindowRgn copies into a private region. Subtract the
        // permitted pixels from that copy without mutating the window.
        unsafe {
            if GetWindowRgn(root, actual.0) == RGN_ERROR {
                return None;
            }
            let result = CombineRgn(actual.0, actual.0, self.0, RGN_DIFF);
            (result != RGN_ERROR).then_some(result == NULLREGION)
        }
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        // SAFETY: successfully transferred regions are no longer held here.
        unsafe { DeleteObject(self.0) };
    }
}

fn same_rect(a: RECT, b: RECT) -> bool {
    (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
}

fn client_origin(root: HWND, size: (i32, i32)) -> Option<(i32, i32)> {
    let details = info(root)?;
    let r = details.rcClient;
    (same_rect(details.rcWindow, r)
        && (r.right.checked_sub(r.left)?, r.bottom.checked_sub(r.top)?) == size)
        .then_some((r.left, r.top))
}

fn order(studio: Studio, root: HWND) -> Order {
    // SAFETY: read the desktop stack without changing any other window.
    surface::order(
        studio.hwnd,
        root,
        |w| unsafe { GetWindow(w, GW_HWNDPREV) },
        |w| info(w).map(|i| i.dwExStyle),
    )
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
        // A quantized origin must remain exactly where the verified clip was
        // applied. Repeating the original move every pump would cancel drags.
        let cached = direct.region.filter(|r| {
            r.surface == self.surface
                && r.requested == view
                && client_origin(root, size) == Some(r.origin)
        });
        if !self.permitted(plan) {
            return self.suspend(instance);
        }
        let origin = if let Some(cached) = cached {
            cached.origin
        } else {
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
            let Some(origin) =
                self.direct
                    .as_mut()
                    .unwrap()
                    .clip(instance, root, self.surface, view, size)
            else {
                return false;
            };
            if !self.permitted(plan) || client_origin(root, size) != Some(origin) {
                return self.suspend(instance);
            }
            origin
        };
        // SAFETY: show the clipped frame in place before ordering it.
        if unsafe { IsWindowVisible(root) == 0 } {
            if !visibility(root, true) || frame(instance) != Some(root) {
                return false;
            }
            if !self.permitted(plan) || client_origin(root, size) != Some(origin) {
                return self.suspend(instance);
            }
        }
        const FLAGS: u32 = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        let above = match order(self.studio, root) {
            Order::Above => true,
            Order::Retry => false,
            Order::After(anchor) => {
                if !foreground(self.studio, root) {
                    return self.suspend(instance);
                }
                // SAFETY: change only our own verified frame. The anchor is
                // a relative position, never a target for window operations.
                let moved = unsafe { SetWindowPos(root, anchor, 0, 0, 0, 0, FLAGS) };
                if frame(instance) != Some(root) {
                    return false;
                }
                // A predecessor can change bands concurrently. Undo any
                // accidental promotion before allowing input or restoring.
                unsafe {
                    if GetWindowLongW(root, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 {
                        SetWindowPos(root, HWND_NOTOPMOST, 0, 0, 0, 0, FLAGS | SWP_HIDEWINDOW);
                        return false;
                    }
                }
                if !self.permitted(plan) || client_origin(root, size) != Some(origin) {
                    return self.suspend(instance);
                }
                moved != 0 && order(self.studio, root) == Order::Above
            }
        };
        let direct = self.direct.as_mut().unwrap();
        if above {
            direct.behind_since = None;
            return true;
        }
        // A transient stack change can race activation. Bound retries so a
        // permanently covered editor cannot report success indefinitely.
        let since = direct.behind_since.get_or_insert_with(Instant::now);
        since.elapsed() < std::time::Duration::from_secs(1)
            && visibility(root, false)
            && frame(instance) == Some(root)
    }
}
