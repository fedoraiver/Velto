//! Show only the current connection's catalog and edit live MIDI routes.
use crate::tr;
use egui::Ui;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use velto_protocol::{
    Project,
    midi_ports::{Direction, MidiPort, MidiPorts},
};
mod discovery;
use discovery::{Discovery, performance_input, remember, saved, unique};

#[derive(Default)]
pub struct Ports {
    catalog: MidiPorts,
    drafts: BTreeMap<String, Vec<String>>,
    error: Option<String>,
    scanned: bool,
    discovery: Discovery,
}

pub(super) fn name(port: &MidiPort) -> String {
    let suffix = port
        .id
        .get(port.id.len().saturating_sub(6)..)
        .unwrap_or_default();
    format!("{} · {suffix}", port.name)
}

fn role_hint(port: &MidiPort) -> Option<&'static str> {
    let name = port.name.to_ascii_lowercase();
    if ["virtual", "loop", "through", "thru", "iac driver"]
        .iter()
        .any(|marker| name.contains(marker))
    {
        Some("Virtual port. Avoid routing messages back to the same cable.")
    } else if port.direction == Direction::Output {
        None
    } else if ["mcu", "hui", "daw", "mackie"]
        .iter()
        .any(|marker| name.contains(marker))
    {
        Some("Control surface. For notes, choose the keyboard's MIDI input.")
    } else if name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| word == "din")
    {
        Some("DIN input for an external MIDI device.")
    } else if performance_input(port) {
        Some("Keyboard input for playing notes.")
    } else {
        None
    }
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
    pub fn enabled(&self) -> bool {
        self.catalog.enabled
    }

    pub fn inputs(&self) -> impl Iterator<Item = &MidiPort> {
        self.catalog
            .ports
            .iter()
            .filter(|p| self.enabled() && p.direction == Direction::Input && p.connected)
    }

    pub fn recording_inputs(&self) -> impl Iterator<Item = (&str, String)> {
        self.inputs().map(|p| (p.id.as_str(), name(p)))
    }

    pub fn update(&mut self, ports: MidiPorts) {
        if ports.desktop != self.catalog.desktop || !ports.enabled {
            self.scanned = false;
            self.error = None;
        }
        self.discovery.update(&self.catalog, &ports);
        self.drafts.retain(|id, _| {
            let old = self.catalog.ports.iter().find(|p| &p.id == id);
            let new = ports.ports.iter().find(|p| &p.id == id);
            ports.enabled
                && old == new
                && new.is_some_and(|port| {
                    saved(&self.catalog, port).map(|row| &row.targets)
                        == saved(&ports, port).map(|row| &row.targets)
                })
        });
        self.catalog = ports;
    }

    pub fn receive(&mut self, op: &str, reply: &Value) {
        if matches!(
            op,
            "list_midi_ports" | "connect_midi_port" | "disconnect_midi_port" | "midi_console"
        ) {
            self.error = reply["error"].as_str().map(str::to_owned);
        }
        if op == "list_midi_ports" && reply["ok"] == true {
            self.scanned = true;
        }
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
                .filter(|p| self.enabled() && p.direction == Direction::Output && p.connected)
                .map(|p| (p.id.clone(), name(p))),
        );
        options
    }

    pub fn draw(&mut self, ui: &mut Ui, project: Option<&Project>, zh: bool) -> Option<Value> {
        let t = |key| tr(zh, key);
        let error = self
            .error
            .as_deref()
            .or(self.discovery.scan_error.as_deref())
            .or(self.catalog.error.as_deref());
        if let Some(error) = error {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                crate::devices::error_text(zh, error),
            );
        }
        if !self.enabled() {
            ui.label(t("MIDI ports are unavailable for this connection."));
            return None;
        }
        let mut request = None;
        if ui.button(t("Refresh")).clicked() {
            request = Some(json!({"op":"list_midi_ports"}));
        }
        if self.catalog.os_virtual_ports && !self.catalog.create_virtual_port {
            ui.weak(t("Use virtual ports provided by the operating system or a driver. Velto cannot create them."));
        }
        if self.catalog.desktop && !self.catalog.auto_connect {
            ui.weak(t("Automatic MIDI connection is paused for this session."));
        }
        if self.catalog.ports.is_empty() && error.is_none() {
            ui.label(t(if self.scanned {
                "No MIDI ports found. Check the device connection and refresh."
            } else if self.catalog.desktop && self.catalog.auto_connect {
                "Looking for MIDI ports…"
            } else {
                "Refresh to look for MIDI ports."
            }));
        }
        let options = self.choices(project, zh);
        if self
            .catalog
            .ports
            .iter()
            .any(|port| port.direction == Direction::Output)
        {
            ui.weak(t(
                "Connect an output first, then select it as a destination on an input.",
            ));
        }
        for direction in [Direction::Output, Direction::Input] {
            for port in self
                .catalog
                .ports
                .iter()
                .filter(|p| p.direction == direction)
                .filter(|p| {
                    self.catalog
                        .console
                        .as_ref()
                        .is_none_or(|c| c.input != p.id && c.output != p.id)
                })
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
                    if let Some(hint) = role_hint(port) {
                        ui.weak(t(hint));
                    }
                    let memory = saved(&self.catalog, port);
                    let targets = self.drafts.entry(port.id.clone()).or_insert_with(|| {
                        if input && !port.connected && port.targets.is_empty() {
                            memory.map_or_else(|| vec!["selected_track".into()], |row| row.targets.clone())
                        } else {
                            port.targets.clone()
                        }
                    });
                    if input {
                        if self.catalog.desktop {
                            if !unique(&self.catalog, port) {
                                ui.weak(t("Several inputs have this name. Connect by ID each time."));
                            } else if port.connected || memory.is_some() {
                                let mut reconnect = memory.is_some_and(|row| row.reconnect);
                                if ui.checkbox(&mut reconnect, t("Reconnect automatically")).changed() {
                                    let routes = memory.map_or(&port.targets, |row| &row.targets);
                                    request = Some(remember(port, routes, reconnect));
                                }
                            }
                        }
                        destinations(ui, &options, targets);
                        if targets.is_empty() {
                            ui.weak(t("Monitor only. Choose tracks or connected outputs to route messages."));
                        } else if targets.iter().any(|id| id == "selected_track") {
                            ui.weak(t("Each note follows the track selected when you press the key."));
                        }
                        if targets.iter().any(|id| !options.iter().any(|(option, _)| option == id)) {
                            ui.colored_label(ui.visuals().warn_fg_color, t("A destination is unavailable. Reconnect the output or clear the missing destination."));
                            return;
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
        crate::devices::console::draw(ui, &self.catalog, project, zh).or(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};

    fn click(ctx: &Context, ports: &mut Ports, label: &str) -> Option<Value> {
        let mut frame = |events| {
            let mut command = None;
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 480.))),
                    events,
                    ..Default::default()
                },
                |ui| command = ports.draw(ui, None, false),
            );
            output.textures_delta.clear();
            (output, command)
        };
        assert!(frame(vec![]).1.is_none());
        let (output, command) = frame(vec![]);
        assert!(command.is_none());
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
        let button = |pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        assert!(frame(button(true)).1.is_none());
        frame(button(false)).1
    }

    #[test]
    fn input_picker_emits_shared_commands_without_granting_access() {
        let ctx = Context::default();
        let mut ports = Ports::default();
        assert!(
            click(
                &ctx,
                &mut ports,
                "MIDI ports are unavailable for this connection.",
            )
            .is_none()
        );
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
        ports.update(MidiPorts {
            enabled: true,
            ..Default::default()
        });
        assert_eq!(
            click(&ctx, &mut ports, "Refresh"),
            Some(json!({"op":"list_midi_ports"}))
        );
        ports.update(catalog.clone());
        assert!(ports.inputs().next().is_none());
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
        assert_eq!(ports.inputs().next().unwrap().id, "midi:in:a");
        assert!(click(&ctx, &mut ports, "Selected track").is_none());
        assert_eq!(
            click(&ctx, &mut ports, "Apply routes"),
            Some(json!({
                "op":"connect_midi_port", "port":"midi:in:a", "targets":["midi:out:123456"]
            }))
        );
    }

    #[test]
    fn remembered_monitor_only_and_reconnect_toggle_are_explicit() {
        let ctx = Context::default();
        let mut ports = Ports::default();
        let mut catalog = MidiPorts {
            enabled: true,
            desktop: true,
            auto_connect: true,
            ports: vec![MidiPort {
                id: "midi:in:a".into(),
                name: "Keys".into(),
                direction: Direction::Input,
                connected: false,
                targets: vec![],
            }],
            remembered: vec![velto_protocol::midi_ports::RememberedInput {
                name: "Keys".into(),
                targets: vec![],
                reconnect: false,
            }],
            ..Default::default()
        };
        ports.update(catalog.clone());
        assert_eq!(
            click(&ctx, &mut ports, "Connect"),
            Some(json!({"op":"connect_midi_port","port":"midi:in:a","targets":[]}))
        );
        assert_eq!(
            click(&ctx, &mut ports, "Reconnect automatically"),
            Some(
                json!({"op":"remember_midi_input","port":"midi:in:a","targets":[],"reconnect":true})
            )
        );
        catalog.ports[0].connected = true;
        catalog.remembered[0].reconnect = true;
        ports.update(catalog);
        assert_eq!(
            click(&ctx, &mut ports, "Reconnect automatically"),
            Some(
                json!({"op":"remember_midi_input","port":"midi:in:a","targets":[],"reconnect":false})
            )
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
        ports.update(catalog.clone());
        assert!(ports.drafts.is_empty());

        catalog.enabled = false;
        catalog.ports[0].connected = true;
        ports.update(catalog);
        assert!(ports.recording_inputs().next().is_none());
        assert_eq!(ports.choices(None, false).len(), 1);
    }
}
