//! The mixer owns only the open view and the draft for a new group.
//! Every persisted change is a single revision-checked project operation.
mod controls;
#[cfg(test)]
mod tests;

use super::Mixer;
use crate::{tr, widgets};
use egui::*;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use velto_protocol::{
    Project, Status, Track,
    parameters::Parameter,
    vca::{MAX_VCAS, Vca},
};

#[derive(Clone, Default)]
struct Editor {
    revision: Option<u64>,
    selected: Option<String>,
    creating: Option<String>,
    name: String,
    draft: HashSet<String>,
    filter: String,
    point: String,
    audible: Vec<bool>,
}

pub(super) fn editor(ui: &mut Ui, mixer: &Mixer<'_>) -> Option<Value> {
    let doc = mixer.doc;
    let project = mixer.project;
    let zh = mixer.controls.zh;
    let id = Id::new(("vca", &doc.file, &project.id, ui.ctx().viewport_id()));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if ui
        .add(Button::selectable(open, "VCA").small())
        .on_hover_text(tr(zh, "VCA groups"))
        .clicked()
    {
        open = !open;
    }
    if !open {
        ui.data_mut(|d| d.remove::<bool>(id));
        return None;
    }
    let key = id.with("editor");
    let mut state = ui
        .data_mut(|d| d.remove_temp::<Editor>(key))
        .unwrap_or_default();
    let enabled = ui.is_enabled() && doc.error.is_none();
    let mut request = None;
    crate::detached::show_window(
        ui.ctx(),
        Window::new(tr(zh, "VCA groups"))
            .id(id.with("window"))
            .default_size(vec2(510., 385.))
            .min_width(300.)
            .vscroll(true),
        Frame::window(&ui.ctx().global_style()),
        &mut open,
        |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                ui.push_id((id, doc.revision), |ui| {
                    request = state.show(ui, mixer);
                });
            });
        },
    );
    ui.data_mut(|d| {
        d.insert_temp(key, state);
        d.insert_temp(id, open);
    });
    request.filter(|_| enabled && open && !ui.input(widgets::pointer_cancelled))
}

fn new_id(project: &Project, revision: u64) -> String {
    let used: HashSet<_> = project.vcas.iter().map(|v| v.id.as_str()).collect();
    (1..)
        .map(|n| format!("vca_{revision}_{n}"))
        .find(|id| !used.contains(id.as_str()))
        .unwrap()
}

impl Editor {
    fn select(&mut self, group: Option<&Vca>, project: &Project, status: &Status) {
        self.selected = group.map(|g| g.id.clone());
        self.creating = None;
        self.filter.clear();
        self.point.clear();
        self.draft.clear();
        self.name = group.map_or_else(
            || format!("VCA {}", project.vcas.len() + 1),
            |g| g.name.clone(),
        );
        if group.is_none()
            && let Some(track) = status.track.as_deref()
            && project.tracks.iter().any(|t| t.id == track)
            && !project.vcas.iter().any(|v| v.contains(track))
        {
            self.draft.insert(track.to_owned());
        }
    }

    fn sync(&mut self, mixer: &Mixer<'_>) {
        let p = mixer.project;
        if self.revision == Some(mixer.doc.revision) {
            return;
        }
        let initial = self.revision.is_none();
        self.revision = Some(mixer.doc.revision);
        self.audible = p.routing().map(|r| r.channels).unwrap_or_default();
        let selected = self.creating.take().or_else(|| self.selected.clone());
        if let Some(g) = p.vcas.iter().find(|v| Some(&v.id) == selected.as_ref()) {
            if self.selected.as_ref() != Some(&g.id) {
                self.select(Some(g), p, mixer.status);
            }
            self.name = g.name.clone();
        } else {
            let current = mixer.status.track.as_deref();
            let group = p
                .vcas
                .iter()
                .find(|v| initial && current.is_some_and(|id| v.contains(id)))
                .or_else(|| p.vcas.first());
            self.select(group, p, mixer.status);
        }
    }

    fn show(&mut self, ui: &mut Ui, mixer: &Mixer<'_>) -> Option<Value> {
        self.sync(mixer);
        let p = mixer.project;
        let zh = mixer.controls.zh;
        let revision = mixer.doc.revision;
        let selected = |id: &Option<String>| p.vcas.iter().find(|v| Some(&v.id) == id.as_ref());
        ui.horizontal_wrapped(|ui| {
            if !p.vcas.is_empty() {
                let title = selected(&self.selected)
                    .map(|v| format!("{} · {}", v.name, v.tracks.len()))
                    .unwrap_or_else(|| tr(zh, "New VCA"));
                widgets::dropdown(
                    ui,
                    ComboBox::from_id_salt("group")
                        .width(166.)
                        .selected_text(title),
                    |ui| {
                        for v in &p.vcas {
                            if ui
                                .selectable_label(
                                    self.selected.as_ref() == Some(&v.id),
                                    format!("{} · {}", v.name, v.id),
                                )
                                .clicked()
                            {
                                self.select(Some(v), p, mixer.status);
                            }
                        }
                    },
                );
                if ui
                    .add_enabled(p.vcas.len() < MAX_VCAS, Button::new(tr(zh, "New VCA")))
                    .clicked()
                {
                    self.select(None, p, mixer.status);
                }
            }
        });
        let group = selected(&self.selected);
        ui.push_id(self.selected.clone(), |ui| {
            let mut request = None;
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(zh, "Name"));
                widgets::text_field(ui, TextEdit::singleline(&mut self.name).desired_width(145.));
                let name = self.name.trim();
                if let Some(v) = group {
                    if ui
                        .add_enabled(
                            !name.is_empty() && name != v.name,
                            Button::new(tr(zh, "Rename")),
                        )
                        .clicked()
                    {
                        request = Some(json!({"op":"edit_vca","action":"update",
                            "revision":revision,"id":v.id,"name":name}));
                    }
                    if ui
                        .button(tr(zh, "Dissolve VCA"))
                        .on_hover_text(tr(zh, "Remove the VCA and its points. Keep every track."))
                        .clicked()
                    {
                        request = Some(json!({"op":"edit_vca","action":"delete",
                            "revision":revision,"id":v.id}));
                    }
                } else if ui
                    .add_enabled(!name.is_empty(), Button::new(tr(zh, "Create VCA")))
                    .clicked()
                {
                    let id = new_id(p, revision);
                    self.creating = Some(id.clone());
                    let tracks: Vec<_> = p
                        .tracks
                        .iter()
                        .filter(|t| self.draft.contains(&t.id))
                        .map(|t| &t.id)
                        .collect();
                    request = Some(json!({"op":"edit_vca","action":"create",
                        "revision":revision,"id":id,"name":name,"tracks":tracks}));
                }
            });
            ui.separator();
            let mut offset = Some(0.);
            if let Some(v) = group {
                let (effective, edit) = controls::strip(ui, mixer, v);
                offset = effective;
                request = request.or(edit);
            }
            request = request.or(self.members(ui, mixer, group, offset));
            if let Some(v) = group {
                ui.separator();
                let edit = controls::automation(ui, mixer, v, &mut self.point);
                request = request.or(edit);
            }
            request
        })
        .inner
    }

    fn members(
        &mut self,
        ui: &mut Ui,
        mixer: &Mixer<'_>,
        group: Option<&Vca>,
        offset: Option<f64>,
    ) -> Option<Value> {
        let p = mixer.project;
        let zh = mixer.controls.zh;
        let owners: HashMap<_, _> = p
            .vcas
            .iter()
            .flat_map(|v| v.tracks.iter().map(move |id| (id.as_str(), v)))
            .collect();
        let count = group.map_or(self.draft.len(), |v| v.tracks.len());
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} · {count}", tr(zh, "VCA members")));
            widgets::text_field(
                ui,
                TextEdit::singleline(&mut self.filter)
                    .hint_text(tr(zh, "Filter tracks"))
                    .desired_width(124.),
            );
        });
        ui.weak(tr(zh, "Track gain → post-fader gain (dB)"));
        let query = self.filter.trim().to_lowercase();
        let rows: Vec<_> = p
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                query.is_empty()
                    || t.name.to_lowercase().contains(&query)
                    || t.id.to_lowercase().contains(&query)
            })
            .collect();
        let mut request = None;
        let row = ui
            .spacing()
            .interact_size
            .y
            .max(ui.text_style_height(&TextStyle::Body));
        ScrollArea::vertical()
            .id_salt("members")
            .max_height(188.)
            .auto_shrink([false, true])
            .show_rows(ui, row, rows.len(), |ui, range| {
                for &(index, track) in &rows[range] {
                    let owner = owners.get(track.id.as_str()).copied();
                    let other = owner.filter(|v| Some(&v.id) != self.selected.as_ref());
                    let mut checked = if group.is_some() {
                        owner.is_some() && other.is_none()
                    } else {
                        self.draft.contains(&track.id)
                    };
                    ui.push_id(&track.id, |ui| {
                        ui.horizontal(|ui| {
                            let checkbox = ui
                                .add_enabled(other.is_none(), Checkbox::without_text(&mut checked));
                            if checkbox.changed() {
                                if let Some(v) = group {
                                    request =
                                        Some(membership(mixer.doc.revision, v, track, checked));
                                } else if checked {
                                    self.draft.insert(track.id.clone());
                                } else {
                                    self.draft.remove(&track.id);
                                }
                            }
                            let name = format!("{} · {}", track.name, track.id);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if let Some(other) = other {
                                    ui.weak(format!("VCA · {}", other.id))
                                        .on_hover_text(&other.name);
                                } else {
                                    let db = member_db(p, mixer.status, track);
                                    let trim = if checked { offset } else { Some(0.) };
                                    let audible = self.audible.get(index).copied().unwrap_or(false);
                                    let post = trim.filter(|_| audible).map(|gain| db + gain);
                                    ui.monospace(format!("{db:+.2} → {}", display_db(post)));
                                }
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(Label::new(&name).truncate()).on_hover_text(name);
                                });
                            });
                        });
                    });
                }
            });
        request
    }
}

fn display_db(value: Option<f64>) -> String {
    value.map_or_else(|| "−∞".into(), |db| format!("{db:+.2}"))
}

fn membership(revision: u64, v: &Vca, track: &Track, checked: bool) -> Value {
    let mut tracks = v.tracks.clone();
    if checked {
        tracks.push(track.id.clone());
    } else {
        tracks.retain(|id| id != &track.id);
    }
    json!({"op":"edit_vca","action":"update","revision":revision,"id":v.id,"tracks":tracks})
}

fn member_db(p: &Project, status: &Status, track: &Track) -> f64 {
    let address = Parameter::Gain.address(&track.id);
    let patch = &p.modulation;
    if status.modulation.len() == patch.nodes.len() + patch.connections.len()
        && let Some(i) = patch
            .connections
            .iter()
            .position(|link| link.target == address && link.amount() != 0.)
    {
        return f64::from(status.modulation[patch.nodes.len() + i]);
    }
    if status.playing
        && let Some(db) = Parameter::Gain.at_project(p, track, status.beat).as_f64()
    {
        return db;
    }
    f64::from(track.gain_db)
}
