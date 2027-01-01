//! Compare against the current workspace revision. Only an explicit action emits an edit.
use crate::{tr, widgets};
use egui::*;
use serde_json::{Value, json};
use std::collections::HashSet;
use velto_protocol::{
    Document, Project, Track,
    mix_snapshots::{Action, Comparison, Edit, MAX_SNAPSHOTS, Snapshot, Strip, valid_name},
};

#[cfg(test)]
mod tests;

#[derive(Clone, Default)]
struct Editor {
    revision: u64,
    selected: Option<String>,
    form: Option<Form>,
}

#[derive(Clone)]
enum Form {
    Save(String, HashSet<String>),
    Rename(String),
    Delete,
}

pub(super) fn editor(ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
    let project = doc.project.as_ref()?;
    let id = ui.make_persistent_id((
        "mix-snapshots",
        &doc.file,
        &project.id,
        ui.ctx().viewport_id(),
    ));
    let label = if ui.available_width() < 420. {
        "A/B"
    } else {
        "Mix snapshots"
    };
    let button = ui
        .add_enabled(doc.error.is_none(), Button::new(tr(zh, label)).small())
        .on_hover_text(tr(zh, "Mix snapshots"));
    if !button.enabled() {
        Popup::close_id(ui.ctx(), id);
        ui.data_mut(|d| d.remove::<Editor>(id.with("state")));
        return None;
    }

    let screen = ui.ctx().content_rect();
    let width = (screen.width() - 32.).clamp(150., 450.);
    let above = button.rect.top() - screen.top();
    let below = screen.bottom() - button.rect.bottom();
    let margin = Frame::popup(ui.style()).total_margin().sum().y;
    let room = (above.max(below) - margin).max(0.);
    let mut popup = Popup::from_toggle_button_response(&button)
        .id(id)
        .width(width);
    if above > below {
        popup = popup.align(RectAlign::TOP_START);
    }
    popup
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(width);
            let key = id.with("state");
            let mut state = ui
                .data_mut(|d| d.remove_temp::<Editor>(key))
                .unwrap_or_default();
            // Never carry a destructive confirmation or track selection into a
            // different revision, or reopen a dismissed confirmation.
            if state.revision != doc.revision || button.clicked() {
                state.form = None;
                state.revision = doc.revision;
            }
            let request = ScrollArea::vertical()
                .min_scrolled_height(room)
                .max_height(room)
                .show(ui, |ui| {
                    ui.push_id(doc.revision, |ui| state.show(ui, project, zh))
                        .inner
                })
                .inner
                .filter(|_| !ui.input(widgets::pointer_cancelled));
            if let Some(edit) = &request {
                state.selected = Some(edit.id.clone());
                state.form = None;
                ui.close();
            }
            ui.data_mut(|d| d.insert_temp(key, state));
            request.map(|edit| {
                let mut value = json!(edit);
                value["op"] = "edit_mix_snapshot".into();
                value
            })
        })
        .and_then(|r| r.inner)
}

fn track_label(track: &Track) -> String {
    format!("{} · {}", track.name, track.id)
}

fn name_field(ui: &mut Ui, name: &mut String, zh: bool) -> bool {
    let width = ui.available_width();
    widgets::text_field(
        ui,
        TextEdit::singleline(name)
            .desired_width(width)
            .hint_text(tr(zh, "Snapshot name")),
    );
    let valid = valid_name(name);
    if !valid && !name.is_empty() {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            tr(zh, "Use a nonempty name of at most 256 UTF-8 bytes."),
        );
    }
    valid
}

impl Editor {
    fn show(&mut self, ui: &mut Ui, project: &Project, zh: bool) -> Option<Edit> {
        let t = |key: &str| tr(zh, key);
        ui.strong(t("Mix snapshots"));
        ui.label(t(
            "Restores base gain (dB), pan, mute and solo on saved tracks and buses.",
        ));
        ui.weak(t(
            "Automation, routing, sends, plug-ins, master gain and arrangement stay unchanged.",
        ));
        ui.separator();
        let saved = &project.mix_snapshots;
        let mut current = saved
            .iter()
            .find(|s| Some(&s.id) == self.selected.as_ref())
            .or_else(|| saved.first());
        if let Some(form) = self.form.take() {
            return self.edit_form(ui, project, current, form, zh);
        }
        if ui
            .add_enabled(
                saved.len() < MAX_SNAPSHOTS,
                Button::new(t("Save current mix…")),
            )
            .on_disabled_hover_text(t("Delete a snapshot before saving another."))
            .clicked()
        {
            let tracks = project.tracks.iter().map(|t| t.id.clone()).collect();
            self.form = Some(Form::Save(String::new(), tracks));
            return None;
        }
        if saved.is_empty() {
            ui.weak(t("No mix snapshots yet."));
            return None;
        }
        let height = ui.spacing().interact_size.y;
        ScrollArea::vertical()
            .id_salt("snapshots")
            .max_height(4. * (height + ui.spacing().item_spacing.y))
            .show_rows(ui, height, saved.len(), |ui, range| {
                for snapshot in &saved[range] {
                    let title = format!("{} · {}", snapshot.name, snapshot.id);
                    let selected = current.is_some_and(|s| s.id == snapshot.id);
                    let button = Button::selectable(selected, title.as_str())
                        .truncate()
                        .min_size(vec2(ui.available_width(), height));
                    if ui.add(button).on_hover_text(&title).clicked() {
                        self.selected = Some(snapshot.id.clone());
                        current = Some(snapshot);
                    }
                }
            });
        let snapshot = current?;
        ui.separator();
        let can_recall = compare(ui, project, snapshot, zh);
        ui.push_id(&snapshot.id, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(can_recall, Button::new(t("Recall mix")))
                    .clicked()
                {
                    return Some(Edit {
                        revision: self.revision,
                        action: Action::Recall,
                        id: snapshot.id.clone(),
                        name: None,
                        tracks: None,
                    });
                }
                if ui.button(t("Rename")).clicked() {
                    self.form = Some(Form::Rename(snapshot.name.clone()));
                }
                if ui.button(t("Delete")).clicked() {
                    self.form = Some(Form::Delete);
                }
                None
            })
            .inner
        })
        .inner
    }

    fn edit_form(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        current: Option<&Snapshot>,
        mut form: Form,
        zh: bool,
    ) -> Option<Edit> {
        let t = |key: &str| tr(zh, key);
        let (label, valid) = match &mut form {
            Form::Save(name, selected) => {
                ui.strong(t("Save current mix"));
                let valid = name_field(ui, name, zh);
                choose_tracks(ui, project, selected, zh);
                ("Save", valid && !selected.is_empty())
            }
            Form::Rename(name) => {
                let old = current?;
                ui.label(format!("{} · {}", t("Rename"), old.id));
                let valid = name_field(ui, name, zh);
                ("Rename", valid && *name != old.name)
            }
            Form::Delete => {
                let old = current?;
                ui.strong(format!("{} · {}", old.name, old.id));
                ui.label(t("Delete this snapshot and keep the current mix?"));
                ("Confirm deletion", true)
            }
        };
        let (submit, cancel) = ui
            .horizontal_wrapped(|ui| {
                let submit = ui.add_enabled(valid, Button::new(t(label))).clicked();
                (submit, ui.button(t("Cancel")).clicked())
            })
            .inner;
        if !submit {
            if !cancel {
                self.form = Some(form);
            }
            return None;
        }
        let (action, id, name, tracks) = match form {
            Form::Save(name, selected) => {
                let id = (1..)
                    .map(|n| format!("mix{n}"))
                    .find(|id| !project.mix_snapshots.iter().any(|s| &s.id == id))
                    .unwrap();
                let ids = project
                    .tracks
                    .iter()
                    .filter(|track| selected.contains(&track.id))
                    .map(|track| track.id.clone())
                    .collect();
                (Action::Save, id, Some(name), Some(ids))
            }
            Form::Rename(name) => (Action::Rename, current?.id.clone(), Some(name), None),
            Form::Delete => (Action::Delete, current?.id.clone(), None, None),
        };
        Some(Edit {
            revision: self.revision,
            action,
            id,
            name,
            tracks,
        })
    }
}

fn choose_tracks(ui: &mut Ui, project: &Project, selected: &mut HashSet<String>, zh: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.label(format!(
            "{} · {}/{}",
            tr(zh, "Tracks"),
            selected.len(),
            project.tracks.len()
        ));
        if ui.small_button(tr(zh, "Select all tracks")).clicked() {
            selected.extend(project.tracks.iter().map(|t| t.id.clone()));
        }
        if ui.small_button(tr(zh, "Clear")).clicked() {
            selected.clear();
        }
    });
    let height = ui.spacing().interact_size.y;
    ScrollArea::vertical()
        .id_salt("scope")
        .max_height(180.)
        .show_rows(ui, height, project.tracks.len(), |ui, range| {
            ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
            for track in &project.tracks[range] {
                let mut include = selected.contains(&track.id);
                let label = track_label(track);
                if ui
                    .checkbox(&mut include, label.as_str())
                    .on_hover_text(&label)
                    .changed()
                {
                    if include {
                        selected.insert(track.id.clone());
                    } else {
                        selected.remove(&track.id);
                    }
                }
            }
        });
}

fn compare(ui: &mut Ui, project: &Project, snapshot: &Snapshot, zh: bool) -> bool {
    let mut rows = snapshot.compare(project);
    // Keep blockers and actual changes visible even in a large project.
    rows.sort_by_key(|row| match row {
        Comparison::Missing(_) | Comparison::Replaced(_, _) => 0,
        Comparison::Included(track, saved) if saved.changed(track) => 1,
        Comparison::Included(_, _) => 2,
        Comparison::Excluded(_) => 3,
    });
    let blocked = matches!(
        rows.first(),
        Some(Comparison::Missing(_) | Comparison::Replaced(_, _))
    );
    let changes = rows
        .iter()
        .filter(|row| matches!(row, Comparison::Included(track, saved) if saved.changed(track)))
        .count();
    ui.label(format!(
        "{} · {} · {}",
        tr(zh, "Current → saved"),
        snapshot.name,
        snapshot.id
    ));
    if blocked {
        ui.colored_label(
            ui.visuals().error_fg_color,
            tr(
                zh,
                "A track is missing or was replaced. Nothing can be recalled.",
            ),
        );
    } else if changes == 0 {
        ui.weak(tr(zh, "The saved controls match the current mix."));
    } else {
        ui.weak(format!(
            "{} · {changes}",
            tr(zh, "Tracks to recall in one undo step")
        ));
        if rows
            .iter()
            .any(|row| matches!(row, Comparison::Included(t, s) if t.solo != s.solo))
        {
            ui.weak(tr(zh, "Solo can change which other tracks are audible."));
        }
    }
    let height = ui.spacing().interact_size.y;
    ScrollArea::vertical()
        .id_salt(("compare", &snapshot.id))
        .max_height(180.)
        .show_rows(ui, height, rows.len(), |ui, range| {
            for row in &rows[range] {
                let (name, detail) = match row {
                    Comparison::Excluded(t) => (track_label(t), tr(zh, "Outside snapshot")),
                    Comparison::Missing(s) => (s.track.clone(), tr(zh, "Track missing")),
                    Comparison::Replaced(t, _) => {
                        (track_label(t), tr(zh, "Different track identity"))
                    }
                    Comparison::Included(t, s) => (track_label(t), difference(t, s, zh)),
                };
                let text = format!("{name}    {detail}");
                ui.add_sized([ui.available_width(), height], Label::new(&text).truncate())
                    .on_hover_text(text);
            }
        });
    !blocked && changes != 0
}

fn difference(track: &Track, saved: &Strip, zh: bool) -> String {
    let mut values = Vec::new();
    if track.gain_db != saved.gain_db {
        values.push(format!("{} → {} dB", track.gain_db, saved.gain_db));
    }
    if track.pan != saved.pan {
        values.push(format!("{} {} → {}", tr(zh, "Pan"), track.pan, saved.pan));
    }
    for (label, from, to) in [
        ("Mute", track.mute, saved.mute),
        ("Solo", track.solo, saved.solo),
    ] {
        if from != to {
            let state = |on| tr(zh, if on { "On" } else { "Off" });
            values.push(format!("{} {} → {}", tr(zh, label), state(from), state(to)));
        }
    }
    if values.is_empty() {
        tr(zh, "Same controls")
    } else {
        values.join(" · ")
    }
}
