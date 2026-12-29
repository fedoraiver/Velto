use super::*;
use crate::panels;
use serde_json::json;
use velto_protocol::routing::{MAX_SENDS, Tap};

fn tap_label(zh: bool, tap: &Tap) -> String {
    match tap {
        Tap::Pre => tr(zh, "Pre-fader"),
        Tap::Post => tr(zh, "Post-fader"),
        Tap::Output { .. } => format!("{} · {}", tr(zh, "Auxiliary output"), tap.key()),
    }
}

impl View<'_> {
    pub(super) fn inlet_hint(&self, ui: &mut Ui, track: Option<&Track>, mode: Mode) {
        let Some(track) = track else {
            ui.label(tr(self.zh, "Master"));
            return;
        };
        let label = if mode == Mode::Output {
            "Track input"
        } else {
            mode.label()
        };
        ui.label(format!(
            "{} · {} · {}",
            tr(self.zh, label),
            track.name,
            track.id
        ));
        if mode == Mode::Sidechain {
            let inputs = self.inputs.on(&track.id);
            if inputs.is_empty() {
                ui.weak(tr(self.zh, "No sidechain inputs"));
            }
            for inlet in inputs {
                ui.small(inlet.label(self.zh));
            }
        }
        if mode != Mode::Output
            && let Some(project) = &self.doc.project
        {
            for source in &project.tracks {
                for send in &source.sends {
                    if mode.includes(send) && send.targets(&track.id) {
                        ui.small(format!(
                            "{} · {} → {} · {} · {} dB",
                            source.id,
                            send.id,
                            send.target,
                            tap_label(self.zh, &send.tap),
                            send.gain_db
                        ));
                    }
                }
            }
        }
    }

    pub(super) fn send_menu(&mut self, response: &Response, source: &Track, mode: Mode) {
        Popup::menu(response)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .width(270.)
            .show(|ui| {
                let Some(project) = &self.doc.project else {
                    return;
                };
                ui.strong(format!("{} · {}", tr(self.zh, mode.label()), source.id));
                ScrollArea::vertical().max_height(320.).show(ui, |ui| {
                    for send in source.sends.iter().filter(|s| mode.includes(s)) {
                        ui.push_id(&send.id, |ui| {
                            ui.label(format!("{} → {}", send.id, send.target));
                            // Auxiliary taps include shared instrument returns. Only the
                            // ordinary pre/post sends are editable from the cable menu.
                            if matches!(send.tap, Tap::Output { .. }) {
                                ui.small(format!(
                                    "{} · {} dB",
                                    tap_label(self.zh, &send.tap),
                                    send.gain_db
                                ));
                                return;
                            }
                            ui.horizontal(|ui| {
                                if ui.small_button(tap_label(self.zh, &send.tap)).clicked() {
                                    let tap = if send.tap == Tap::Pre {
                                        Tap::Post
                                    } else {
                                        Tap::Pre
                                    };
                                    self.request = Some(json!({
                                        "op":"edit_routing", "revision":self.doc.revision,
                                        "track":source.id, "action":"update", "kind":"send",
                                        "id":send.id, "tap":tap
                                    }));
                                }
                                if let Some(value) = widgets::number(
                                    ui,
                                    send.gain_db.into(),
                                    -90.0..=12.,
                                    0.2,
                                    2,
                                    " dB",
                                ) {
                                    self.request = Some(panels::write_parameter(
                                        self.doc,
                                        &send.address(source),
                                        json!(value),
                                    ));
                                }
                            });
                        });
                    }
                    ui.separator();
                    ui.label(tr(self.zh, "Add send"));
                    let choices = self.choices(mode, project, source);
                    if choices.is_empty() {
                        ui.weak(tr(
                            self.zh,
                            if source.sends.len() >= MAX_SENDS {
                                "This track has no free sends."
                            } else {
                                "No available destinations"
                            },
                        ));
                    }
                    for track in project.tracks.iter().filter(|t| choices.contains(&t.id)) {
                        if mode == Mode::Sidechain {
                            if let Some(edit) = self.input_buttons(ui, source, track) {
                                self.request = Some(edit);
                            }
                        } else if ui
                            .button(format!("{} · {}", track.name, track.id))
                            .clicked()
                        {
                            self.request = mode.command(self.doc, source, &track.id);
                        }
                    }
                });
                if self.request.is_some() {
                    ui.close();
                }
            });
    }
}
