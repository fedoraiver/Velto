//! The header and context menu dispatch the same revisioned operation.
use super::*;
use crate::widgets::Control;
use velto_protocol::track_versions::{MAIN, MAX_VERSIONS, TrackVersionAction, TrackVersionEdit};

mod selection;
pub(super) use selection::NoteMemory;
#[cfg(test)]
mod tests;

pub(super) fn split_title(mut title: Rect) -> (Rect, Option<Rect>) {
    if title.width() < 57. || title.height() < 13. {
        return (title, None);
    }
    let width = (title.width() - 70.).clamp(25., 88.);
    let button = Rect::from_min_max(pos2(title.right() - width, title.top()), title.max);
    title.max.x = button.left() - 3.;
    (title, Some(button))
}

pub(super) fn header(
    ui: &mut Ui,
    doc: &Document,
    track: &Track,
    rect: Rect,
    theme: &Theme,
    zh: bool,
) -> Option<Value> {
    let title = tr(zh, "Track versions");
    let index = track.versions.iter().position(|v| v.active).unwrap_or(0);
    let name = track
        .active_version()
        .map_or_else(|| tr(zh, "Main"), |v| v.name.clone());
    let label = if rect.width() >= 54. {
        format!("{name} ▾")
    } else {
        format!("V{}", index + 1)
    };
    let id = ui
        .id()
        .with(("track-versions", &doc.file, doc.revision, &track.id));
    let button = Control::new(theme, &label)
        .tab(false)
        .name(&title)
        .at(ui, id, rect)
        .on_hover_text(format!("{title} · {name}"));
    Popup::from_toggle_button_response(&button)
        .width(272_f32.min(ui.ctx().content_rect().width() - 24.).max(1.))
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.strong(format!("{title} · {}", track.name));
            editor(ui, doc, track, zh)
        })
        .and_then(|popup| popup.inner)
}

pub(super) fn menu(ui: &mut Ui, doc: &Document, track: &Track, zh: bool) -> Option<Value> {
    let mut request = None;
    ui.menu_button(tr(zh, "Track versions"), |ui| {
        request = editor(ui, doc, track, zh);
    });
    request
}

fn command(
    doc: &Document,
    track: &Track,
    action: TrackVersionAction,
    version: Option<&str>,
    name: Option<&str>,
) -> Value {
    let mut value = json!(TrackVersionEdit {
        revision: doc.revision,
        track: track.id.clone(),
        action,
        version: version.map(str::to_owned),
        name: name.map(str::to_owned),
    });
    value["op"] = json!("edit_track_version");
    value
}

fn editor(ui: &mut Ui, doc: &Document, track: &Track, zh: bool) -> Option<Value> {
    let t = |key| tr(zh, key);
    if doc.error.is_some() {
        ui.label(t("Fix the project source before editing versions."));
        return None;
    }
    if !track.frozen_clips.is_empty() {
        ui.label(t("Thaw the track before editing versions."));
        return None;
    }
    ui.push_id((&doc.file, doc.revision, &track.id), |ui| {
        controls(ui, doc, track, zh)
    })
    .inner
}

fn controls(ui: &mut Ui, doc: &Document, track: &Track, zh: bool) -> Option<Value> {
    use TrackVersionAction::*;
    let t = |key| tr(zh, key);
    let mut request = None;
    let active = track.active_version().map_or(MAIN, |v| v.id.as_str());
    ScrollArea::vertical().max_height(172.).show(ui, |ui| {
        if track.versions.is_empty() {
            ui.label(format!("✓ {}   ·   {}", t("Main"), track.clips.len()));
        }
        for version in &track.versions {
            let count = if version.active {
                track.clips.len()
            } else {
                version.clips.len()
            };
            let row = format!("{}   ·   {count}", version.name);
            let response = ui
                .push_id(&version.id, |ui| {
                    ui.add(Button::selectable(version.active, row).truncate())
                })
                .inner;
            if response.on_hover_text(&version.name).clicked() && !version.active {
                request = Some(command(doc, track, Activate, Some(&version.id), None));
            }
        }
    });
    ui.separator();
    let key = ui.id().with("version-name");
    let mut name = ui.data_mut(|d| d.remove_temp::<String>(key).unwrap_or_default());
    let hint = t("Version name");
    ui.add(TextEdit::singleline(&mut name).hint_text(&hint));
    let can_create = track.versions.len() < MAX_VERSIONS;
    let suggested = format!("{} {}", t("Version"), track.versions.len().max(1) + 1);
    let proposed = if name.trim().is_empty() {
        &suggested
    } else {
        &name
    };
    ui.horizontal_wrapped(|ui| {
        for (label, action) in [
            ("New empty version", Create),
            ("Copy current version", Duplicate),
        ] {
            if ui.add_enabled(can_create, Button::new(t(label))).clicked() {
                request = Some(command(doc, track, action, None, Some(proposed)));
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!name.trim().is_empty(), Button::new(t("Rename version")))
            .clicked()
        {
            request = Some(command(doc, track, Rename, Some(active), Some(&name)));
        }
        if ui
            .add_enabled(track.versions.len() > 1, Button::new(t("Delete version")))
            .clicked()
        {
            request = Some(command(doc, track, Delete, Some(active), None));
        }
    });
    if request.is_some() {
        ui.close();
    } else if !name.is_empty() {
        ui.data_mut(|d| d.insert_temp(key, name));
    }
    request
}
