//! Session-only control surface setup in Settings > MIDI ports and Learn.
use crate::{midi_ports::name, tr};
use egui::{Button, ComboBox, Context, Id, Ui};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};
use velto_protocol::{
    Project,
    midi_ports::{Direction, MidiConsole, MidiPort, MidiPorts},
};

#[cfg(test)]
mod tests;

type Preview = Arc<BTreeMap<String, i32>>;

// These values belong to a live touch, never to preferences or project text.
// The ordinary mixer and track headers read the same transient gain.
pub(crate) fn sync(ctx: &Context, console: Option<&MidiConsole>) {
    let key = Id::new("midi_console_preview");
    ctx.data_mut(|data| {
        if let Some(c) = console.filter(|c| c.connected && !c.preview.is_empty()) {
            data.insert_temp(key, Arc::new(c.preview.clone()));
        } else {
            data.remove::<Preview>(key);
        }
    });
}

pub(crate) fn preview(ctx: &Context, address: &str) -> Option<f64> {
    let track = address.strip_prefix("track:")?.strip_suffix(":gain")?;
    let values = ctx.data(|data| data.get_temp::<Preview>(Id::new("midi_console_preview")))?;
    Some(f64::from(*values.get(track)?) / 1000.)
}

#[derive(Clone, Default)]
struct Pair {
    input: String,
    output: String,
}

fn endpoint<'a>(ports: &'a MidiPorts, id: &str, direction: Direction) -> Option<&'a MidiPort> {
    ports
        .ports
        .iter()
        .find(|p| p.id == id && p.direction == direction && !p.connected)
}

fn choose(ui: &mut Ui, ports: &MidiPorts, direction: Direction, id: &mut String, zh: bool) {
    let label = match direction {
        Direction::Input => "Console input",
        Direction::Output => "Feedback output",
    };
    let current = endpoint(ports, id, direction);
    if current.is_none() {
        id.clear();
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(tr(zh, label));
        ComboBox::from_id_salt(label)
            .width(210.)
            .selected_text(current.map_or_else(|| tr(zh, "Choose a port…"), name))
            .show_ui(ui, |ui| {
                ui.selectable_value(id, String::new(), tr(zh, "Choose a port…"));
                for port in ports.ports.iter().filter(|p| p.direction == direction) {
                    ui.add_enabled_ui(!port.connected, |ui| {
                        ui.selectable_value(id, port.id.clone(), name(port))
                            .on_hover_text(&port.id);
                    });
                }
            });
    });
}

fn request(action: &str, input: &str, output: &str, protocol: &str) -> Value {
    json!({"op":"midi_console", "action":action, "protocol":protocol,
        "input":input, "output":output})
}

fn setup(ui: &mut Ui, ports: &MidiPorts, zh: bool) -> Option<Value> {
    let key = ui.id().with("midi_console_pair");
    let mut pair = ui
        .data(|data| data.get_temp::<Pair>(key))
        .unwrap_or_default();
    choose(ui, ports, Direction::Input, &mut pair.input, zh);
    choose(ui, ports, Direction::Output, &mut pair.output, zh);
    ui.weak(tr(
        zh,
        "Use two dedicated ports. Confirming may move motor faders. This connection lasts for this session only.",
    ));
    let ready = !pair.input.is_empty() && !pair.output.is_empty();
    let confirm = ui
        .add_enabled(ready, Button::new(tr(zh, "Confirm console connection")))
        .clicked();
    if confirm {
        ui.data_mut(|data| data.remove::<Pair>(key));
        Some(request(
            "connect",
            &pair.input,
            &pair.output,
            "mackie_control",
        ))
    } else {
        ui.data_mut(|data| data.insert_temp(key, pair));
        None
    }
}

fn active(ui: &mut Ui, console: &MidiConsole, project: Option<&Project>, zh: bool) {
    if let Some(project) = project {
        let tracks = project.tracks.iter().skip(console.bank).take(8);
        let count = tracks.clone().count();
        if count == 0 {
            ui.weak(tr(zh, "No tracks in this bank."));
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "{} {}–{}",
                    tr(zh, "Console tracks"),
                    console.bank + 1,
                    console.bank + count
                ));
                for (i, track) in tracks.enumerate() {
                    let label = format!("{} · {}", i + 1, track.name);
                    if console.touched.contains(&(i as u8 + 1)) {
                        ui.strong(format!("{label} · {}", tr(zh, "Touched")))
                    } else {
                        ui.label(label)
                    }
                    .on_hover_text(&track.id);
                }
            });
        }
    }
    ui.weak(tr(
        zh,
        "Use Bank on the console to page through tracks. Touch pauses the motor. Release to apply the gain.",
    ));
}

pub(crate) fn draw(
    ui: &mut Ui,
    ports: &MidiPorts,
    project: Option<&Project>,
    zh: bool,
) -> Option<Value> {
    if !ports.enabled {
        return None;
    }
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.strong(tr(zh, "MIDI console"));
        ui.label("Mackie Control");
        if let Some(console) = &ports.console {
            if console.connected {
                ui.label(tr(zh, "Two-way feedback active"));
            } else {
                ui.colored_label(ui.visuals().warn_fg_color, tr(zh, "Console disconnected"));
            }
        }
    });
    let Some(console) = &ports.console else {
        return setup(ui, ports, zh);
    };
    let input = endpoint(ports, &console.input, Direction::Input);
    let output = endpoint(ports, &console.output, Direction::Output);
    for (label, port, id) in [
        ("Console input", input, &console.input),
        ("Feedback output", output, &console.output),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(zh, label));
            ui.strong(port.map_or_else(|| id.clone(), name))
                .on_hover_text(id);
        });
    }
    if console.connected {
        active(ui, console, project, zh);
    } else {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            tr(
                zh,
                "Both ports have stopped. Check the connection and confirm again, or release the pair to choose other ports.",
            ),
        );
        if let Some(error) = &console.error {
            ui.weak(tr(zh, error));
        }
        if ui
            .add_enabled(
                input.is_some() && output.is_some(),
                Button::new(tr(zh, "Reconnect console")),
            )
            .clicked()
        {
            return Some(request(
                "connect",
                &console.input,
                &console.output,
                &console.protocol,
            ));
        }
    }
    ui.button(tr(
        zh,
        if console.connected {
            "Disconnect console"
        } else {
            "Release console ports"
        },
    ))
    .clicked()
    .then(|| {
        request(
            "disconnect",
            &console.input,
            &console.output,
            &console.protocol,
        )
    })
}
