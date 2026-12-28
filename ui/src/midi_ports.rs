//! The local picker belongs to engine startup. This view has only the
//! approved session catalog and sends the same commands as other clients.
use crate::tr;
use egui::Ui;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use velto_protocol::{
    Project,
    midi_ports::{Direction, MidiPort, MidiPorts},
};

#[derive(Default)]
pub struct Ports {
    catalog: MidiPorts,
    drafts: BTreeMap<String, Vec<String>>,
}

pub(super) fn name(port: &MidiPort) -> String {
    let suffix = port
        .id
        .get(port.id.len().saturating_sub(6)..)
        .unwrap_or_default();
    format!("{} · {suffix}", port.name)
}

pub fn destinations(ui: &mut Ui, options: &[(String, String)], selected: &mut Vec<String>) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        let missing: Vec<_> = selected
            .iter()
            .filter(|id| !options.iter().any(|(choice, _)| choice == *id))
            .map(|id| (id.clone(), id.clone()))
            .collect();
        for (id, label) in options.iter().chain(&missing) {
            let mut checked = selected.contains(id);
            if ui
                .checkbox(&mut checked, label.as_str())
                .on_hover_text(id)
                .changed()
            {
                changed = true;
                if checked {
                    selected.push(id.clone());
                } else {
                    selected.retain(|target| target != id);
                }
            }
        }
    });
    changed
}

impl Ports {
    pub fn inputs(&self) -> impl Iterator<Item = &MidiPort> {
        self.catalog
            .ports
            .iter()
            .filter(|p| p.direction == Direction::Input && p.connected)
    }

    pub fn recording_inputs(&self) -> impl Iterator<Item = (&str, String)> {
        self.catalog
            .ports
            .iter()
            .filter(|p| p.connected && p.direction == Direction::Input)
            .map(|p| (p.id.as_str(), name(p)))
    }

    pub fn update(&mut self, ports: MidiPorts) {
        self.drafts.retain(|id, _| {
            let old = self.catalog.ports.iter().find(|p| &p.id == id);
            let new = ports.ports.iter().find(|p| &p.id == id);
            new.is_some() && old == new
        });
        self.catalog = ports;
    }

    pub fn choices(&self, project: Option<&Project>, zh: bool) -> Vec<(String, String)> {
        let mut options = vec![("selected_track".to_owned(), tr(zh, "Selected track"))];
        if let Some(project) = project {
            options.extend(
                project
                    .tracks
                    .iter()
                    .map(|t| (t.id.clone(), t.name.clone())),
            );
        }
        options.extend(
            self.catalog
                .ports
                .iter()
                .filter(|p| p.direction == Direction::Output && p.connected)
                .map(|p| (p.id.clone(), name(p))),
        );
        options
    }

    pub fn draw(&mut self, ui: &mut Ui, project: Option<&Project>, zh: bool) -> Option<Value> {
        let t = |key| tr(zh, key);
        if !self.catalog.enabled {
            ui.label(t(
                "MIDI ports are off. Start Velto with -MidiPorts to approve devices for this run.",
            ));
            return None;
        }
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Refresh")).clicked() {
                request = Some(json!({"op":"list_midi_ports"}));
            }
            ui.weak(t("Only locally approved ports are shown."));
        });
        if !self.catalog.create_virtual_port {
            ui.weak(t("Use virtual ports provided by the operating system or a driver. Velto cannot create them."));
        }
        if let Some(error) = &self.catalog.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
        if self.catalog.ports.is_empty() {
            ui.label(t("No approved ports available."));
        }
        let options = self.choices(project, zh);
        for direction in [Direction::Output, Direction::Input] {
            for port in self
                .catalog
                .ports
                .iter()
                .filter(|p| p.direction == direction)
            {
                ui.separator();
                ui.push_id(&port.id, |ui| {
                    let input = direction == Direction::Input;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(t(if input { "MIDI input" } else { "MIDI output" }));
                        ui.strong(name(port)).on_hover_text(&port.id);
                        if ui.small_button(t("Copy ID")).clicked() {
                            ui.ctx().copy_text(port.id.clone());
                        }
                        if port.connected {
                            ui.label(t("Connected"));
                            if ui.button(t("Disconnect")).clicked() {
                                request = Some(json!({"op":"disconnect_midi_port","port":port.id}));
                            }
                        }
                    });
                    let targets = self.drafts.entry(port.id.clone()).or_insert_with(|| port.targets.clone());
                    if input {
                        destinations(ui, &options, targets);
                        if targets.is_empty() {
                            ui.weak(t("Monitor only. Choose tracks or connected outputs to route messages."));
                        }
                    }
                    if (!port.connected || *targets != port.targets)
                        && ui.button(t(if port.connected { "Apply routes" } else { "Connect" })).clicked() {
                        let mut cmd = json!({"op":"connect_midi_port","port":port.id});
                        if input {
                            cmd["targets"] = json!(targets);
                        }
                        request = Some(cmd);
                    }
                });
            }
        }
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

    fn click(ctx: &Context, ports: &mut Ports, label: &str) -> Option<Value> {
        let mut command = None;
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 480.))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    if let Some(value) = ports.draw(ui, None, false) {
                        command = Some(value);
                    }
                },
            );
            output.textures_delta.clear();
            output
        };
        let _ = frame(vec![]);
        let output = frame(vec![]);
        // The output row is above its matching checkbox in the input row.
        let pos = output
            .shapes
            .iter()
            .rev()
            .find_map(|shape| match &shape.shape {
                Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing control {label}"));
        for pressed in [true, false] {
            let _ = frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        command
    }

    #[test]
    fn input_picker_emits_shared_commands_without_granting_access() {
        let ctx = Context::default();
        let mut ports = Ports::default();
        let mut catalog = MidiPorts {
            enabled: true,
            ports: vec![
                MidiPort {
                    id: "midi:in:a".into(),
                    name: "Keys".into(),
                    direction: Direction::Input,
                    connected: false,
                    targets: vec![],
                },
                MidiPort {
                    id: "midi:out:123456".into(),
                    name: "Cable".into(),
                    direction: Direction::Output,
                    connected: true,
                    targets: vec![],
                },
            ],
            ..Default::default()
        };
        ports.update(catalog.clone());
        assert_eq!(
            click(&ctx, &mut ports, "Refresh"),
            Some(json!({"op":"list_midi_ports"}))
        );
        assert!(click(&ctx, &mut ports, "Selected track").is_none());
        assert!(click(&ctx, &mut ports, "Cable · 123456").is_none());
        assert_eq!(
            click(&ctx, &mut ports, "Connect"),
            Some(json!({
                "op":"connect_midi_port", "port":"midi:in:a", "targets":["selected_track","midi:out:123456"]
            }))
        );
        catalog.ports[0].connected = true;
        catalog.ports[0].targets = vec!["selected_track".into(), "midi:out:123456".into()];
        ports.update(catalog);
        assert!(click(&ctx, &mut ports, "Selected track").is_none());
        assert_eq!(
            click(&ctx, &mut ports, "Apply routes"),
            Some(json!({
                "op":"connect_midi_port", "port":"midi:in:a", "targets":["midi:out:123456"]
            }))
        );
    }

    #[test]
    fn picker_offers_only_connected_outputs_and_drops_obsolete_drafts() {
        let mut ports = Ports::default();
        let mut catalog = MidiPorts {
            enabled: true,
            ..Default::default()
        };
        for (id, direction, connected) in [
            ("midi:in:1", Direction::Input, true),
            ("midi:out:2", Direction::Output, false),
            ("midi:out:3", Direction::Output, true),
        ] {
            catalog.ports.push(MidiPort {
                id: id.into(),
                name: "Cable".into(),
                direction,
                connected,
                targets: vec![],
            });
        }
        ports.update(catalog.clone());
        let choices = ports.choices(None, false);
        assert_eq!(
            choices.iter().map(|o| o.0.as_str()).collect::<Vec<_>>(),
            ["selected_track", "midi:out:3"]
        );
        ports
            .drafts
            .insert("midi:in:1".into(), vec!["midi:out:3".into()]);
        catalog.ports[0].connected = false;
        ports.update(catalog);
        assert!(ports.drafts.is_empty());
    }
}
