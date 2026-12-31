//! One local draft per project and viewport. Only Apply emits a project operation.
mod canvas;
mod catalog;
mod draft;
#[cfg(test)]
mod tests;
mod tools;

use crate::{patchbay::routes, theme::Theme, tr, widgets};
use canvas::Canvas;
use draft::{Draft, Insert, Snapshot};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::{
    Document, Project, Status, Track,
    network::{INPUT, Kind, Network, Node, OUTPUT},
};

#[derive(Clone, Default)]
struct Editor {
    snapshot: Option<Snapshot>,
    session: Option<Session>,
}

#[derive(Clone)]
struct Session {
    draft: Draft,
    canvas: Canvas,
    query: String,
    error: Option<String>,
}

#[derive(Clone, Copy)]
struct View<'a> {
    id: Id,
    theme: &'a Theme,
    zh: bool,
}

#[derive(Clone, Copy)]
struct Focus {
    layer: LayerId,
    frame: u64,
    active: bool,
}

fn focus_key(ctx: &Context) -> Id {
    Id::new(("network-focus", ctx.viewport_id()))
}

pub(crate) fn close_network(ctx: &Context, id: Id) {
    let key = focus_key(ctx);
    ctx.data_mut(|data| {
        // Preserve the draft exactly as the title button does.
        data.remove::<Focus>(key);
        data.insert_temp(id.with("open"), false);
    });
}

// Shortcut dispatch precedes the panel pass. A click in the floating
// editor need not change which docked panel is active underneath it.
pub(crate) fn network_focused(ctx: &Context) -> bool {
    let key = focus_key(ctx);
    let Some(focus) = ctx.data(|d| d.get_temp::<Focus>(key)) else {
        return false;
    };
    if ctx.cumulative_frame_nr() > focus.frame + 1 {
        return false;
    }
    let press = ctx.input(|i| i.pointer.interact_pos().filter(|_| i.pointer.any_pressed()));
    match press.and_then(|pos| ctx.layer_id_at(pos)) {
        Some(layer) if layer.order != Order::Foreground => layer == focus.layer,
        _ => focus.active,
    }
}

fn track_title(project: &Project, id: &str) -> String {
    project
        .tracks
        .iter()
        .find(|t| t.id == id)
        .map_or_else(|| id.into(), |t| format!("{} · {}", t.name, id))
}

pub(super) fn editor(
    ui: &mut Ui,
    doc: &Document,
    status: &Status,
    zh: bool,
    theme: &Theme,
) -> Option<Value> {
    let project = doc.project.as_ref()?;
    let view = View {
        id: Id::new(("module-network", &doc.file, &project.id)),
        theme,
        zh,
    };
    let id = view.id.with(ui.ctx().viewport_id());
    let key = focus_key(ui.ctx());
    let focused = network_focused(ui.ctx());
    ui.data_mut(|d| d.remove::<Focus>(key));
    let label = if ui.available_width() < 160. {
        "FX"
    } else {
        "Chains"
    };
    let mut open = ui
        .data(|d| d.get_temp::<bool>(id.with("open")))
        .unwrap_or(false);
    let toggled = ui
        .add(Button::selectable(open, tr(zh, label)).small())
        .on_hover_text(tr(zh, "Module network"))
        .clicked();
    if toggled {
        open = !open;
    }
    if !open {
        ui.data_mut(|d| d.remove::<bool>(id.with("open")));
        return None;
    }
    let mut state = ui
        .data_mut(|d| d.remove_temp::<Editor>(id))
        .unwrap_or_default();
    let mut request = None;
    let enabled = ui.is_enabled();
    crate::floating::Target::Network(id).show(
        ui.ctx(),
        Window::new(tr(zh, "Module network"))
            .id(id.with("window"))
            .enabled(enabled)
            .default_size(vec2(820., 456.))
            .min_size(vec2(288., 250.)),
        Frame::window(&ui.ctx().global_style()),
        &mut open,
        |ui| match state.show(ui, doc, project, status, view) {
            Ok(value) => request = value,
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, tr(zh, &error));
            }
        },
    );
    let frame = ui.ctx().cumulative_frame_nr();
    ui.data_mut(|d| {
        if let Some(layer) = d.remove_temp::<Option<LayerId>>(key).flatten()
            && enabled
            && open
        {
            d.insert_temp(
                key,
                Focus {
                    layer,
                    frame,
                    active: toggled || focused,
                },
            );
        }
        d.insert_temp(id, state);
        d.insert_temp(id.with("open"), open);
    });
    request
        .filter(|_| enabled && open && doc.error.is_none() && !ui.input(widgets::pointer_cancelled))
}

impl Editor {
    fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        project: &Project,
        status: &Status,
        view: View<'_>,
    ) -> Result<Option<Value>, String> {
        let zh = view.zh;
        if let Some(error) = &doc.error {
            return Err(error.clone());
        }
        if self
            .snapshot
            .as_ref()
            .is_none_or(|s| s.revision != doc.revision)
        {
            self.snapshot = Some(Snapshot::read(doc, project)?);
        }
        let snap = self.snapshot.as_ref().unwrap();
        let selected = snap
            .tracks(project)
            .find(|t| Some(&t.id) == status.track.as_ref())
            .or_else(|| snap.tracks(project).next())
            .ok_or("Select a track")?;
        let session = self
            .session
            .get_or_insert_with(|| Session::new(snap.open(selected)));
        let source = snap
            .tracks(project)
            .find(|t| t.id == session.draft.base.source);
        if let Some(track) = source {
            session.draft.observe(snap, track);
        }
        if source.is_none() || session.draft.revision != snap.revision {
            ui.colored_label(ui.visuals().warn_fg_color, tr(zh, draft::CHANGED));
            if let Some(track) = source
                && session.draft.check_base(snap, track).is_ok()
                && ui
                    .button(tr(zh, "Review against current revision"))
                    .clicked()
            {
                session.draft.revision = snap.revision;
                session.draft.review = None;
                session.canvas.armed = None;
            }
            if ui.button(tr(zh, "Discard draft")).clicked() {
                *session = Session::new(snap.open(source.unwrap_or(selected)));
            }
            return Ok(None);
        }
        let track = source.unwrap();
        ui.push_id((&track.id, doc.revision), |ui| {
            if session.draft.review.is_some() {
                session.review(ui, doc, track, zh)
            } else {
                session.edit(ui, snap, track, project, view);
                Ok(None)
            }
        })
        .inner
    }
}

impl Session {
    fn new(draft: Draft) -> Self {
        Self {
            draft,
            canvas: Canvas::default(),
            query: String::new(),
            error: None,
        }
    }

    fn edit(
        &mut self,
        ui: &mut Ui,
        snap: &Snapshot,
        track: &Track,
        project: &Project,
        view: View<'_>,
    ) {
        let zh = view.zh;
        let t = |key: &str| tr(zh, key);
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Track"));
            ui.add_enabled_ui(!self.draft.dirty(), |ui| {
                let combo = ComboBox::from_id_salt("source")
                    .selected_text(track_title(project, &track.id))
                    .width(168.)
                    .truncate();
                widgets::dropdown(ui, combo, |ui| {
                    for row in snap.tracks(project) {
                        let mut label = track_title(project, &row.id);
                        if snap.saved(&row.id).is_some() {
                            label.push_str("  •");
                        }
                        if ui.selectable_label(row.id == track.id, label).clicked() {
                            next = Some(row);
                        }
                    }
                });
            });
            ui.label(t("Output"));
            let target = &mut self.draft.graph.target;
            let label = target
                .as_deref()
                .map_or_else(|| t("Master"), |id| track_title(project, id));
            let combo = ComboBox::from_id_salt("target")
                .selected_text(label)
                .width(168.)
                .truncate();
            widgets::dropdown(ui, combo, |ui| {
                ui.selectable_value(target, None, t("Master"));
                for row in routes::destinations(project, track) {
                    if !snap.internal.contains(&row.id) {
                        ui.selectable_value(
                            target,
                            Some(row.id.clone()),
                            track_title(project, &row.id),
                        );
                    }
                }
            });
            if ui
                .add_enabled(
                    self.draft.dirty() && !self.draft.graph.nodes.is_empty(),
                    Button::new(t("Preview changes")),
                )
                .clicked()
            {
                self.error = self.draft.preview(false).err();
            }
            if self.draft.dirty() {
                if ui.button(t("Discard draft")).clicked() {
                    next = Some(track);
                }
            }
            if self.draft.removable() && ui.button(t("Remove chain")).clicked() {
                self.error = self.draft.preview(true).err();
            }
        });
        if let Some(row) = next {
            *self = Self::new(snap.open(row));
            return;
        }
        ui.separator();
        self.tools(ui, snap, project, zh);
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, t(error));
        }
        ui.separator();
        Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .show(ui, |ui| {
                if self.draft.review.is_none() {
                    let key = focus_key(ui.ctx());
                    let layer = ui.layer_id();
                    ui.data_mut(|d| d.insert_temp(key, Some(layer)));
                }
                self.canvas.show(ui, &mut self.draft, snap, project, view);
            });
    }

    fn review(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        track: &Track,
        zh: bool,
    ) -> Result<Option<Value>, String> {
        let t = |key: &str| tr(zh, key);
        let graph = self.draft.review.as_ref().unwrap();
        let deleting = graph.nodes.is_empty();
        let plan = graph.plan()?;
        let title = if deleting {
            "Remove chain"
        } else {
            "Save chain"
        };
        ui.heading(format!("{} · {} · {}", t(title), track.name, graph.id));
        ui.weak(t("One project edit. No plug-ins will be started."));
        let mut back = false;
        let mut apply = false;
        ui.horizontal(|ui| {
            back = ui.button(t("Back to draft")).clicked();
            apply = ui.button(t("Apply")).clicked() && !ui.input(widgets::pointer_cancelled);
        });
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, t(error));
        }
        ScrollArea::vertical().id_salt("review").show(ui, |ui| {
            for node in &self.draft.base.nodes {
                if !graph.nodes.iter().any(|n| n.id == node.id) {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        format!("− {} · {}", node.name, node.id),
                    );
                }
            }
            for row in plan {
                ui.separator();
                let destination = row.output.unwrap_or_else(|| t("Master"));
                ui.strong(format!("{}  →  {destination}", row.id));
                for send in row.sends {
                    ui.label(format!(
                        "{} · {} → {}",
                        t("Parallel send"),
                        send.id,
                        send.target
                    ));
                }
                for slot in row.inserts {
                    if let Some(device) = slot.device {
                        let name = graph
                            .nodes
                            .iter()
                            .find(|n| n.id == slot.id)
                            .map_or("", |n| n.name.as_str());
                        let bypass = if device.bypassed {
                            t("Bypass")
                        } else {
                            String::new()
                        };
                        ui.label(format!(
                            "{} · {name} · {} · {} {bypass}",
                            slot.id,
                            device.instance_id,
                            device.format.key()
                        ))
                        .on_hover_text(format!(
                            "{}\n{}",
                            device.class_id,
                            device.fingerprint.as_deref().unwrap_or_default()
                        ));
                    }
                }
            }
            for group in &graph.groups {
                ui.label(format!("{} · {}", group.name, group.nodes.join(", ")));
            }
        });
        if back {
            self.draft.review = None;
            self.error = None;
        } else if apply {
            // A reconnect can reuse the file, project ID and revision.
            let current = Snapshot::read(doc, doc.project.as_ref().ok_or(draft::CHANGED)?)?;
            match catalog::check(ui, &self.draft.base, graph)
                .and_then(|_| self.draft.submit(&current, track))
            {
                Ok(request) => return Ok(Some(request)),
                Err(error) => self.error = Some(error),
            }
        }
        Ok(None)
    }
}
