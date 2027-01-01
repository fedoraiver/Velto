//! The status bar and configurable actions build the same direct requests.
//! No event, timestamp or device history is sent to the desktop.
use crate::tr;
use egui::{Button, Popup, PopupCloseBehavior, Ui};
use serde_json::{Value, json};
use velto_protocol::{
    Document, Status as Transport,
    retrospective::{Action, Settings, Status},
};

pub(crate) fn request(
    action: Action,
    doc: &Document,
    state: &Transport,
    status: &Status,
) -> Option<Value> {
    let mut command = json!({"op":"retrospective_midi","action":action});
    match action {
        Action::Status => return Some(command),
        Action::Clear => return status.can_clear.then_some(command),
        Action::Recover if !status.can_recover => return None,
        Action::Prepend if !status.can_prepend => return None,
        _ => {}
    }
    if doc.error.is_some() || !status.settings.enabled {
        return None;
    }
    let project = doc.project.as_ref()?;
    let track = project
        .tracks
        .iter()
        .find(|t| Some(&t.id) == state.track.as_ref())?;
    command["project_id"] = json!(project.id);
    command["revision"] = json!(doc.revision);
    command["track"] = json!(track.id);
    if action == Action::Prepend {
        let clip = track
            .clips
            .iter()
            .find(|c| Some(&c.id) == state.clip.as_ref() && c.media.is_none())?;
        command["clip_uid"] = json!(clip.uid);
    }
    Some(command)
}

#[derive(Default)]
pub(crate) struct Controls {
    menu: Editor,
    page: Editor,
}

#[derive(Default)]
struct Editor {
    draft: Option<(Settings, Settings)>,
    confirm: Option<Confirm>,
}

#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    Disable,
    Clear,
}

impl Controls {
    pub(crate) fn bar(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        state: &Transport,
        status: &Status,
        zh: bool,
    ) -> Option<Value> {
        let t = |key| tr(zh, key);
        let mut command = None;
        let label = if !status.settings.enabled {
            "MIDI recall off"
        } else if status.can_recover {
            "MIDI ready"
        } else {
            "MIDI recall on"
        };
        let button = ui.small_button(format!("{} ▾", t(label)));
        let menu = Popup::menu(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_max_width(320.);
                if let Some(value) = self.menu.draw(ui, status, zh) {
                    command = Some(value);
                    ui.close();
                }
            });
        if menu.is_none() {
            self.menu = Editor::default();
        }
        button.on_hover_text(t("Retrospective MIDI settings and memory"));
        if status.settings.enabled {
            let (action, label, hint) = if status.can_prepend {
                (
                    Action::Prepend,
                    "Prepend previous performance",
                    "Select the recovered clip to extend it. The original pause is preserved.",
                )
            } else {
                (
                    Action::Recover,
                    "Recover MIDI",
                    "Recover the latest performance on the selected track. Stopped input starts at the playhead. Playing input keeps its original beats.",
                )
            };
            let next = request(action, doc, state, status);
            if ui
                .add_enabled(next.is_some(), Button::new(t(label)).small())
                .on_hover_text(t(hint))
                .on_disabled_hover_text(t(hint))
                .clicked()
            {
                command = next;
            }
        }
        command
    }

    pub(crate) fn settings(&mut self, ui: &mut Ui, status: &Status, zh: bool) -> Option<Value> {
        self.page.draw(ui, status, zh)
    }
}

fn save(settings: Settings) -> Value {
    json!({"op":"set_retrospective_midi","settings":settings})
}

impl Editor {
    fn draw(&mut self, ui: &mut Ui, status: &Status, zh: bool) -> Option<Value> {
        let current = status.settings;
        if self.draft.is_none_or(|(original, _)| original != current) {
            self.draft = Some((current, current));
            self.confirm = None;
        }
        let t = |key| tr(zh, key);
        ui.strong(t("Retrospective MIDI"));
        ui.weak(t("Only authorized MIDI performances stay in memory. Closing the project clears the buffer."));
        if let Some(confirm) = self.confirm {
            let label = if confirm == Confirm::Disable {
                "Disable and clear"
            } else {
                "Confirm clear"
            };
            ui.label(t(
                "Unrecovered input will be lost. Clips already in the arrangement will stay.",
            ));
            let mut command = None;
            ui.horizontal(|ui| {
                if ui.button(t(label)).clicked() {
                    command = match confirm {
                        Confirm::Disable => Some(save(self.draft.unwrap().1)),
                        Confirm::Clear => Some(json!({"op":"retrospective_midi","action":"clear"})),
                    };
                    *self = Self::default();
                } else if ui.button(t("Cancel")).clicked() {
                    self.confirm = None;
                }
            });
            return command;
        }
        let mut next = self.draft.unwrap().1;
        ui.checkbox(&mut next.enabled, t("Enable retrospective MIDI"));
        ui.add_enabled_ui(next.enabled, |ui| {
            ui.horizontal(|ui| {
                ui.label(t("Buffer (minutes)"));
                ui.add(egui::DragValue::new(&mut next.buffer_minutes).range(1..=60));
            });
            ui.horizontal(|ui| {
                ui.label(t("Pause (seconds)"));
                ui.add(egui::Slider::new(&mut next.pause_seconds, 1..=12));
            });
            ui.weak(t("The pause starts when all keys and sustain pedals are up. Recover immediately, even before the pause ends."));
        });
        if next.buffer_minutes < current.buffer_minutes && next.enabled {
            ui.label(t("Shortening the buffer discards older input."));
        }
        self.draft = Some((current, next));
        let mut command = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(next != current, Button::new(t("Apply")))
                .clicked()
            {
                if current.enabled && !next.enabled {
                    self.confirm = Some(Confirm::Disable);
                } else {
                    command = Some(save(next));
                    *self = Self::default();
                }
            }
            if ui
                .add_enabled(next != current, Button::new(t("Cancel")))
                .clicked()
            {
                *self = Self::default();
            }
            if ui
                .add_enabled(status.can_clear, Button::new(t("Clear MIDI buffer…")))
                .clicked()
            {
                self.confirm = Some(Confirm::Clear);
            }
        });
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retrospective_local_actions_are_configurable() {
        use crate::actions::{Action as Local, CATALOG, resolve};
        for (action, id) in [
            (Local::RecoverMidi, "velto.recover_midi"),
            (Local::PrependMidi, "velto.prepend_midi"),
        ] {
            assert_eq!(resolve(id), Some(action));
            assert_eq!(action.id(), id);
            assert_eq!(
                CATALOG
                    .iter()
                    .filter(|(_, _, command)| *command == id)
                    .count(),
                1
            );
        }
        assert!(resolve("velto.retrospective_midi").is_none());
        assert!(resolve("velto.set_retrospective_midi").is_none());
    }

    #[test]
    fn retrospective_actions_send_selected_identity_and_no_input_data() {
        let mut doc = Document {
            revision: 83,
            error: None,
            source: String::new(),
            file: "project.velto".into(),
            project: Some(
                serde_json::from_value(json!({
                    "id":"p_example","id_persisted":true,"title":"Test","tempo":120,
                    "meter":[4,4],"bars":4,"sections":[],"tracks":[]
                }))
                .unwrap(),
            ),
        };
        let mut state = Transport::default();
        let mut status = Status {
            can_recover: true,
            ..Default::default()
        };
        assert!(request(Action::Recover, &doc, &state, &status).is_none());
        let project = doc.project.as_mut().unwrap();
        project.tracks.push(
            serde_json::from_value(json!({
                "id":"keys","name":"Keys","color":[1,2,3],"sound":"sine","gain_db":0,"pan":0,
                "mute":false,"solo":false,"output":null,"line":1,
                "clips":[{"uid":"old:unique","id":"local","line":2,"pattern":"p","pattern_line":3,
                    "start":1,"length":2,"notes":[]}]
            }))
            .unwrap(),
        );
        state.track = Some("keys".into());
        let mut expected = json!({"op":"retrospective_midi","action":"recover","project_id":"p_example","revision":83,"track":"keys"});
        assert_eq!(
            request(Action::Recover, &doc, &state, &status),
            Some(expected.clone())
        );
        status.can_prepend = true;
        status.can_recover = false;
        assert!(request(Action::Prepend, &doc, &state, &status).is_none());
        state.clip = Some("local".into());
        expected["action"] = json!("prepend");
        expected["clip_uid"] = json!("old:unique");
        assert_eq!(
            request(Action::Prepend, &doc, &state, &status),
            Some(expected)
        );
        doc.error = Some("Invalid text".into());
        assert!(request(Action::Prepend, &doc, &state, &status).is_none());
        assert_eq!(
            save(status.settings),
            json!({"op":"set_retrospective_midi",
            "settings":{"enabled":true,"buffer_minutes":10,"pause_seconds":5}})
        );
    }
}
