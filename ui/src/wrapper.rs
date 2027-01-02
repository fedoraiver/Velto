//! Window state belongs to this desktop. A saved layout cannot start a host,
//! open an editor or restore permission to a previous worker generation.
mod ara;
pub(crate) mod controls;
pub(crate) mod frame;
pub(crate) mod geometry;
pub(crate) mod loading;
mod native;
#[cfg(test)]
mod tests;
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(crate) mod texture;

use crate::{Action, Document, Remote, Studio, plugins, tr};
use egui::{Context, Id, Rect, Ui, UiBuilder};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use velto_protocol::{editor_surface::EditorSurface, plugins::PluginDevice};

// The frame gives each instance its own child Ui. Size its controls in points
// without changing the viewport zoom, sibling panels or native client pixels.
fn parameter_zoom(ui: &mut Ui, scale: f32) {
    if scale == 1.0 {
        return;
    }
    let style = ui.style_mut();
    for font in style.text_styles.values_mut() {
        font.size *= scale;
    }
    if let Some(font) = &mut style.override_font_id {
        font.size *= scale;
    }
    let spacing = &mut style.spacing;
    spacing.interact_size *= scale;
    spacing.button_padding *= scale;
    spacing.item_spacing *= scale;
    spacing.slider_width *= scale;
    spacing.icon_width *= scale;
    spacing.icon_width_inner *= scale;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    Native,
    External,
    #[default]
    Parameters,
}
pub(crate) enum Intent {
    Command(Value),
    Mode(Mode),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    revision: u64,
    surface: Option<EditorSurface>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Close,
    Detach,
    Focus,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ready,
    Sent(u64),
    Confirming,
}

#[derive(Clone, Copy)]
struct Request {
    operation: Operation,
    revision: u64,
    phase: Phase,
    deadline: Instant,
}

#[derive(Default)]
struct View {
    #[cfg(all(windows, target_arch = "x86_64"))]
    preview_pressed: bool,
    ara: Option<Box<ara::Panel>>,
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    texture: texture::Client,
    generation: u64,
    title: String,
    device: Option<PluginDevice>,
    controls: controls::Controls,
    mode: Mode,
    open: bool,
    failure: Option<String>,
    // Only the newest ticket may establish a queued target. A later worker
    // observation confirms that target before it can authorize focus.
    pending: Option<(u64, Placement)>,
    last_placement: u64,
    queued: Option<Placement>,
    applied: Option<Placement>,
    confirmed: bool,
    request: Option<Request>,
    request_error: Option<String>,
    retry: Option<Instant>,
}

impl View {
    fn native_body(
        &mut self,
        ui: &mut Ui,
        geometry: &mut geometry::Geometry,
        id: &str,
        scale: f32,
        row: &Value,
        zh: bool,
    ) -> Option<frame::NativeFit> {
        if self.mode != Mode::Native || !self.open {
            return None;
        }
        let Some(metrics) = native::metrics(row) else {
            ui.spinner();
            return None;
        };
        if let Some(hint) = native::hint(Some(metrics), scale) {
            ui.weak(tr(zh, hint));
        }
        let fit = frame::NativeFit::measure(ui, metrics, scale);
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        let fit = fit.with_texture(
            self.texture
                .presented([metrics.width, metrics.height], scale),
            self.texture.image_size(),
        );
        if ui.is_enabled() && ui.is_visible() {
            native::show(ui, geometry, id, scale, fit, |_ui, _rect, _response| {
                #[cfg(any(
                    all(windows, target_arch = "x86_64"),
                    all(target_os = "macos", target_arch = "aarch64")
                ))]
                let preview = fit.previewing();
                #[cfg(all(windows, target_arch = "x86_64"))]
                let preview = preview || !self.texture.direct();
                #[cfg(any(
                    all(windows, target_arch = "x86_64"),
                    all(target_os = "macos", target_arch = "aarch64")
                ))]
                if preview {
                    self.texture
                        .preview(_ui, _rect, [metrics.width, metrics.height]);
                } else {
                    self.texture
                        .paint(_ui, _rect, _response, [metrics.width, metrics.height]);
                }
            });
        }
        Some(fit)
    }

    fn native_active(&self) -> bool {
        self.open && self.mode == Mode::Native && !self.dismissing()
    }

    fn visible_target(&self) -> Option<&EditorSurface> {
        self.pending
            .as_ref()
            .map(|(_, p)| p)
            .or(self.queued.as_ref())
            .or(self.applied.as_ref())
            .and_then(|p| p.surface.as_ref())
            .filter(|s| s.visible)
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn zoom_enabled(&self, row: Option<&Value>, scale: f32, dpi: u32) -> bool {
        if !self.native_active() {
            return self.mode == Mode::Parameters && !self.dismissing();
        }
        // Moving the viewport can leave a placement in flight. The last
        // accepted stream still identifies the client throughout that drag.
        let accepted = self
            .applied
            .as_ref()
            .and_then(|p| p.surface.as_ref())
            .filter(|s| s.visible && s.scale == scale)
            .and_then(|s| s.stream);
        let presented = self
            .visible_target()
            .filter(|s| s.scale == scale)
            .and_then(|s| s.stream)
            .filter(|&stream| accepted == Some(stream))
            .map(|s| [s.width, s.height])
            .filter(|&size| self.texture.presented(size, scale));
        native::can_zoom(row.and_then(native::metrics), scale, dpi, presented)
    }

    fn waiting_for_stream(&self) -> bool {
        if !self.native_active() {
            return false;
        }
        let Some(surface) = self.visible_target() else {
            return false;
        };
        let Some(stream) = surface.stream else {
            return false;
        };
        let applied = self.applied.as_ref().and_then(|p| p.surface.as_ref());
        if applied.and_then(|s| s.stream) != Some(stream) {
            return true;
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        if self.texture.direct()
            && (self.pending.is_some() || self.queued.is_some() || applied != Some(surface))
        {
            return true;
        }
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        if !self
            .texture
            .presented([stream.width, stream.height], surface.scale)
        {
            return true;
        }
        false
    }

    fn set_open(&mut self, open: bool) {
        self.open = open;
        // The next open can reuse the worker generation before the next frame.
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        if !open {
            self.texture.reset_input();
        }
    }

    fn forget_placement(&mut self) {
        self.pending = None;
        self.queued = None;
        self.applied = None;
        self.confirmed = false;
        self.retry = None;
    }

    fn set_mode(&mut self, mode: Mode) {
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        if mode != Mode::Native {
            self.texture.reset_input();
        }
        if !self.dismissing() {
            self.request = None;
            self.mode = mode;
        }
    }

    fn dismissing(&self) -> bool {
        self.request
            .is_some_and(|r| r.operation != Operation::Focus)
    }

    fn begin(&mut self, operation: Operation, revision: u64) {
        if self.dismissing() || (operation == Operation::Focus && self.request.is_some()) {
            return;
        }
        self.request_error = None;
        self.request = Some(Request {
            operation,
            revision,
            phase: Phase::Ready,
            deadline: Instant::now() + velto_protocol::plugins::PLUGIN_LOAD_TIMEOUT,
        });
    }

    fn reject(&mut self, error: Option<&str>) {
        if self
            .request
            .take()
            .is_some_and(|r| r.operation == Operation::Detach)
        {
            // The worker may already have restored the independent window.
            self.forget_placement();
        }
        self.request_error = Some(error.unwrap_or_default().to_owned());
    }

    fn can_focus(&self, revision: u64, surface: Option<EditorSurface>) -> bool {
        let target = self.target(revision, surface);
        self.open
            && self.mode != Mode::Parameters
            && target.surface.is_none_or(|s| s.visible)
            && self.pending.is_none()
            && self.queued.is_none()
            && self.confirmed
            && self.applied == Some(target)
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn permit_native(
        &mut self,
        ctx: &Context,
        revision: u64,
        area: Option<EditorSurface>,
        gesture: bool,
    ) {
        // Compare with the most recent target, including in-flight moves.
        // Opening, waiting for confirmation and revision changes alone never
        // need a capture. Changes to clipping include intersecting overlays.
        let changed = self
            .visible_target()
            .zip(area.as_ref().filter(|s| s.visible))
            .is_some_and(|(old, new)| old != new);
        // A payload and the pointer-down bit can both survive PointerGone.
        // Do not resume that gesture on re-entry without a fresh press.
        let cancelled = ctx.input(|i| {
            let cancelled = crate::widgets::pointer_cancelled(i);
            self.preview_pressed = !cancelled
                && i.pointer.primary_down()
                && (self.preview_pressed || i.pointer.primary_pressed());
            cancelled
        });
        let drag_over = self.preview_pressed
            && egui::DragAndDrop::has_any_payload(ctx)
            && ctx
                .pointer_interact_pos()
                .zip(area.as_ref())
                .is_some_and(|(pos, s)| {
                    geometry::contains_pixel(
                        s,
                        geometry::pixel_position(pos, ctx.pixels_per_point()),
                    )
                });
        let preview = self.native_active()
            && !cancelled
            && (changed || (self.preview_pressed && gesture) || drag_over);
        if preview {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        // Revoke stale native pixels before queuing a move or an occlusion
        // change. The real child can own keyboard focus instead of egui.
        self.texture.permit_native(
            self.native_active() && self.can_focus(revision, area),
            preview,
        );
    }

    fn dispatch(
        &mut self,
        id: &str,
        revision: u64,
        surface: Option<EditorSurface>,
        send: impl FnOnce(Value) -> Result<u64, String>,
    ) {
        if let Some(r) = self.request {
            if r.revision != revision || Instant::now() >= r.deadline {
                self.reject(None);
            } else if r.phase == Phase::Ready
                && (r.operation != Operation::Focus || self.can_focus(revision, surface))
            {
                let cmd = match r.operation {
                    Operation::Detach => json!({"op":"place_plugin_editor","revision":revision,
                            "instance":id,"generation":self.generation,"surface":null}),
                    Operation::Close | Operation::Focus if self.ara.is_some() => {
                        let action = if r.operation == Operation::Close {
                            "close"
                        } else {
                            "focus"
                        };
                        crate::ara::command(revision, id, action, None)
                    }
                    Operation::Close | Operation::Focus => json!({"op":"control_plugin_editor",
                            "action":if r.operation == Operation::Close {"close"} else {"focus"},
                            "revision":revision,"instance":id,"generation":self.generation}),
                };
                match send(cmd) {
                    Ok(ticket) => {
                        if self.ara.is_some() {
                            self.last_placement = ticket;
                        }
                        if r.operation != Operation::Focus {
                            self.forget_placement();
                        }
                        self.request = Some(Request {
                            phase: Phase::Sent(ticket),
                            ..r
                        })
                    }
                    Err(e) => self.reject(Some(&e)),
                }
                return;
            }
        }
        // Never overwrite an outstanding detach with the still visible frame.
        if self.dismissing() || !self.open {
            return;
        }
        let next = if let Some((_, pending)) = self.pending {
            // Returning to the applied rectangle must also supersede a move
            // or hide that may already be on the wire.
            let target = self.target(revision, surface);
            (pending != target).then_some(target)
        } else {
            self.desired(revision, surface)
        };
        let Some(p) = next else { return };
        self.confirmed = false;
        self.queued = None;
        self.retry = None;
        match send(json!({"op":"place_plugin_editor","revision":revision,
            "instance":id,"generation":self.generation,"surface":p.surface}))
        {
            Ok(ticket) => {
                self.last_placement = ticket;
                self.pending = Some((ticket, p));
            }
            Err(_) => {
                // Even if the pointer was released, retry the current geometry
                // next frame. A reply to the displaced ticket is now obsolete.
                self.forget_placement();
                self.retry = Some(Instant::now());
            }
        }
    }

    // Return true only when this exact view can be forgotten.
    fn complete(&mut self, id: &str, ticket: u64, reply: &Value) -> bool {
        let Some(r) = self.request.filter(|r| r.phase == Phase::Sent(ticket)) else {
            return false;
        };
        let result = &reply["result"];
        // Closing with auto-save can commit one new revision.
        let revision = result["revision"].as_u64();
        if reply["ok"] != true
            || result["instance"] != id
            || result["generation"] != self.generation
            || !result["pending"].is_boolean()
            || !(revision == Some(r.revision)
                || (r.operation == Operation::Close
                    && revision.is_some()
                    && revision == r.revision.checked_add(1)))
        {
            self.reject(reply["error"].as_str());
            return false;
        }
        if r.operation != Operation::Focus && result["pending"] == true {
            self.request = Some(Request {
                phase: Phase::Confirming,
                ..r
            });
            return false;
        }
        self.request = None;
        r.operation != Operation::Focus
    }

    fn observe(&mut self, status: &Value) -> bool {
        if status["generation"] != self.generation {
            return false;
        }
        let closed = status["editor_open"] == false && status["pending"] == false;
        if let Some(r) = self.request.filter(|r| r.phase == Phase::Confirming) {
            if closed {
                return true;
            }
            match r.operation {
                Operation::Detach if status["placement_pending"] == false => {
                    if status["editor_open"] == true && status["placement_error"].is_null() {
                        return true;
                    }
                    self.reject(status["placement_error"].as_str());
                }
                Operation::Close if status["pending"] == false => {
                    self.reject(status["error"].as_str());
                }
                _ => {}
            }
            return false;
        }
        if self.pending.is_some() || self.retry.is_some() {
            return false;
        }
        if closed {
            self.set_open(false);
            self.forget_placement();
            self.mode = Mode::Parameters;
            if !self.dismissing() {
                self.request = None;
            }
        } else if status["placement_pending"] == false {
            if let Some(error) = status["placement_error"].as_str() {
                let restore_failed = self.queued.take().is_some_and(|p| p.surface.is_none());
                if restore_failed {
                    // A failed restore invalidates the last embedded position.
                    // Do not retry the same restore on every status poll.
                    self.forget_placement();
                    if self
                        .request
                        .is_some_and(|r| r.operation == Operation::Focus)
                    {
                        self.reject(Some(error));
                    }
                }
                self.fallback(error);
                self.confirmed = false;
            } else if status["editor_open"] == true
                && status.get("placement_error") == Some(&Value::Null)
            {
                if let Some(placed) = self.queued.take() {
                    self.applied = Some(placed);
                }
                self.confirmed = self.applied.is_some();
            } else {
                self.confirmed = false;
            }
        } else {
            self.confirmed = false;
        }
        false
    }

    fn target(&self, revision: u64, surface: Option<EditorSurface>) -> Placement {
        let hidden = EditorSurface {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            visible: false,
            scroll_x: 0,
            scroll_y: 0,
            occlusions: Default::default(),
            stream: None,
            scale: 1.,
        };
        let surface = match self.mode {
            Mode::External => None,
            Mode::Parameters if self.failure.is_some() => None,
            Mode::Parameters => Some(hidden),
            Mode::Native => Some(surface.unwrap_or(hidden)),
        };
        Placement { revision, surface }
    }

    fn desired(&self, revision: u64, surface: Option<EditorSurface>) -> Option<Placement> {
        if !self.open || self.pending.is_some() || self.retry.is_some_and(|t| t > Instant::now()) {
            return None;
        }
        let placement = self.target(revision, surface);
        let latest = self.queued.or(self.applied);
        // A rejected request is not evidence of a restored separate window.
        // Only an explicit retry should send that same request again.
        if placement.surface.is_none()
            && self.failure.is_some()
            && self.request.is_none()
            && self.retry.is_none()
            && latest.is_none()
        {
            return None;
        }
        (latest != Some(placement)).then_some(placement)
    }

    fn fallback(&mut self, error: &str) {
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        {
            self.texture = Default::default();
        }
        if self.mode == Mode::Native {
            self.mode = Mode::External;
        }
        self.failure = Some(error.to_owned());
    }

    fn acknowledge(&mut self, id: &str, ticket: u64, reply: &Value) {
        let Some((sent, placement)) = self.pending else {
            return;
        };
        if ticket != sent {
            return;
        }
        self.pending = None;
        self.confirmed = false;
        let result = &reply["result"];
        if reply["ok"] == true {
            if result["instance"] == id
                && result["generation"] == self.generation
                && result["revision"] == placement.revision
                && result["pending"].is_boolean()
            {
                self.queued = Some(placement);
                self.retry = None;
            } else {
                // An unrelated acknowledgement cannot establish a placement
                // or prove that this editor refused embedding.
                self.forget_placement();
            }
        } else if matches!(reply["code"].as_str(), Some("busy" | "conflict")) {
            // A superseded move could have reached the worker first. Neither
            // the old queued target nor the last applied one is evidence now.
            self.forget_placement();
            self.retry = Some(Instant::now() + Duration::from_millis(16));
        } else {
            // Do not repeatedly send a placement the worker cannot support.
            self.forget_placement();
            self.fallback(reply["error"].as_str().unwrap_or("Editor placement failed"));
            if !self.dismissing() {
                self.request = None;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Poll {
    Hosts,
    Devices,
    Editors,
}

const HANDOFF_PRIORITY: Duration = Duration::from_millis(160);

impl Poll {
    fn op(self) -> &'static str {
        match self {
            Self::Hosts => "list_plugin_hosts",
            Self::Devices => "list_plugin_devices",
            Self::Editors => "list_plugin_editors",
        }
    }
}

#[derive(Default)]
pub(crate) struct Wrapper {
    frames: frame::Frames,
    geometry: geometry::Geometry,
    views: BTreeMap<String, View>,
    serial: u64,
    poll: Option<(u64, u64, Poll)>,
    next: Option<Instant>,
    hosts: bool,
    handoff: Option<(Instant, Instant)>,
}

impl Wrapper {
    pub(crate) fn clear(&mut self) {
        *self = Self {
            serial: self.serial,
            ..Default::default()
        };
    }
    pub(crate) fn open(&mut self, instance: &str, generation: u64, native: bool) {
        if instance.is_empty()
            || instance.len() > 512
            || (self.views.len() >= 128 && !self.views.contains_key(instance))
        {
            return;
        }
        let v = self.views.entry(instance.into()).or_default();
        if v.generation != generation || v.title.is_empty() {
            self.frames.reset_native(instance);
            *v = View {
                generation,
                title: instance.to_owned(),
                mode: if native {
                    Mode::Native
                } else {
                    Mode::Parameters
                },
                ..Default::default()
            };
        } else if v.dismissing() {
            return;
        } else if native && !v.open {
            if v.mode != Mode::External {
                v.mode = Mode::Native;
            }
            self.frames.reset_native(instance);
            v.forget_placement();
            v.failure = None;
        }
        v.set_open(native);
        self.frames.open(instance, &v.title);
        self.next = None;
    }

    pub(super) fn focus(&mut self, instance: &str, generation: u64, revision: u64) {
        self.open(instance, generation, true);
        self.frames.reveal(instance);
        for (id, v) in &mut self.views {
            if v.dismissing() {
                continue;
            }
            if id == instance {
                if v.mode == Mode::Parameters {
                    v.mode = if v.failure.is_some() {
                        Mode::External
                    } else {
                        Mode::Native
                    };
                }
                if v.failure.is_some() {
                    // A refused move does not prove that a hidden window was restored.
                    v.forget_placement();
                }
                v.begin(Operation::Focus, revision);
            } else {
                // A later gesture supersedes any focus waiting on an obscured tab.
                v.request = None;
            }
        }
    }

    fn dismiss(&mut self, instance: &str, revision: u64, operation: Operation) {
        let Some(v) = self.views.get_mut(instance) else {
            return;
        };
        if !v.open && !v.dismissing() {
            self.frames.close(instance);
            self.views.remove(instance);
            return;
        }
        // Frames::show removes a clicked tab. Keep it reachable until success.
        self.frames.open(instance, &v.title);
        v.begin(operation, revision);
    }

    fn reconcile(&mut self, ctx: &Context, doc: &Document, manager: &plugins::Manager) {
        let Some(project) = doc.project.as_ref() else {
            return;
        };
        let mut removed = Vec::new();
        for (id, v) in &mut self.views {
            if let Some(panel) = &mut v.ara {
                if !panel.reconcile(doc, id) {
                    removed.push(id.clone());
                }
                if !v.open || v.mode != Mode::Native || v.dismissing() {
                    self.frames.reset_native(id);
                }
                continue;
            }
            let Some((track, _, _, device)) = project
                .plugin_devices()
                .find(|(_, _, _, d)| d.instance_id == *id)
            else {
                removed.push(id.clone());
                continue;
            };
            let actual = manager
                .wrapper_host(doc.revision, id)
                .and_then(|(h, _)| h["generation"].as_u64())
                .or_else(|| manager.wrapper_failed_generation(doc.revision, id));
            if device.bypassed
                || v.device.as_ref().is_some_and(|old| old != device)
                || (manager.wrapper_hosts_known(doc.revision) && actual != Some(v.generation))
            {
                removed.push(id.clone());
                continue;
            }
            if v.device.is_none() {
                let catalog = plugins::placement::catalog(ctx);
                let name = catalog
                    .modules
                    .iter()
                    .filter(|m| {
                        m.format == device.format
                            && m.fingerprint == device.fingerprint
                            && m.error.is_none()
                    })
                    .flat_map(|m| &m.classes)
                    .find(|c| c.cid == device.class_id && !c.name.is_empty())
                    .map(|c| c.name.as_str())
                    .unwrap_or(id);
                v.title = format!("{} · {}", name, track.name);
                self.frames.rename(id, &v.title);
                v.device = Some(device.clone());
            }
            if manager
                .wrapper_failed_generation(doc.revision, id)
                .is_some()
            {
                v.mode = Mode::Parameters;
                v.set_open(false);
                v.forget_placement();
                v.request = None;
            }
            if !v.open || v.mode != Mode::Native || v.dismissing() {
                self.frames.reset_native(id);
            }
        }
        for id in removed {
            self.frames.close(&id);
            self.views.remove(&id);
        }
    }

    fn receive(
        &mut self,
        ticket: u64,
        reply: &Value,
        doc: Option<&Document>,
        manager: &mut plugins::Manager,
    ) {
        if let Some((expected, revision, kind)) = self.poll
            && expected == ticket
        {
            self.poll = None;
            let result = &reply["result"];
            if reply["ok"] != true
                || result["revision"] != revision
                || !doc.is_some_and(|d| d.revision == revision)
            {
                if kind == Poll::Devices {
                    for view in self.views.values_mut() {
                        if view.ara.is_none()
                            && view.request.is_some_and(|r| r.phase == Phase::Confirming)
                        {
                            view.reject(reply["error"].as_str());
                        }
                    }
                }
                return;
            }
            if kind == Poll::Hosts {
                manager.observe_wrapper_hosts(reply);
            } else if doc
                .and_then(|d| d.project.as_ref())
                .is_some_and(|p| result["project_id"] == p.id)
            {
                // A poll can arrive before the acknowledgement that would
                // otherwise invalidate it. Keep stale rows out of the host
                // cache while still allowing other views to settle.
                let superseded = |v: &View| {
                    v.last_placement > ticket
                        || v.pending.is_some()
                        || v.retry.is_some()
                        || v.request
                            .is_some_and(|r| matches!(r.phase, Phase::Sent(sent) if sent > ticket))
                };
                if self.views.values().any(superseded) {
                    // Keep valid metrics for other instances, including a
                    // second editor waiting to become visible during a drag.
                    let mut filtered = json!({"ok":true,"result":{"revision":revision}});
                    filtered["result"]["editors"] = result["editors"].clone();
                    if let Some(rows) = filtered["result"]["editors"].as_object_mut() {
                        rows.retain(|id, _| !self.views.get(id).is_some_and(superseded));
                        manager.observe_wrapper_editors(&filtered);
                    }
                } else {
                    manager.observe_wrapper_editors(reply);
                }
                self.views.retain(|id, v| {
                    if v.ara.is_some() {
                        return true;
                    }
                    if kind == Poll::Devices {
                        v.controls.devices(result);
                    }
                    if superseded(v) {
                        return true;
                    }
                    if v.request.is_some_and(|r| r.revision != revision) {
                        v.reject(None);
                    }
                    let remove = v.observe(&result["editors"][id]);
                    if remove {
                        self.frames.close(id);
                    }
                    !remove
                });
            }
            return;
        }
        for (id, view) in &mut self.views {
            if let Some(r) = view.request.filter(|r| r.phase == Phase::Sent(ticket)) {
                if view.ara.is_some() && r.operation != Operation::Detach {
                    if view.complete_ara(id, r, ticket, reply, doc) {
                        self.frames.close(id);
                        let id = id.clone();
                        self.views.remove(&id);
                    }
                    return;
                }
                if r.operation != Operation::Detach {
                    manager.receive("control_plugin_editor", reply);
                }
                if view.complete(id, ticket, reply) {
                    self.frames.close(id);
                    let id = id.clone();
                    self.views.remove(&id);
                    return;
                }
                if self
                    .poll
                    .is_some_and(|(sent, _, kind)| kind != Poll::Hosts && sent < ticket)
                {
                    self.poll = None;
                }
            } else if let Some((_, placement)) = view.pending.filter(|(t, _)| *t == ticket) {
                if !doc.is_some_and(|d| d.revision == placement.revision) {
                    view.forget_placement();
                } else {
                    view.acknowledge(id, ticket, reply);
                }
            } else {
                continue;
            }
            if view.request.is_some() {
                self.hosts = false;
                self.next = None;
            }
            return;
        }
    }

    fn poll_due(&mut self, now: Instant) -> Option<Poll> {
        // The worker negotiates DPI and zoom only on the first visible
        // placement. A changed client cannot publish into the old-size stream.
        // Fetch its metrics promptly without rebuilding the preset catalog.
        let regular = self.next.is_none_or(|t| now >= t);
        if self
            .views
            .values()
            .any(|v| v.ara.is_none() && v.waiting_for_stream())
        {
            let (since, due) = *self.handoff.get_or_insert((now, now));
            let elapsed = now.saturating_duration_since(since);
            if elapsed < HANDOFF_PRIORITY || (!regular && elapsed < Duration::from_secs(3)) {
                return (self.poll.is_none() && now >= due).then_some(Poll::Editors);
            }
        } else {
            self.handoff = None;
        }
        (regular && self.poll.is_none()).then_some(if self.hosts {
            Poll::Hosts
        } else {
            Poll::Devices
        })
    }

    fn sent_poll(&mut self, now: Instant, revision: u64, kind: Poll) {
        self.poll = Some((self.serial, revision, kind));
        if kind == Poll::Editors {
            if let Some((since, due)) = &mut self.handoff {
                let elapsed = now.saturating_duration_since(*since);
                *due = now + elapsed.clamp(Duration::from_millis(16), Duration::from_millis(100));
            }
        } else {
            self.next = Some(now + Duration::from_millis(500));
            self.hosts = kind == Poll::Devices;
        }
    }

    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    fn finish_textures(
        &mut self,
        ctx: &Context,
        areas: &mut std::collections::HashMap<String, EditorSurface>,
    ) {
        // A newly visible tab can sort before the tab yielding its quota.
        // Retire all obsolete streams before reserving any replacement.
        for (id, view) in &mut self.views {
            #[cfg(all(windows, target_arch = "x86_64"))]
            if view.native_active() && !areas.contains_key(id) && self.frames.folding(id) {
                view.texture.retire_for_fold();
                continue;
            }
            view.texture.prepare(areas.get(id), view.native_active());
        }
        for (id, view) in &mut self.views {
            if view.native_active() && !view.texture.finish_prepared(ctx, areas.get_mut(id)) {
                view.fallback("Editor capture unavailable. Use the separate editor window.");
                // Even the very first allocation can fail while the native
                // frame is still waiting for its first placement.
                view.retry = Some(Instant::now());
            }
        }
    }

    // A discard makes even a visible editor report an invisible rectangle.
    // Only a final layout may retire streams, send input or change placement.
    fn dispatch_placements(
        &mut self,
        ctx: &Context,
        revision: u64,
        mut send: impl FnMut(u64, Value) -> Result<(), String>,
    ) -> bool {
        if ctx.will_discard() {
            return false;
        }
        let mut areas = self.geometry.finish(ctx);
        if self.views.is_empty() {
            self.handoff = None;
            return false;
        }
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        self.finish_textures(ctx, &mut areas);
        for (id, view) in &mut self.views {
            let area = areas.remove(id);
            #[cfg(all(windows, target_arch = "x86_64"))]
            view.permit_native(ctx, revision, area, self.frames.preview_gesture(ctx, id));
            view.dispatch(id, revision, area, |cmd| {
                self.serial += 1;
                send(self.serial, cmd)?;
                Ok(self.serial)
            });
            if let Some(retry) = view.retry {
                ctx.request_repaint_after(
                    retry
                        .saturating_duration_since(Instant::now())
                        .max(Duration::from_millis(8)),
                );
            }
        }
        true
    }

    fn flush(&mut self, ctx: &Context, revision: u64, remote: &Remote) {
        if !self.dispatch_placements(ctx, revision, |ticket, cmd| remote.wrapper(ticket, cmd)) {
            return;
        }
        let now = Instant::now();
        if self.views.values().any(|v| v.ara.is_none())
            && let Some(kind) = self.poll_due(now)
        {
            self.serial += 1;
            if remote.wrapper(self.serial, json!({"op":kind.op()})).is_ok() {
                self.sent_poll(now, revision, kind);
            }
        }
    }
}

impl Studio {
    pub(crate) fn apply_wrapper_action(&mut self, action: Action, instance: &str, generation: u64) {
        if instance.contains(':') {
            return;
        }
        let Some(doc) = self.doc.as_deref().filter(|d| d.error.is_none()) else {
            return;
        };
        let wrapper = &mut self.wrapper;
        match action {
            Action::WrapperParameters => {
                if !wrapper.views.contains_key(instance) {
                    wrapper.open(instance, generation, false);
                }
                if let Some(v) = wrapper
                    .views
                    .get_mut(instance)
                    .filter(|v| v.generation == generation)
                {
                    v.set_mode(Mode::Parameters);
                }
            }
            Action::WrapperClose
                if wrapper
                    .views
                    .get(instance)
                    .is_some_and(|v| v.generation == generation) =>
            {
                self.plugin_launches.cancel_editor(instance);
                // Workspace dismissal must not trigger a project auto-save.
                wrapper.dismiss(instance, doc.revision, Operation::Detach);
            }
            Action::WrapperNative | Action::WrapperStandalone => {
                if let Some(v) = wrapper
                    .views
                    .get_mut(instance)
                    .filter(|v| v.generation == generation && v.open)
                    && self
                        .settings
                        .plugins
                        .wrapper_host(doc.revision, instance)
                        .is_some_and(|(g, r)| {
                            g["generation"] == generation && r["editor_open"] == true
                        })
                {
                    v.set_mode(if action == Action::WrapperNative {
                        Mode::Native
                    } else {
                        Mode::External
                    });
                }
            }
            _ => {}
        }
    }

    pub(crate) fn wrapper_reply(&mut self, ticket: u64, reply: &Value) {
        if self.ara.sent.as_ref().is_some_and(|(t, _)| *t == ticket) {
            self.grid_history.response(reply["ok"] == true);
        }
        if self
            .wrapper
            .receive_ara(&mut self.ara, ticket, reply, self.doc.as_deref())
        {
            return;
        }
        self.wrapper.receive(
            ticket,
            reply,
            self.doc.as_deref(),
            &mut self.settings.plugins,
        );
    }
    pub(crate) fn wrapper_poll(&mut self, ctx: &Context, remote: &Remote) {
        if let Some(doc) = self.doc.as_ref() {
            self.wrapper.flush(ctx, doc.revision, remote);
            if !ctx.will_discard() {
                let awaiting_reply = self.ara.sent.is_some();
                self.wrapper.flush_ara(&mut self.ara, doc, remote);
                if !awaiting_reply && self.ara.sent.is_some() {
                    self.grid_history.sent();
                }
            }
        }
    }

    pub(crate) fn close_floating_wrapper(
        &mut self,
        doc: &Document,
        id: &str,
        generation: u64,
        source: crate::floating::Source,
    ) -> bool {
        let Some(view) = self.wrapper.views.get(id) else {
            return false;
        };
        if view.generation != generation
            || view.dismissing()
            || !self
                .wrapper
                .frames
                .floating(&self.desktop.wrapper_layout)
                .any(|(instance, _)| instance == id)
        {
            return false;
        }
        // Closing an editor can commit state under the user's auto-save policy.
        // A workspace event has no authority to request that operation.
        // A mode change alone does not confirm that the separate editor has
        // been embedded again. Check every placement still in flight.
        let external = view.mode == Mode::External
            || view.failure.is_some()
            || [view.applied, view.queued, view.pending.map(|(_, p)| p)]
                .into_iter()
                .flatten()
                .any(|placement| placement.surface.is_none());
        if (view.open && (source == crate::floating::Source::Workspace || external))
            || (view.ara.is_some() && source == crate::floating::Source::Workspace)
        {
            self.fail(tr(
                self.settings.zh,
                "Use the plug-in window's own close button.",
            ));
            return false;
        }
        self.dismiss_wrapper(id, doc);
        true
    }

    fn dismiss_wrapper(&mut self, id: &str, doc: &Document) {
        if self.wrapper.views.get(id).is_some_and(|v| v.ara.is_some()) {
            if self.wrapper.cancel_opening(id) {
                return;
            }
            if self.ara.changing(id) {
                self.wrapper.frames.open(id, &self.wrapper.views[id].title);
                return;
            }
        } else {
            self.plugin_launches.cancel_editor(id);
        }
        let operation = if doc.error.is_none() {
            Operation::Close
        } else {
            Operation::Detach
        };
        self.wrapper.dismiss(id, doc.revision, operation);
    }

    pub(crate) fn wrappers(
        &mut self,
        ui: &mut Ui,
        work: &mut Rect,
        doc: &Document,
    ) -> Option<Value> {
        self.show_plugin_loading(ui, *work, doc);
        if let Some(uid) = crate::ara::take_target(ui.ctx(), doc)
            && self.offline.is_none()
        {
            self.wrapper.raise_ara(&mut self.ara, doc, &uid);
        }
        let wrapper = &mut self.wrapper;
        wrapper.geometry.begin();
        if wrapper.views.is_empty() {
            return None;
        }
        let zh = self.settings.zh;
        let manager = &mut self.settings.plugins;
        wrapper.reconcile(ui.ctx(), doc, manager);
        let mut parameters = std::mem::take(&mut manager.parameters);
        let mut request = None;
        let mut region = ui.new_child(
            UiBuilder::new()
                .id_salt("wrapper-workspace")
                .max_rect(*work),
        );
        let activation = wrapper.frames.activation().map(str::to_owned);
        #[cfg(all(windows, target_arch = "x86_64"))]
        {
            wrapper.frames.refresh_images(|id| {
                let view = wrapper.views.get(id)?;
                view.native_active()
                    .then(|| view.texture.snapshot())
                    .flatten()
            });
            let dpi = (native::display_scale(ui) * 96.).round() as u32;
            wrapper
                .frames
                .refresh_zoom(&self.desktop.wrapper_layout, |id, scale| {
                    let Some(view) = wrapper.views.get(id) else {
                        return false;
                    };
                    let row = if view.ara.is_some() {
                        self.ara
                            .current(doc)
                            .map(|s| s.row(id))
                            .filter(|r| r["generation"] == view.generation)
                    } else {
                        manager
                            .wrapper_host(doc.revision, id)
                            .filter(|(group, _)| group["generation"] == view.generation)
                            .map(|(_, row)| row)
                    };
                    view.zoom_enabled(row, scale, dpi)
                });
        }
        let closed = wrapper.frames.show(
            &mut region,
            &mut self.desktop.wrapper_layout,
            zh,
            |ui, id, scale| {
                let Some(view) = wrapper.views.get_mut(id) else {
                    return None;
                };
                if view.dismissing() {
                    ui.spinner();
                    return None;
                }
                if view.ara.is_none()
                    && let Some(error) = &view.request_error
                {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        tr(zh, crate::plugin_launch::EDITOR_FAILED),
                    )
                    .on_hover_text(error);
                }
                if self.offline.is_some() || doc.error.is_some() {
                    ui.disable()
                }
                if view.ara.is_some() {
                    #[cfg(all(windows, target_arch = "x86_64"))]
                    let previous = view.mode;
                    view.ara_controls(ui, &mut self.ara, doc, id, zh);
                    #[cfg(all(windows, target_arch = "x86_64"))]
                    if previous != view.mode {
                        ui.ctx().request_discard("Refresh wrapper zoom controls");
                    }
                    let row = self.ara.current(doc)?.row(id);
                    if row["generation"] != view.generation {
                        return None;
                    }
                    return view.native_body(ui, &mut wrapper.geometry, id, scale, row, zh);
                }
                let (group, row) = manager.wrapper_host(doc.revision, id).unwrap_or_else(|| {
                    (
                        manager
                            .wrapper_failed(doc.revision, id)
                            .unwrap_or(&Value::Null),
                        &Value::Null,
                    )
                });
                if group["generation"] != view.generation {
                    ui.spinner();
                    return None;
                }
                match view.controls.show(
                    ui,
                    &mut self.desktop.wrapper_controls,
                    doc,
                    id,
                    group,
                    row,
                    zh,
                    view.mode,
                    scale,
                    view.failure.as_deref(),
                    &mut parameters,
                ) {
                    Some(Intent::Command(cmd)) => request = Some(cmd),
                    Some(Intent::Mode(mode)) => {
                        if mode != Mode::Parameters && !view.open {
                            // This comes from an explicit button, never a restored layout.
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    Id::new(if mode == Mode::External {
                                        "velto-external-plugin"
                                    } else {
                                        "velto-open-plugin"
                                    }),
                                    (doc.revision, id.to_string()),
                                )
                            });
                        }
                        view.set_mode(mode);
                        #[cfg(all(windows, target_arch = "x86_64"))]
                        ui.ctx().request_discard("Refresh wrapper zoom controls");
                        if mode == Mode::Native {
                            view.failure = None;
                            view.forget_placement();
                        }
                    }
                    None => {}
                }
                view.native_body(ui, &mut wrapper.geometry, id, scale, row, zh)
            },
        );
        manager.parameters = parameters;
        *work = region.available_rect_before_wrap();
        for (id, layer) in wrapper.frames.floating(&self.desktop.wrapper_layout) {
            if let Some(view) = wrapper.views.get(id).filter(|v| !v.dismissing()) {
                let target = crate::floating::Target::Wrapper(id.to_owned(), view.generation);
                if activation.as_deref() == Some(id) {
                    target.clone().activate(ui.ctx());
                }
                target.visible(ui.ctx(), layer);
            }
        }
        for id in closed {
            self.dismiss_wrapper(&id, doc);
        }
        request
    }
}
