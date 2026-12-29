//! Freeze and thaw operate on the currently open package.
use crate::{tr, workbench::Collection};
use egui::{Button, Ui};
use serde_json::{Value, json};
use velto_protocol::{Document, Track};

#[cfg(test)]
mod tests;

pub(crate) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    track: &Track,
    zh: bool,
    collection: &Collection,
    blocked: bool,
) -> Option<Value> {
    if !collection.has_package() {
        return None;
    }
    let t = |key: &str| tr(zh, key);
    let enabled = doc.error.is_none() && !blocked;
    let (button, hint, op) = if !track.frozen_clips.is_empty() {
        ui.separator();
        ui.strong(t("Frozen track"));
        (
            Button::new(t("Thaw track")),
            "Restore the original instrument clips.",
            "thaw_track",
        )
    } else if !track.clips.is_empty() && track.clips.iter().all(|clip| clip.media.is_none()) {
        (
            Button::new(t("Freeze track")).small(),
            "Freeze track",
            "freeze_track",
        )
    } else {
        return None;
    };
    ui.add_enabled(enabled, button)
        .on_hover_text(t(hint))
        .on_disabled_hover_text(doc.error.clone().unwrap_or_else(|| {
            t("Connect to the engine and save or discard any source draft first.")
        }))
        .clicked()
        .then(|| json!({"op":op,"revision":doc.revision,"track":track.id}))
}
