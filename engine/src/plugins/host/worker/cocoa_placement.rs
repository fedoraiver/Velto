//! A hidden Cocoa window remains entirely local. Only its own view can
//! supply an image. A failed capture restores the same separate window.
use super::{
    super::super::cocoa::{Binding, FrameWatch, Handoff, Route, Window},
    Instance,
};
use std::time::{Duration, Instant};
use velto_local::editor::Mailbox;
use velto_protocol::editor_surface::{EditorMetrics, EditorStream, EditorSurface};

pub(super) type Placement = super::super::Frame<Embedded>;

pub(super) fn frame(instance: &Instance) -> Option<&Window> {
    match instance {
        Instance::Clap(i) => i.window(),
        Instance::Vst2(i) => i.window(),
        Instance::Vst3(_) | Instance::AudioUnit(_) => None,
    }
}

pub(super) struct Embedded {
    pid: u32,
    surface: EditorSurface,
    stream: Option<Stream>,
    handoff: Handoff,
}

struct Stream {
    key: EditorStream,
    zoom: f32,
    mailbox: Mailbox,
    route: Route,
    watch: FrameWatch,
    pixels: Vec<u8>,
    next: Instant,
}

const LOST: &str = "The native editor window is no longer available.";
const UNAVAILABLE: &str = "Editor capture unavailable. Use the separate editor window.";

impl Placement {
    pub(super) fn present(&self, instance: &Instance) -> bool {
        frame(instance).is_some_and(|w| w.live() && w.show(matches!(self, Self::Standalone)))
    }

    // A Cocoa approval ends on close. Never park the view for a later open.
    pub(super) fn close(&mut self, instance: &mut Instance) -> Result<(), String> {
        self.before_close(instance);
        instance.editor("close")
    }

    pub(super) fn before_close(&mut self, instance: &Instance) {
        if let Some(window) = frame(instance) {
            window.cancel();
        }
        *self = Self::Standalone;
    }

    pub(super) fn metrics(&self, instance: &Instance) -> Option<EditorMetrics> {
        let zoom = self
            .attached()
            .filter(|p| p.surface.visible)
            .map(|p| p.surface.scale);
        frame(instance)?.metrics(zoom)
    }

    pub(super) fn hidden(&self) -> bool {
        self.hidden_if(|p| {
            !p.surface.visible
                || p.stream
                    .as_ref()
                    .is_none_or(|s| s.mailbox.closed() || s.mailbox.sequence() == 0)
        })
    }

    pub(super) fn place(
        &mut self,
        instance: &mut Instance,
        pid: u32,
        surface: Option<EditorSurface>,
    ) -> Result<(), &'static str> {
        if pid == 0 || pid == std::process::id() || self.attached().is_some_and(|p| p.pid != pid) {
            return Err("Invalid editor desktop process.");
        }
        let window = frame(instance).ok_or(LOST)?;
        let Some(surface) = surface else {
            return self.restore(instance);
        };
        if !surface.ready_for_worker() {
            return Err("Invalid editor surface.");
        }
        if self.wait_for_visible(surface.visible) {
            return Ok(());
        }
        if let Self::Attached(p) = self {
            if p.surface.stream != surface.stream
                || p.surface.scale != surface.scale
                || !surface.visible
            {
                window.cancel();
                p.stream = None;
            }
            p.surface = surface;
        } else {
            if !window.show(false) {
                self.restore(instance)?;
                return Err(UNAVAILABLE);
            }
            *self = Self::Attached(Embedded {
                pid,
                surface,
                stream: None,
                handoff: Handoff::default(),
            });
        }
        self.refresh(instance)
    }

    fn restore(&mut self, instance: &mut Instance) -> Result<(), &'static str> {
        self.before_close(instance);
        if frame(instance).is_some_and(|w| w.show(true)) {
            return Ok(());
        }
        // Losing the window must never strand an approved invisible editor.
        let _ = instance.editor("close");
        Err(LOST)
    }

    pub(super) fn refresh(&mut self, instance: &mut Instance) -> Result<(), &'static str> {
        let Self::Attached(p) = self else {
            return Ok(());
        };
        let Some(window) = frame(instance) else {
            *self = Self::Standalone;
            return Ok(());
        };
        if !p.surface.visible {
            p.handoff.hide();
            return Ok(());
        }
        if p.update(window, Instant::now()).is_some() {
            return Ok(());
        }
        self.restore(instance)?;
        Err(UNAVAILABLE)
    }
}

impl Embedded {
    fn update(&mut self, window: &Window, now: Instant) -> Option<()> {
        let key = self.surface.stream?;
        let zoom = self.surface.scale;
        let metrics = window.metrics(Some(zoom))?;
        let current = self.stream.as_ref().map(|s| (s.key, s.mailbox.closed()));
        match self.handoff.select(
            now,
            key,
            (metrics.width, metrics.height) == (key.width, key.height),
            current,
        ) {
            Binding::Restore => return None,
            Binding::Wait => {
                if self.stream.take().is_some() {
                    window.cancel();
                }
                return Some(());
            }
            Binding::Use => {}
            Binding::Start => {
                window.cancel();
                let Some(mailbox) = Mailbox::connect(key.nonce, [key.width, key.height], self.pid)
                else {
                    // A fast resize can retire a section before its placement arrives.
                    self.handoff.missing(key);
                    return Some(());
                };
                self.stream = Some(Stream {
                    key,
                    zoom,
                    mailbox,
                    route: Route::default(),
                    watch: FrameWatch::default(),
                    pixels: Vec::new(),
                    next: now,
                });
            }
        }
        let stream = self.stream.as_mut()?;
        if stream.zoom != zoom {
            return None;
        }
        stream.update(window, self.pid, self.surface, now)?;
        if stream.mailbox.sequence() != 0 {
            self.handoff.ready();
        }
        Some(())
    }
}

impl Stream {
    fn update(
        &mut self,
        window: &Window,
        pid: u32,
        surface: EditorSurface,
        now: Instant,
    ) -> Option<()> {
        let size = self.mailbox.size();
        let mut sent = false;
        let mut cancelled = false;
        let mut failed = false;
        let front = window.front(pid);
        if !front && self.route.focused {
            self.mailbox.cancel();
        }
        self.mailbox.drain(|event| {
            if cancelled || failed {
                return;
            }
            if let Some(event) = event
                && front
                && !self.mailbox.closed()
                && self.mailbox.sequence() != 0
                && self.route.accepts(surface, event)
            {
                if !window.front(pid) {
                    cancelled = true;
                    self.route = Route::default();
                    window.cancel();
                    return;
                }
                failed = !window.input(event, size);
                sent |= !failed
                    && !matches!(
                        event.kind,
                        velto_local::editor::Input::MOVE | velto_local::editor::Input::LEAVE
                    );
            } else {
                cancelled = true;
                self.route = Route::default();
                window.cancel();
            }
        });
        if failed {
            return None;
        }
        if self.mailbox.closed() {
            window.cancel();
            return Some(());
        }
        if now >= self.next {
            self.next = now + Duration::from_millis(16);
            if !window.copy(size, &mut self.pixels) {
                return None;
            }
            let measured = window.metrics(Some(surface.scale))?;
            if [measured.width, measured.height] == size {
                // Missing a busy frame is fine. The watch bounds first-frame
                // and interaction stalls without timing out static controls.
                self.mailbox.publish(&self.pixels, size[0] as usize * 4);
            } else {
                window.cancel();
                self.route = Route::default();
            }
        }
        self.watch
            .responsive(now, self.mailbox.sequence(), sent)
            .then_some(())
    }
}
