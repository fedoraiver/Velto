//! Place the worker-owned root without inspecting the vendor's window
//! classes. During composition the same frame can keep producing WGC frames.
use super::*;
#[path = "relay.rs"]
mod relay;
use std::sync::Arc;
use surface::{FramePixels, Order, Viewport};
use velto_local::editor::Mailbox;
use velto_plugin_view::win32::Region;
use velto_plugin_view::win32::{Interaction, Source};
use velto_protocol::editor_surface::EditorStream;

#[derive(Default)]
pub(super) struct Direct {
    stream: Option<(EditorStream, Arc<Mailbox>)>,
    capture: Option<Capture>,
    attempts: velto_plugin_view::CaptureAttempts,
    region: Option<AppliedRegion>,
    behind_since: Option<Instant>,
}

#[derive(Clone, Copy)]
struct AppliedRegion {
    surface: EditorSurface,
    requested: Viewport,
    origin: (i32, i32),
}

fn foreground(studio: Studio, root: HWND) -> bool {
    // SAFETY: neither foreground nor capture is acquired during placement.
    let active = unsafe { GetForegroundWindow() };
    active == studio.hwnd || active == root
}

impl Direct {
    pub(super) fn retire(&mut self) {
        self.capture = None;
        self.attempts = Default::default();
        self.stream = None;
    }

    pub(super) fn interactive(&self, expected: Option<EditorStream>) -> bool {
        self.stream
            .as_ref()
            .is_some_and(|(key, c)| Some(*key) == expected && c.native_visible())
    }

    pub(super) fn stop_capture(&mut self) {
        self.attempts = Default::default();
        if let Some(capture) = &self.capture {
            capture.stop();
            if capture.finished() {
                self.capture = None;
            }
        }
    }

    fn update_capture(&mut self, root: HWND) {
        let Some((key, channel)) = &self.stream else {
            return;
        };
        if !channel.preview_requested() {
            self.stop_capture();
            return;
        }
        if let Some(capture) = &mut self.capture {
            if !capture.stopping() {
                if capture.resume() == Health::Failed {
                    // A failed session is not retried on every pump.
                    capture.stop();
                }
                return;
            }
            if !capture.finished() {
                return;
            }
            // A brief gap between gestures can be visible only to the
            // producer. Re-arm after that gap, never after a driver fault.
            if capture.expired() {
                self.attempts = Default::default();
            }
            self.capture = None;
        }
        if let Some(permit) = self
            .attempts
            .acquire(Instant::now(), surface::CapturePermit::acquire)
        {
            self.capture = Capture::start(permit, root, channel.clone(), key.nonce);
        }
    }

    pub(super) fn suspend(
        &mut self,
        instance: &Instance,
        root: HWND,
        handoff: &mut Handoff,
    ) -> bool {
        self.behind_since = None;
        if let Some((key, channel)) = &self.stream {
            channel.presented_native(false);
            if channel.closed() {
                handoff.missing(*key);
                self.retire();
            }
        }
        if !self
            .stream
            .as_ref()
            .is_some_and(|(_, c)| c.preview_requested())
        {
            self.stop_capture();
        } else if let Some(c) = &mut self.capture {
            c.pause();
        }
        if frame(instance) != Some(root) {
            return false;
        }
        if !relay::cancel(instance, root) {
            return false;
        }
        frame(instance) == Some(root) && visibility(root, false) && frame(instance) == Some(root)
    }

    pub(super) fn clear_region(&mut self, root: HWND) -> bool {
        if self.region.is_some() {
            if !Source::current(root as usize).is_some_and(Source::clear_region) {
                return false;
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
        let source = Source::current(root as usize)?;
        let region = |pixels, guard| {
            Region::build(view, pixels, guard, surface.client_occlusions(view.bounds))
        };
        let allowed = if pixels == physical {
            None
        } else {
            Some(region(physical, 0)?)
        };
        // Windows can round the offset and extent separately. Only a proven
        // overshoot merits one tighter attempt, still hidden and revalidated.
        for guard in [0, 1] {
            region(pixels, guard)?.apply(source)?;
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
                && !allowed.contains_window(source)?
            {
                continue;
            }
            return Some(origin);
        }
        None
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
        self.direct.stream.as_ref().is_some_and(|(key, channel)| {
            Some(*key) == self.surface.stream && channel.native_permitted()
        }) && foreground(self.studio, self.frame)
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
        let direct = &mut self.direct;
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
                if !self.suspend(instance) {
                    return false;
                }
                self.direct.retire();
                let Some(channel) =
                    Mailbox::connect(key.nonce, [key.width, key.height], self.studio.pid)
                else {
                    self.handoff.missing(key);
                    return true;
                };
                if !channel.request_native() {
                    return channel.closed();
                }
                self.direct.stream = Some((key, Arc::new(channel)));
            }
            Binding::Use => {}
        }
        self.handoff.ready();
        if !self
            .direct
            .stream
            .as_ref()
            .is_some_and(|(_, c)| c.preview_requested())
        {
            self.direct.stop_capture();
        }
        let Some(view) = surface::viewport(self.surface, plan, size) else {
            return self.suspend(instance);
        };
        let Some(source) = Source::current(root as usize) else {
            return false;
        };

        // A quantized origin must remain exactly where the verified clip was
        // applied. Repeating the original move every pump would cancel drags.
        let cached = self.direct.region.filter(|r| {
            r.surface == self.surface
                && r.requested == view
                && client_origin(root, size) == Some(r.origin)
        });
        // Never reposition or cancel a real drag, vendor menu or IME session
        // during a stable placement. A revoked layout always takes precedence.
        if cached.is_some()
            && !self.cloaked
            && self
                .direct
                .stream
                .as_ref()
                .is_some_and(|(_, c)| c.native_permitted())
            && matches!(source.interaction(), Some(Interaction::Popup))
            && source.foreground()
            && unsafe { IsWindowVisible(root) != 0 }
        {
            self.direct.stop_capture();
            return true;
        }
        if !self.permitted(plan) {
            return self.preview(instance, source.interaction());
        }
        if self.cloaked && !self.suspend(instance) {
            return false;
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
            let Some(origin) = self.direct.clip(instance, root, self.surface, view, size) else {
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
        if above {
            self.direct.behind_since = None;
            if !self.permitted(plan)
                || client_origin(root, size) != Some(origin)
                || !self
                    .direct
                    .stream
                    .as_ref()
                    .is_some_and(|(_, c)| c.presented_native(true))
            {
                return self.suspend(instance);
            }
            if matches!(source.interaction(), Some(Interaction::Idle)) {
                self.direct.update_capture(root);
            } else {
                self.direct.stop_capture();
            }
            return true;
        }
        // A transient stack change can race activation. Bound retries so a
        // permanently covered editor cannot report success indefinitely.
        if let Some((_, channel)) = &self.direct.stream {
            channel.presented_native(false);
        }
        let since = self.direct.behind_since.get_or_insert_with(Instant::now);
        since.elapsed() < std::time::Duration::from_secs(1)
            && relay::cancel(instance, root)
            && visibility(root, false)
            && frame(instance) == Some(root)
    }

    fn preview(&mut self, instance: &Instance, interaction: Option<Interaction>) -> bool {
        let root = self.frame;
        let Some((_, channel)) = &self.direct.stream else {
            return false;
        };
        // Never expose an unclipped frame, even for a single repaint.
        // A demand may precede the first usable image on this stream. The
        // desktop must still be foreground and the owned source must be idle.
        if !channel.preview_requested()
            || !matches!(interaction, Some(Interaction::Idle))
            || unsafe { GetForegroundWindow() } != self.studio.hwnd
        {
            self.direct.stop_capture();
            return self.suspend(instance);
        }
        channel.presented_native(false);
        if !self.cloaked {
            if !capture::cloak(root, true) {
                return self.suspend(instance);
            }
            self.cloaked = true;
        }
        if !show_cloaked(
            self.cloaked,
            || visibility(root, true),
            || capture::cloaked(root),
        ) || frame(instance) != Some(root)
            || !self.direct.clear_region(root)
            || frame(instance) != Some(root)
            || capture::cloaked(root) != Some(true)
        {
            return self.suspend(instance);
        }
        self.direct.update_capture(root);
        true
    }
}
