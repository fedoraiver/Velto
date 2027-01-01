//! The Arrangement selection seeds the member list. The draft has no effect
//! on the project or on ghost-note defaults until the engine accepts the edit.
use super::*;
use crate::widgets;
use velto_protocol::track_groups::{GroupEdit, Link, TrackGroup};

fn request(revision: u64, group: GroupEdit) -> Value {
    json!({"op":"edit_track", "action":"group", "revision":revision, "group":group})
}

#[derive(Clone, Default)]
struct Draft {
    revision: u64,
    creating: bool,
    id: String,
    tracks: Vec<String>,
    links: Vec<Link>,
}

impl Draft {
    fn new(
        project: &Project,
        revision: u64,
        track: &Track,
        selection: Option<std::ops::RangeInclusive<usize>>,
    ) -> Self {
        if let Some(group) = project.track_group(&track.id) {
            return Self {
                revision,
                creating: false,
                id: group.id.clone(),
                tracks: group.tracks.clone(),
                links: group.links.clone(),
            };
        }
        let anchor = project
            .tracks
            .iter()
            .position(|t| t.id == track.id)
            .unwrap();
        let lanes = selection
            .filter(|lanes| lanes.contains(&anchor))
            .unwrap_or(anchor..=anchor);
        let tracks = lanes
            .filter_map(|i| project.tracks.get(i))
            .filter(|t| project.track_group(&t.id).is_none())
            .map(|t| t.id.clone())
            .collect();
        let id = (0..)
            .map(|n| format!("group_{:x}", revision.wrapping_add(n)))
            .find(|id| project.track_groups.iter().all(|g| g.id != *id))
            .unwrap();
        Self {
            revision,
            creating: true,
            id,
            tracks,
            links: vec![Link::Gain, Link::Pan, Link::Mute, Link::Solo],
        }
    }

    fn change(&self, project: &Project) -> Option<GroupEdit> {
        if self.tracks.len() < 2 || !velto_protocol::identifier(&self.id) {
            return None;
        }
        let old = project.track_groups.iter().find(|g| g.id == self.id);
        if self.creating {
            return old.is_none().then(|| GroupEdit::Create {
                id: self.id.clone(),
                tracks: self.tracks.clone(),
                links: self.links.clone(),
                paused: false,
            });
        }
        let old = old?;
        let tracks = (old.tracks != self.tracks).then(|| self.tracks.clone());
        let links = (old.links != self.links).then(|| self.links.clone());
        (tracks.is_some() || links.is_some()).then(|| GroupEdit::Update {
            id: self.id.clone(),
            tracks,
            links,
            paused: None,
        })
    }

    fn form(&mut self, ui: &mut Ui, project: &Project, zh: bool) -> Option<Value> {
        let t = |key| tr(zh, key);
        let title = if self.creating {
            "Create track group"
        } else {
            "Edit track group"
        };
        ui.set_width(360_f32.min((ui.ctx().content_rect().width() - 48.).max(180.)));
        if !widgets::modal_title(ui, Label::new(RichText::new(t(title)).strong())) {
            return None;
        }
        ui.horizontal(|ui| {
            ui.label(t("Group ID"));
            if self.creating {
                ui.text_edit_singleline(&mut self.id);
            } else {
                ui.monospace(&self.id);
            }
        });
        if self.creating
            && (!velto_protocol::identifier(&self.id)
                || project.track_groups.iter().any(|group| group.id == self.id))
        {
            ui.weak(t("Use a unique, valid track group ID."));
        }
        ui.separator();
        ui.strong(format!("{}  ·  {}", t("Members"), self.tracks.len()));
        let height = (ui.ctx().content_rect().height() * 0.32).clamp(72., 240.);
        ScrollArea::vertical().max_height(height).show_rows(
            ui,
            ui.spacing().interact_size.y,
            project.tracks.len(),
            |ui, rows| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                for track in &project.tracks[rows] {
                    let other = project
                        .track_group(&track.id)
                        .filter(|g| self.creating || g.id != self.id);
                    let mut selected = self.tracks.contains(&track.id);
                    let mut label = format!("{}  ·  {}", track.name, track.id);
                    if let Some(group) = other {
                        label.push_str(&format!("   [{}]", group.id));
                    }
                    ui.push_id(&track.id, |ui| {
                        let response = ui.add_enabled(
                            other.is_none(),
                            Checkbox::new(&mut selected, label.as_str()),
                        );
                        if response
                            .on_hover_text(label)
                            .on_disabled_hover_text(t("Already grouped"))
                            .changed()
                        {
                            check(&mut self.tracks, &track.id, selected);
                        }
                    });
                }
            },
        );
        if self.tracks.len() < 2 {
            ui.weak(t("Choose at least two tracks."));
        }
        ui.separator();
        ui.strong(t("Linked controls"));
        ui.horizontal_wrapped(|ui| {
            for (link, name) in [
                (Link::Gain, "Gain"),
                (Link::Pan, "Pan"),
                (Link::Color, "Color"),
                (Link::Mute, "Mute"),
                (Link::Solo, "Solo"),
            ] {
                let mut selected = self.links.contains(&link);
                if ui.checkbox(&mut selected, t(name)).changed() {
                    check(&mut self.links, &link, selected);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if self.links.is_empty() {
                ui.weak(t("No linked controls"));
            } else if ui.small_button(t("Unlink all")).clicked() {
                self.links.clear();
            }
            if self.links.contains(&Link::Gain) || self.links.contains(&Link::Pan) {
                ui.weak(t("Keep relative gain and pan."));
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            let change = self.change(project);
            let apply = if self.creating { title } else { "Apply" };
            if ui
                .add_enabled(change.is_some(), Button::new(t(apply)))
                .clicked()
            {
                return change.map(|change| request(self.revision, change));
            }
            if ui.button(t("Cancel")).clicked() {
                ui.close();
            }
            None
        })
        .inner
    }
}

fn check<T: PartialEq + Clone>(items: &mut Vec<T>, item: &T, selected: bool) {
    if selected {
        items.push(item.clone());
    } else {
        items.retain(|entry| entry != item);
    }
}

fn pause(group: &TrackGroup) -> GroupEdit {
    GroupEdit::Update {
        id: group.id.clone(),
        paused: Some(!group.paused),
        tracks: None,
        links: None,
    }
}

pub(super) fn menu(
    ui: &mut Ui,
    editor: Id,
    doc: &Document,
    project: &Project,
    track: &Track,
    selection: Option<&marquee::Marquee>,
    zh: bool,
) -> Option<Value> {
    if doc.error.is_some() || project.tracks.len() < 2 {
        return None;
    }
    let group = project.track_group(&track.id);
    if let Some(group) = group {
        ui.weak(format!("{}  ·  {}", tr(zh, "Track edit group"), group.id));
    }
    let title = if group.is_some() {
        "Edit track group"
    } else {
        "Create track group"
    };
    if menu_item(ui, zh, title, "") {
        let lanes = selection
            .filter(|m| m.revision == doc.revision)
            .filter(|m| m.time_range().is_some())
            .map(|m| m.lanes.clone());
        let draft = Draft::new(project, doc.revision, track, lanes);
        ui.data_mut(|d| d.insert_temp(editor, draft));
    }
    if let Some(group) = group {
        if group.links.is_empty() {
            ui.weak(tr(zh, "No linked controls"));
        }
        if group.paused || !group.links.is_empty() {
            let toggle = if group.paused {
                "Resume linking"
            } else {
                "Pause linking"
            };
            if menu_item(ui, zh, toggle, "") {
                return Some(request(doc.revision, pause(group)));
            }
        }
        if menu_item(ui, zh, "Ungroup tracks", "") {
            return Some(request(
                doc.revision,
                GroupEdit::Delete {
                    id: group.id.clone(),
                },
            ));
        }
    }
    ui.separator();
    None
}

pub(super) fn show(
    ui: &mut Ui,
    editor: Id,
    doc: &Document,
    project: &Project,
    zh: bool,
) -> Option<Value> {
    let mut draft = ui.data_mut(|d| d.remove_temp::<Draft>(editor))?;
    if doc.error.is_some() || doc.revision != draft.revision {
        return None;
    }
    let response =
        widgets::modal(ui.ctx(), editor).show(ui.ctx(), |ui| draft.form(ui, project, zh));
    if response.inner.is_none() && !response.should_close() {
        ui.data_mut(|d| d.insert_temp(editor, draft));
    }
    response.inner
}

#[cfg(test)]
mod tests;
