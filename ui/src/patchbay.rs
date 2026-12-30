//! Shared track routing. The panels provide geometry, and only finish can
//! return an edit. Keep the drag tied to the original panel and snapshot.
pub(crate) mod nodes;
mod paint;
pub(crate) mod routes;
#[cfg(test)]
mod send_tests;
mod sends;
mod sidechains;
#[cfg(test)]
mod tests;

pub(crate) use sidechains::publish_inputs;

use crate::{preview, tr, widgets};
use egui::*;
use routes::{MASTER, Mode, output};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use velto_protocol::{Document, Status, Track};

#[derive(Clone, Copy, Debug, Hash)]
pub(crate) enum Surface {
    Arrangement,
    Mixer,
}

struct Drag {
    owner: Id,
    snapshot: Id,
    mode: Mode,
    source: String,
    choices: HashSet<String>,
}

struct Ports {
    input: Pos2,
    output: Option<Pos2>,
    clip: Rect,
    over: bool,
    enabled: bool,
}

pub(crate) struct View<'a> {
    doc: &'a Document,
    status: &'a Status,
    zh: bool,
    surface: Surface,
    owner: Id,
    project: Id,
    snapshot: Id,
    mode: Option<Mode>,
    writable: bool,
    tracks: HashMap<&'a str, &'a Track>,
    inputs: sidechains::Inputs,
    ports: HashMap<&'a str, Ports>,
    request: Option<Value>,
}

impl<'a> View<'a> {
    pub(crate) fn new(
        ui: &Ui,
        doc: &'a Document,
        status: &'a Status,
        zh: bool,
        surface: Surface,
    ) -> Self {
        let owner = ui.id().with(("patchbay", ui.ctx().viewport_id(), surface));
        let project = doc.project.as_ref();
        let snapshot = owner.with((&doc.file, project.map(|p| &p.id), doc.revision));
        let mut view = Self {
            doc,
            status,
            zh,
            surface,
            owner,
            project: Id::new(("patchbay-routes", &doc.file, project.map(|p| &p.id))),
            snapshot,
            mode: ui.data(|d| d.get_temp(owner)).or(match surface {
                Surface::Arrangement => None,
                Surface::Mixer => Some(Mode::Output),
            }),
            writable: ui.is_enabled() && project.is_some() && doc.error.is_none(),
            tracks: project
                .into_iter()
                .flat_map(|p| &p.tracks)
                .map(|t| (t.id.as_str(), t))
                .collect(),
            inputs: sidechains::Inputs::default(),
            ports: HashMap::new(),
            request: None,
        };
        if view.mode == Some(Mode::Sidechain) {
            view.load_inputs(ui.ctx());
        }
        view
    }

    pub(crate) fn active(&self) -> bool {
        self.mode.is_some()
    }

    // A drag belongs to one surface. Its submitted endpoints belong to the
    // project, even when the next frame shows them in a different panel.
    fn stage_connection(&self, ctx: &Context, request: &Value) {
        let Some(source) = request["track"].as_str() else {
            return;
        };
        let (mode, target) = match (request["op"].as_str(), request["action"].as_str()) {
            (Some("edit_track"), Some("update")) => (Mode::Output, &request["output"]),
            (Some("edit_routing"), Some("add")) if request["kind"] == "send" => {
                let Some(mode) = self.mode else { return };
                (mode, &request["target"])
            }
            _ => return,
        };
        if let Some(target) = target.as_str() {
            preview::stage(
                ctx,
                self.project.with((source, mode)),
                request,
                preview::Until::Document(self.doc.revision),
                (self.doc.revision, target.to_owned()),
            );
        }
    }

    fn pending_target(&self, ctx: &Context, source: &Track, mode: Mode) -> Option<&'a str> {
        let key = self.project.with((source.id.as_str(), mode));
        let (revision, address) = preview::get::<(u64, String)>(ctx, key)?;
        if self.doc.error.is_none() && revision == self.doc.revision {
            let target = match mode {
                Mode::Output if address == MASTER => return Some(MASTER),
                Mode::Sidechain => self.inputs.resolve(&address),
                _ => Some(address.as_str()),
            };
            if let Some(track) = target.and_then(|id| self.tracks.get(id).copied()) {
                return Some(&track.id);
            }
        }
        preview::clear(ctx, key);
        None
    }

    pub(crate) fn toolbar(&mut self, ui: &mut Ui) {
        let previous = self.mode;
        if matches!(self.surface, Surface::Arrangement) {
            let mut enabled = self.active();
            let button = ui.checkbox(&mut enabled, tr(self.zh, "Routing"))
                .on_hover_text(tr(self.zh, "Show connections for the selected track. Drag an output to an input to change the route."));
            if button.changed() {
                self.mode = enabled.then_some(Mode::Output);
                ui.close();
            }
            // The arrangement already hosts these options inside its context menu.
            if let Some(mode) = self.mode {
                self.mode_choices(ui, mode);
            }
        } else if let Some(mode) = self.mode {
            let label = tr(self.zh, mode.label());
            let caption = if ui.available_width() < 120. {
                "▼".to_owned()
            } else {
                format!("{label}  ▼")
            };
            let button = ui.small_button(caption).on_hover_text(label);
            Popup::menu(&button).show(|ui| self.mode_choices(ui, mode));
        }
        if self.mode != previous {
            if self.mode == Some(Mode::Sidechain) {
                self.load_inputs(ui.ctx());
            }
            ui.data_mut(|d| match self.mode {
                Some(mode) => {
                    d.insert_temp(self.owner, mode);
                }
                None => d.remove::<Mode>(self.owner),
            });
        }
    }

    fn mode_choices(&mut self, ui: &mut Ui, mode: Mode) {
        for &choice in Mode::ALL {
            if ui
                .selectable_label(choice == mode, tr(self.zh, choice.label()))
                .clicked()
            {
                self.mode = Some(choice);
                ui.close();
            }
        }
    }

    pub(crate) fn selector(&mut self, ui: &mut Ui, track: &Track, width: f32) {
        let Some(project) = self.doc.project.as_ref() else {
            return;
        };
        let Some(&source) = self.tracks.get(track.id.as_str()) else {
            return;
        };
        let current = self
            .pending_target(ui.ctx(), source, Mode::Output)
            .unwrap_or_else(|| output(source));
        let master = tr(self.zh, "Master");
        let title = self
            .tracks
            .get(current)
            .map_or(master.as_str(), |t| t.name.as_str());
        let owned = crate::panels::mixer::managed(ui.ctx(), self.doc);
        let enabled = self.writable
            && ui.is_enabled()
            && !crate::panels::mixer::network_output(ui.ctx(), self.doc, &source.id);
        ui.scope(|ui| {
            if !enabled {
                ui.disable();
            }
            ui.set_width(width.max(1.));
            ui.spacing_mut().button_padding.x = 3.;
            ui.spacing_mut().icon_width = 10.;
            let combo = ComboBox::from_id_salt(self.snapshot.with(("selector", &source.id)))
                .width(width)
                .selected_text(title)
                .truncate();
            widgets::dropdown(ui, combo, |ui| {
                if !enabled {
                    ui.close();
                    return;
                }
                let tracks = routes::destinations(project, source);
                for (id, name) in std::iter::once((MASTER, master.clone())).chain(
                    tracks
                        .into_iter()
                        .filter(|t| !owned.internal.contains(&t.id))
                        .map(|t| (t.id.as_str(), format!("{} · {}", t.name, t.id))),
                ) {
                    if ui.selectable_label(current == id, name).clicked() && current != id {
                        self.request = Mode::Output.command(self.doc, source, id);
                    }
                }
            })
            .on_hover_text(format!(
                "{} · {} · {}",
                tr(self.zh, Mode::Output.label()),
                title,
                current
            ));
        });
    }

    pub(crate) fn ports(&mut self, ui: &Ui, track: Option<&Track>, rect: Rect) {
        let Some(mode) = self.mode else { return };
        let clip = rect.intersect(ui.clip_rect());
        if !clip.is_positive() || !ui.is_rect_visible(rect) {
            return;
        }
        if track.is_none() && mode != Mode::Output {
            // Sends have no master inlet. Use the spare space as a compact legend.
            ui.painter_at(clip).text(
                rect.center(),
                Align2::CENTER_CENTER,
                tr(self.zh, mode.short_label()),
                TextStyle::Small.resolve(ui.style()),
                ui.visuals().text_color(),
            );
            return;
        }
        let source = match track {
            Some(track) => {
                let Some(&source) = self.tracks.get(track.id.as_str()) else {
                    return;
                };
                Some(source)
            }
            None => None,
        };
        let key = source.map_or(MASTER, |t| t.id.as_str());
        let owned = crate::panels::mixer::managed(ui.ctx(), self.doc);
        let enabled =
            self.writable && ui.is_enabled() && !owned.invalid && !owned.internal.contains(key);
        let offset = vec2(rect.width() * 0.25, 0.);
        let input = if source.is_some() {
            rect.center() - offset
        } else {
            rect.center()
        };
        let output = source.map(|_| rect.center() + offset);
        let hit = |at| {
            Rect::from_center_size(at, vec2((rect.width() * 0.5).min(20.), 20.)).intersect(rect)
        };
        let inlet = ui.interact(hit(input), self.snapshot.with(("in", key)), Sense::hover());
        let over = enabled && ui.rect_contains_pointer(hit(input));
        inlet.on_hover_ui(|ui| self.inlet_hint(ui, source, mode));
        if let (Some(track), Some(at)) = (source, output) {
            let enabled = enabled && !(mode == Mode::Output && owned.output(key));
            let sense = match (enabled, mode) {
                (false, _) => Sense::hover(),
                (_, Mode::Output) => Sense::drag(),
                _ => Sense::click_and_drag(),
            };
            let response = ui
                .interact(hit(at), self.outlet(key), sense)
                .on_hover_text(format!(
                    "{} · {} · {}\n{}",
                    tr(self.zh, mode.label()),
                    track.name,
                    track.id,
                    tr(
                        self.zh,
                        if mode == Mode::Output {
                            "Drag to an input"
                        } else {
                            "Click to add or adjust sends, or drag to an input."
                        }
                    ),
                ));
            if enabled {
                let response = response.on_hover_cursor(CursorIcon::Grab);
                if mode != Mode::Output && !ui.input(widgets::pointer_cancelled) {
                    self.send_menu(&response, track, mode);
                }
                // Never recreate a cancelled payload while the button is still held.
                if response.drag_started_by(PointerButton::Primary)
                    && !ui.input(widgets::pointer_cancelled)
                    && let Some(project) = self.doc.project.as_ref()
                {
                    let mut choices = self.choices(mode, project, track);
                    if mode == Mode::Output
                        && let Some(current) = self.pending_target(ui.ctx(), track, mode)
                    {
                        choices.remove(current);
                    }
                    DragAndDrop::set_payload(
                        ui.ctx(),
                        Drag {
                            owner: self.owner,
                            snapshot: self.snapshot,
                            mode,
                            source: key.to_owned(),
                            choices,
                        },
                    );
                }
            }
        }
        self.ports.insert(
            key,
            Ports {
                input,
                output,
                clip,
                over,
                enabled,
            },
        );
    }

    fn outlet(&self, key: &str) -> Id {
        self.snapshot.with(("out", self.mode, key))
    }

    pub(crate) fn finish(mut self, ui: &Ui) -> Option<Value> {
        let ctx = ui.ctx();
        let mut drag = DragAndDrop::payload::<Drag>(ctx).filter(|d| d.owner == self.owner);
        let released = ui.input(|i| i.pointer.primary_released());
        if let Some(d) = drag.as_deref() {
            let captured = if released {
                ctx.drag_stopped_id()
            } else {
                ctx.dragged_id()
            };
            if d.snapshot != self.snapshot
                || Some(d.mode) != self.mode
                || !self.writable
                || !ui.is_enabled()
                || ui.input(widgets::pointer_cancelled)
                || captured != Some(self.outlet(&d.source))
                || !self.ports.get(d.source.as_str()).is_some_and(|p| p.enabled)
            {
                DragAndDrop::clear_payload(ctx);
                drag = None;
            }
        }
        let target = drag.as_deref().and_then(|d| {
            self.ports
                .iter()
                .find_map(|(&id, port)| (port.over && d.choices.contains(id)).then_some(id))
        });
        if released && let Some(d) = drag.take() {
            DragAndDrop::clear_payload(ctx);
            if let Some(target) = target
                && let Some(&source) = self.tracks.get(d.source.as_str())
            {
                if d.mode == Mode::Sidechain {
                    self.drop_sidechain(ctx, source, target);
                } else {
                    self.request = d.mode.command(self.doc, source, target);
                }
            }
        }
        if self.mode == Some(Mode::Sidechain) {
            self.choose_inlet(ui);
        }
        let request = self
            .request
            .take()
            .filter(|_| self.writable && ui.is_enabled() && !ui.input(widgets::pointer_cancelled));
        if let Some(edit) = &request {
            self.stage_connection(ctx, edit);
        }
        if let Some(mode) = self.mode {
            self.paint(ui, mode, drag.as_deref(), target.filter(|_| !released));
        }
        request
    }
}
