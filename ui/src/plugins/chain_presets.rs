//! Inspector-local selection. Switching tracks, editing the project or
//! cancelling invalidates the review, including replies still in flight.
use super::tr;
use egui::{Button, ComboBox, Id, TextEdit, Ui};
use serde_json::{Value, json};
use velto_protocol::{
    Document, Project, Track,
    chain_presets::{ChainLoad, ChainPreview, ChainSummary, SKIP, SlotPreview},
};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Panel {
    open: bool,
    scope: Option<Id>,
    name: String,
    library: Vec<ChainSummary>,
    selected: String,
    load: Option<ChainLoad>,
    preview: Option<ChainPreview>,
    notice: Option<String>,
}

impl Panel {
    fn cancel(&mut self) {
        self.load = None;
        self.preview = None;
    }

    pub(super) fn receive(&mut self, op: &str, reply: &Value) -> bool {
        if !matches!(
            op,
            "list_chain_presets"
                | "save_chain_preset"
                | "preview_chain_preset"
                | "apply_chain_preset"
        ) {
            return false;
        }
        if reply["ok"] != true {
            self.cancel();
            let message = match reply["error"].as_str() {
                Some(
                    reason @ ("Missing or damaged chain state."
                    | "Missing, changed or corrupt chain preset. Refresh the library."
                    | "Chain preview changed. Preview the mappings again."
                    | "Choose a linear track outside a mixer network."
                    | "ARA documents cannot be used as chain state."),
                ) => reason,
                _ => "Chain request failed. Check the project and refresh the library.",
            };
            self.notice = Some(message.into());
            return true;
        }
        let result = &reply["result"];
        self.notice = None;
        match op {
            "list_chain_presets" => {
                self.library =
                    serde_json::from_value(result["presets"].clone()).unwrap_or_default();
                if !self.library.iter().any(|row| row.id == self.selected) {
                    self.selected = self
                        .library
                        .first()
                        .map(|row| row.id.clone())
                        .unwrap_or_default();
                    self.cancel();
                }
                if result["skipped"].as_u64().unwrap_or(0) > 0 {
                    self.notice = Some("Some damaged chain presets were skipped.".into());
                }
            }
            "save_chain_preset" => {
                if let Ok(preset) = serde_json::from_value::<ChainSummary>(result["preset"].clone())
                {
                    self.cancel();
                    self.selected.clone_from(&preset.id);
                    self.library.retain(|row| row.id != preset.id);
                    self.library.insert(0, preset);
                    self.notice = Some("Chain saved in the local library.".into());
                }
            }
            "preview_chain_preset" => {
                if let Some(load) = &self.load
                    && result["selection"] == json!(load)
                    && let Ok(review) = serde_json::from_value::<ChainPreview>(result.clone())
                    && review.revision == load.revision
                    && review.track == load.track
                    && review.preset == load.preset
                {
                    self.preview = Some(review);
                }
            }
            "apply_chain_preset" => {
                self.cancel();
                self.notice = Some("Chain appended. New plug-ins remain offline.".into());
            }
            _ => unreachable!(),
        }
        true
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        track: &Track,
        zh: bool,
    ) -> Option<Value> {
        let project = doc.project.as_ref()?;
        let scope = Id::new((&doc.file, &project.id, &track.id, doc.revision));
        if self.scope != Some(scope) {
            self.cancel();
            self.scope = Some(scope);
        }
        let t = |key| tr(zh, key);
        if ui
            .toggle_value(&mut self.open, t("Chain presets"))
            .changed()
        {
            self.cancel();
            self.notice = None;
            if self.open {
                return Some(json!({"op":"list_chain_presets"}));
            }
        }
        if !self.open || doc.error.is_some() {
            return None;
        }
        if let Some(message) = &self.notice {
            ui.label(t(message));
        }
        if let (Some(load), Some(review)) = (&mut self.load, &mut self.preview) {
            let (request, close) = mapping(ui, project, track, load, review, zh);
            if close {
                self.cancel();
            }
            return request;
        }
        if track.inserts.iter().any(|slot| slot.device.is_some()) {
            ui.weak(t("Save native edits with Save plug-in state first. Only committed parameters and state are included."));
            ui.add(
                TextEdit::singleline(&mut self.name)
                    .hint_text(t("Chain name"))
                    .char_limit(64),
            );
            if ui
                .add_enabled(
                    !self.name.trim().is_empty(),
                    Button::new(t("Save entire chain")),
                )
                .clicked()
            {
                self.cancel();
                return Some(json!({"op":"save_chain_preset","revision":doc.revision,
                    "track":track.id, "name":self.name.trim()}));
            }
        }
        if ui.small_button(t("Refresh chain library")).clicked() {
            self.cancel();
            return Some(json!({"op":"list_chain_presets"}));
        }
        let label =
            |row: &ChainSummary| format!("{} · {}", row.name, row.id.get(..8).unwrap_or(&row.id));
        let selected = self.library.iter().find(|row| row.id == self.selected);
        let Some(row) = selected else {
            ui.weak(t("No chain presets saved."));
            return None;
        };
        let before = self.selected.clone();
        ComboBox::from_id_salt("chain-selection")
            .width(ui.available_width())
            .truncate()
            .selected_text(label(row))
            .show_ui(ui, |ui| {
                for row in &self.library {
                    ui.selectable_value(&mut self.selected, row.id.clone(), label(row));
                }
            });
        if self.selected != before {
            self.cancel();
            return None;
        }
        ui.weak(format!(
            "{} {} · {} {} · {} {} · {} {}",
            row.slots,
            t("inserts"),
            row.states,
            t("saved states"),
            row.parameter_curves,
            t("parameter curves"),
            row.sends,
            t("sends")
        ));
        if ui.button(t("Preview chain mappings")).clicked() {
            self.notice = None;
            let load = ChainLoad {
                revision: doc.revision,
                track: track.id.clone(),
                preset: self.selected.clone(),
                mappings: Default::default(),
                allow_missing: false,
                confirmation: None,
            };
            let request = command(&load);
            self.load = Some(load);
            return Some(request);
        }
        None
    }
}

fn command(load: &ChainLoad) -> Value {
    let mut request = json!(load);
    request["op"] = if load.confirmation.is_some() {
        "apply_chain_preset"
    } else {
        "preview_chain_preset"
    }
    .into();
    request
}

fn slot(ui: &mut Ui, row: &SlotPreview, number: usize, zh: bool) {
    let t = |key| tr(zh, key);
    let Some(device) = &row.device else {
        ui.weak(format!(
            "{number}. {} · {} fr",
            row.slot, row.latency_frames
        ));
        return;
    };
    let name = row.name.as_deref().unwrap_or(&device.instance_id);
    let state = if row.state_version.is_some() {
        "Saved state"
    } else {
        "No saved state"
    };
    ui.strong(format!(
        "{number}. {name} · {}",
        device.format.key().to_uppercase()
    ))
    .on_hover_text(format!(
        "{}\n{}\n{}",
        device.class_id,
        device.fingerprint.as_deref().unwrap_or("-"),
        row.slot
    ));
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!("{} · {} fr", t(state), row.latency_frames));
        if device.bypassed {
            ui.weak(t("Bypassed"));
        }
        if row.needs_acknowledgement() {
            let reason = match row.pinned_module.as_deref() {
                _ if row.class_fingerprint.as_deref() == Some("mismatch") => "Module changed",
                Some("missing") => "Missing processor",
                Some("unpinned") => "Missing module fingerprint",
                Some("class_id_mismatch" | "format_mismatch" | "conflicting_scans") => {
                    "Module changed"
                }
                _ => "Processor not verified",
            };
            ui.colored_label(ui.visuals().warn_fg_color, t(reason));
        }
    });
}

fn mapping(
    ui: &mut Ui,
    project: &Project,
    track: &Track,
    load: &mut ChainLoad,
    review: &mut ChainPreview,
    zh: bool,
) -> (Option<Value>, bool) {
    let t = |key| tr(zh, key);
    ui.strong(format!("{} → {}", review.owner, track.name));
    ui.weak(t("Append after existing inserts. No plug-in will start."));
    for (i, row) in review.slots.iter().enumerate() {
        slot(ui, row, track.inserts.len() + i + 1, zh);
    }
    for part in &review.parts {
        ui.label(format!(
            "{} · MIDI {} · OUT {} → {}",
            part.name, part.midi_channel, part.output, part.track
        ));
    }
    if let Some(output) = &review.output {
        ui.label(format!("{} · {output}", t("Preset output")));
    }
    for (from, send) in &review.sends {
        ui.label(format!(
            "{from} · {} → {} · {} dB",
            send.tap.key(),
            send.target,
            send.gain_db
        ));
    }
    let mut changed = false;
    for (key, &required) in &review.references {
        ui.label(format!("{} · {key}", t("Map endpoint")));
        let mut picked = load.mappings.get(key).cloned().unwrap_or_default();
        let selected = match picked.as_str() {
            "" => t("Choose destination"),
            SKIP => t("Skip this route"),
            other => other.into(),
        };
        ComboBox::from_id_salt(("chain-endpoint", key))
            .width(ui.available_width())
            .truncate()
            .selected_text(selected)
            .show_ui(ui, |ui| {
                if !required {
                    ui.selectable_value(&mut picked, SKIP.into(), t("Skip this route"));
                }
                for dest in project.tracks.iter().filter(|dest| dest.id != track.id) {
                    if key.contains(':') {
                        for slot in &dest.inserts {
                            let address = format!("{}:{}", dest.id, slot.id);
                            ui.selectable_value(
                                &mut picked,
                                address.clone(),
                                format!("{} · {address}", dest.name),
                            );
                        }
                    } else {
                        ui.selectable_value(
                            &mut picked,
                            dest.id.clone(),
                            format!("{} · {}", dest.name, dest.id),
                        );
                    }
                }
            });
        if !picked.is_empty() && load.mappings.get(key) != Some(&picked) {
            load.mappings.insert(key.clone(), picked);
            changed = true;
        }
    }
    if review.slots.iter().any(SlotPreview::needs_acknowledgement) {
        changed |= ui
            .checkbox(
                &mut load.allow_missing,
                t("Keep unverified or missing plug-ins offline"),
            )
            .changed();
    }
    if changed {
        review.confirmation = None;
        review.problem = None;
        review.resolved = None;
    }
    if let Some(routes) = &review.resolved {
        ui.strong(t("Destination routing"));
        ui.label(format!(
            "{} · {} → {}",
            t("Main output"),
            track.output.as_deref().unwrap_or("@master"),
            routes.output.as_deref().unwrap_or("@master"),
        ));
        for (from, send) in &routes.sends {
            ui.label(format!(
                "{from} · {} → {} · {} dB",
                send.tap.key(),
                send.target,
                send.gain_db
            ));
        }
        if routes.sends.len() < review.sends.len() {
            ui.weak(format!(
                "{} · {}",
                t("Skipped sends"),
                review.sends.len() - routes.sends.len()
            ));
        }
    }
    if let Some(problem) = &review.problem {
        ui.colored_label(ui.visuals().warn_fg_color, t(problem));
    }
    let mut result = (None, false);
    ui.horizontal_wrapped(|ui| {
        if let Some(confirmation) = &review.confirmation {
            if ui.button(t("Apply plug-in chain")).clicked() {
                load.confirmation = Some(confirmation.clone());
                result = (Some(command(load)), true);
            }
        } else if ui
            .add_enabled(
                load.mappings.len() == review.references.len(),
                Button::new(t("Check mappings")),
            )
            .clicked()
        {
            result.0 = Some(command(load));
        }
        if ui.button(t("Cancel")).clicked() {
            result = (None, true);
        }
    });
    result
}
