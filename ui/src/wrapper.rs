//! Window state belongs to this desktop. A saved layout cannot start a host,
//! open an editor or restore permission to a previous worker generation.
pub(crate) mod controls;
pub(crate) mod frame;
pub(crate) mod geometry;
#[cfg(test)]
mod tests;

use crate::{Action, Document, Remote, Studio, plugins, tr};
use egui::{Context, Id, Rect, Ui, UiBuilder};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use velto_protocol::{editor_surface::EditorSurface, plugins::PluginDevice};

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

#[derive(Default)]
struct View {
    generation: u64,
    device: Option<PluginDevice>,
    controls: controls::Controls,
    mode: Mode,
    open: bool,
    failure: Option<String>,
    pending: Option<(u64, Placement)>,
    applied: Option<Placement>,
    retry: Option<Instant>,
}

impl View {
    fn desired(&self, revision: u64, surface: Option<EditorSurface>) -> Option<Placement> {
        if !self.open || self.pending.is_some() || self.retry.is_some_and(|t| t > Instant::now()) {
            return None;
        }
        let hidden = EditorSurface {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            visible: false,
            scale: 1.,
        };
        let surface = match self.mode {
            Mode::External => None,
            Mode::Parameters if self.failure.is_some() => None,
            Mode::Parameters => Some(hidden),
            Mode::Native => Some(surface.unwrap_or(hidden)),
        };
        let placement = Placement { revision, surface };
        (self.applied != Some(placement)).then_some(placement)
    }

    fn fallback(&mut self, error: &str) {
        if self.mode == Mode::Native {
            self.mode = Mode::External;
        }
        self.failure = Some(error.to_owned());
    }

    fn acknowledge(&mut self, ticket: u64, reply: &Value) {
        let Some((sent, placement)) = self.pending else {
            return;
        };
        if ticket != sent {
            return;
        }
        self.pending = None;
        let result = &reply["result"];
        if reply["ok"] == true
            && result["generation"] == self.generation
            && result["revision"] == placement.revision
        {
            self.applied = Some(placement);
            self.retry = None;
        } else if matches!(reply["code"].as_str(), Some("busy" | "conflict")) {
            self.retry = Some(Instant::now() + Duration::from_millis(120));
        } else {
            // Do not repeatedly send a placement the worker cannot support.
            self.fallback(reply["error"].as_str().unwrap_or("Editor placement failed"));
            self.applied = Some(Placement {
                revision: placement.revision,
                surface: None,
            });
        }
    }
}

#[derive(Default)]
pub(crate) struct Wrapper {
    frames: frame::Frames,
    geometry: geometry::Geometry,
    views: BTreeMap<String, View>,
    serial: u64,
    poll: Option<(u64, u64, bool)>,
    next: Option<Instant>,
    hosts: bool,
    detached: Vec<(String, u64)>,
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
        self.detached.retain(|(id, _)| id != instance);
        let v = self.views.entry(instance.into()).or_default();
        if v.generation != generation || v.device.is_none() {
            *v = View {
                generation,
                mode: if native {
                    Mode::Native
                } else {
                    Mode::Parameters
                },
                ..Default::default()
            };
        } else if native && !v.open {
            v.mode = Mode::Native;
            v.applied = None;
            v.failure = None;
        }
        v.open = native;
        self.frames.open(instance, instance);
        self.next = None;
    }

    fn close(&mut self, instance: &str, release: bool) {
        self.frames.close(instance);
        if let Some(v) = self.views.remove(instance)
            && release
            && v.open
        {
            // A workspace action may dismiss the frame, but may not cause
            // an implicit state save via control_plugin_editor(close).
            self.detached.push((instance.into(), v.generation));
        }
    }

    fn reconcile(&mut self, ctx: &Context, doc: &Document, manager: &plugins::Manager) {
        let Some(project) = doc.project.as_ref() else {
            return;
        };
        let mut removed = Vec::new();
        for (id, v) in &mut self.views {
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
                self.frames.open(id, &format!("{} · {}", name, track.name));
                v.device = Some(device.clone());
            }
            if manager
                .wrapper_failed_generation(doc.revision, id)
                .is_some()
            {
                v.mode = Mode::Parameters;
                v.open = false;
            }
        }
        for id in removed {
            self.close(&id, false)
        }
    }

    fn receive(
        &mut self,
        ticket: u64,
        reply: &Value,
        doc: Option<&Document>,
        manager: &mut plugins::Manager,
    ) {
        if let Some((expected, revision, hosts)) = self.poll
            && expected == ticket
        {
            self.poll = None;
            let result = &reply["result"];
            if reply["ok"] != true
                || result["revision"] != revision
                || !doc.is_some_and(|d| d.revision == revision)
            {
                return;
            }
            if hosts {
                manager.observe_wrapper_hosts(reply);
            } else {
                manager.observe_wrapper_editors(reply);
                for (id, v) in &mut self.views {
                    v.controls.devices(result);
                    let status = &result["editors"][id];
                    if status["generation"] != v.generation {
                        continue;
                    }
                    if let Some(error) = status["placement_error"].as_str() {
                        v.fallback(error);
                    }
                    if status["editor_open"] == false && status["pending"] != true {
                        v.open = false;
                        v.applied = None;
                        v.mode = Mode::Parameters;
                    }
                }
            }
            return;
        }
        for view in self.views.values_mut() {
            if view.pending.is_some_and(|(t, _)| t == ticket) {
                view.acknowledge(ticket, reply);
                return;
            }
        }
    }

    fn flush(&mut self, ctx: &Context, revision: u64, remote: &Remote) {
        if ctx.will_discard() {
            return;
        }
        let mut areas = self.geometry.finish(ctx);
        while let Some((instance, generation)) = self.detached.last() {
            self.serial += 1;
            if remote
                .wrapper(
                    self.serial,
                    json!({"op":"place_plugin_editor","revision":revision,
                "instance":instance,"generation":generation,"surface":null}),
                )
                .is_err()
            {
                break;
            }
            self.detached.pop();
        }
        if self.views.is_empty() {
            return;
        }
        for (id, view) in &mut self.views {
            if let Some(p) = view.desired(revision, areas.remove(id)) {
                self.serial += 1;
                if remote
                    .wrapper(
                        self.serial,
                        json!({"op":"place_plugin_editor","revision":revision,
                "instance":id,"generation":view.generation,"surface":p.surface}),
                    )
                    .is_ok()
                {
                    view.pending = Some((self.serial, p));
                }
            }
        }
        let now = Instant::now();
        if self.poll.is_none() && self.next.is_none_or(|t| now >= t) {
            self.serial += 1;
            let op = if self.hosts {
                "list_plugin_hosts"
            } else {
                "list_plugin_devices"
            };
            if remote.wrapper(self.serial, json!({"op":op})).is_ok() {
                self.poll = Some((self.serial, revision, self.hosts));
                self.next = Some(now + Duration::from_millis(500));
                self.hosts = !self.hosts;
            }
        }
    }
}

impl Studio {
    pub(crate) fn apply_wrapper_action(&mut self, action: Action, instance: &str, generation: u64) {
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
                    v.mode = Mode::Parameters;
                }
            }
            Action::WrapperClose
                if wrapper
                    .views
                    .get(instance)
                    .is_some_and(|v| v.generation == generation) =>
            {
                wrapper.close(instance, true);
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
                    v.mode = if action == Action::WrapperNative {
                        Mode::Native
                    } else {
                        Mode::External
                    };
                }
            }
            _ => {}
        }
    }

    pub(crate) fn wrapper_reply(&mut self, ticket: u64, reply: &Value) {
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
        }
    }

    pub(crate) fn wrappers(
        &mut self,
        ui: &mut Ui,
        work: &mut Rect,
        doc: &Document,
    ) -> Option<Value> {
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
        let closed = wrapper.frames.show(
            &mut region,
            &mut self.desktop.wrapper_layout,
            zh,
            |ui, id, scale| {
                let Some(view) = wrapper.views.get_mut(id) else {
                    return;
                };
                if self.offline.is_some() || doc.error.is_some() {
                    ui.disable()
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
                    return;
                }
                let t = |s: &'static str| tr(zh, s);
                if let Some(message) = &view.failure {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        t("The editor needs a separate window."),
                    )
                    .on_hover_text(message);
                } else if row["editor_supported"] == false {
                    ui.weak(t("No native editor. Use the parameter controls."));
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
                    &mut parameters,
                ) {
                    Some(Intent::Command(cmd)) => request = Some(cmd),
                    Some(Intent::Mode(mode)) => {
                        if mode != Mode::Parameters && !view.open {
                            // This comes from an explicit button, never a restored layout.
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    Id::new("velto-open-plugin"),
                                    (doc.revision, id.to_string()),
                                )
                            });
                        }
                        view.mode = mode;
                        if mode == Mode::Native {
                            view.failure = None;
                            view.applied = None;
                        }
                    }
                    None => {}
                }
                if view.mode == Mode::Native && view.open && ui.is_enabled() {
                    let rect = ui.available_rect_before_wrap();
                    if rect.is_positive() {
                        let _ = ui.allocate_rect(rect, egui::Sense::hover());
                        wrapper.geometry.register(ui, id, rect, scale);
                    }
                }
            },
        );
        manager.parameters = parameters;
        *work = region.available_rect_before_wrap();
        for id in closed {
            let close=wrapper.views.get(&id).filter(|v|v.open)
                .map(|v|json!({"op":"control_plugin_editor","action":"close","instance":id,"revision":doc.revision,"generation":v.generation}));
            if request.is_none()
                && let Some(cmd) = close
                && doc.error.is_none()
            {
                request = Some(cmd);
                wrapper.close(&id, false);
            } else {
                wrapper.close(&id, true);
            }
        }
        request
    }
}
