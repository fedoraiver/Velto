//! The engine owns validation, publication and preparation. A path draft is
//! scoped to the visible track and revision and grants no access.
use super::Preparation;
use crate::tr;
use egui::{Button, TextEdit, Ui};
use serde_json::{Value, json};
use velto_protocol::{Document, Track};

pub(crate) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    track: &Track,
    zh: bool,
    preparation: &mut Preparation,
) -> Option<Value> {
    let t = |key: &str| tr(zh, key);
    let revision = doc.revision;
    if !track.frozen_clips.is_empty() {
        ui.separator();
        ui.strong(t("Frozen track"));
        let region = track.clips.first()?.media.as_ref()?;
        let source = doc
            .project
            .as_ref()?
            .media
            .iter()
            .find(|m| m.id == region.source)?;
        ui.label(&source.path);
        let prepare = preparation.source(ui, doc, source, zh);
        if ui
            .add_enabled(doc.error.is_none(), Button::new(t("Thaw track")))
            .on_hover_text(t(
                "Restore the instrument clips. Keep the WAV and media resource.",
            ))
            .clicked()
        {
            return Some(json!({"op":"thaw_track","revision":revision,"track":track.id}));
        }
        return prepare;
    }
    if track.clips.is_empty() || track.clips.iter().any(|c| c.media.is_some()) {
        return None;
    }
    let id = ui.id().with(("freeze", &doc.file, revision, &track.id));
    let Some(mut path) = ui.data(|data| data.get_temp::<String>(id)) else {
        if ui.small_button(t("Freeze track…")).clicked() {
            ui.data_mut(|data| data.insert_temp(id, format!("freeze_{}_{revision}.wav", track.id)));
        }
        return None;
    };
    ui.label(t("New WAV path"));
    ui.add(TextEdit::singleline(&mut path).desired_width(f32::INFINITY));
    ui.weak(t("Whole track before gain and pan. Follow File → Export audio, then prepare the WAV from an approved folder."));
    let mut request = None;
    let close = ui.horizontal_wrapped(|ui| {
        if ui.add_enabled(doc.error.is_none() && path.trim().to_ascii_lowercase().ends_with(".wav"),
            Button::new(t("Queue freeze"))).clicked() {
            request = Some(json!({"op":"freeze_track","revision":revision,"track":track.id,"path":path.trim()}));
        }
        ui.small_button(t("Cancel")).clicked()
    }).inner;
    ui.data_mut(|data| {
        if close || request.is_some() {
            data.remove::<String>(id);
        } else {
            data.insert_temp(id, path);
        }
    });
    request
}
