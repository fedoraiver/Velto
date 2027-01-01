//! Edit a local draft. Only explicit clicks request discovery or a stream.
pub(crate) mod console;
use crate::tr;
use egui::{Button, ComboBox, DragValue, Ui};
use serde_json::{Value, json};
mod channels;
#[cfg(test)]
mod tests;
use velto_protocol::{
    Project, Status,
    devices::{AudioSettings, DeviceList, Endpoint, StreamInfo},
};

#[derive(Default)]
pub struct Editor {
    base: Option<AudioSettings>,
    draft: AudioSettings,
    list: Option<DeviceList>,
    error: Option<String>,
    track: Option<String>,
}

pub fn disarm() -> Value {
    json!({"op":"set_audio_input", "armed":false})
}

pub fn error_text(zh: bool, error: &str) -> String {
    match error {
        "Audio input disconnected. Restore the device and arm again."
        | "Audio output disconnected. Restore the device and retry."
        | "This build lacks NSMicrophoneUsageDescription. Audio input cannot open."
        | "Respond to the macOS microphone permission request, then arm the input again."
        | "Microphone access is restricted on this Mac."
        | "Allow microphone access in System Settings > Privacy & Security > Microphone, then arm the input again."
        | "Cannot verify macOS microphone access."
        | "Core Audio input device, rate or layout changed. Refresh devices and select again."
        | "Core Audio output device, rate or layout changed. Refresh devices and select again."
        | "Core Audio reported no default sample rate. Select a supported rate."
        | "The selected input channels changed. Refresh and arm again."
        | "MIDI port unavailable." => tr(zh, error),
        _ => error.to_owned(),
    }
}

pub fn disarm_label(status: &Status, zh: bool) -> String {
    tr(
        zh,
        if status.devices.recording.is_some() {
            "Disarm and discard"
        } else {
            "Disarm"
        },
    )
}

fn arm(settings: &AudioSettings, track: &str, monitor: bool) -> Value {
    json!({"op":"set_audio_input","input":settings.input,"channels":settings.input_route(),
        "track":track,"armed":true,"monitor":monitor})
}

fn endpoint(
    ui: &mut Ui,
    zh: bool,
    devices: Option<&[Endpoint]>,
    input: bool,
    draft: &mut AudioSettings,
    project: Option<&Project>,
) -> bool {
    let t = |key: &str| tr(zh, key);
    let list = devices.unwrap_or_default();
    let locked = !input && !draft.bus_outputs.is_empty();
    let (id, route) = if input {
        (&mut draft.input, &mut draft.input_channels)
    } else {
        (&mut draft.output, &mut draft.output_channels)
    };
    let fallback = t(if input { "Input off" } else { "System default" });
    let selected = id.as_ref().map_or_else(
        || fallback.clone(),
        |current| {
            list.iter()
                .find(|item| item.id == *current)
                .map_or_else(|| current.clone(), |item| item.name.clone())
        },
    );
    ui.horizontal_wrapped(|ui| {
        ui.strong(t(if input {
            "Input device"
        } else {
            "Output device"
        }));
        ui.add_enabled_ui(!locked, |ui| {
            ComboBox::from_id_salt("device")
                .width(280.)
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    ui.selectable_value(id, None, fallback);
                    for item in list {
                        let label = if item.is_default {
                            format!("{} · {}", item.name, t("System default"))
                        } else {
                            item.name.clone()
                        };
                        ui.push_id(&item.id, |ui| {
                            ui.selectable_value(id, Some(item.id.clone()), label)
                                .on_hover_text(&item.id);
                        });
                    }
                });
        })
        .response
        .on_disabled_hover_text(t(
            "Remove bus assignments before changing the output device.",
        ));
    });
    if input && id.is_none() {
        route.clear();
        return true;
    }
    let mut matches = list
        .iter()
        .filter(|item| id.as_ref().map_or(item.is_default, |v| *v == item.id));
    let target = matches.next().filter(|_| matches.next().is_none());
    let max = target
        .and_then(|e| {
            e.compatible_formats(draft.sample_rate, draft.buffer_frames)
                .map(|(f, _)| f.channels)
                .max()
        })
        .unwrap_or(0);
    let missing = devices.is_some() && target.is_none() && (id.is_some() || !route.is_empty());
    if missing {
        ui.colored_label(ui.visuals().error_fg_color, t("Unavailable"));
    }
    let label = if input { "Channel routing" } else { "Master" };
    let mut valid = channels::route(ui, zh, &t(label), route, max, true);
    if !input {
        valid &= channels::buses(ui, zh, draft, project, max);
    }
    if target.is_some() && !valid {
        ui.colored_label(
            ui.visuals().error_fg_color,
            t("These channels are unavailable at this rate or buffer size."),
        );
    }
    if let Some(item) = target {
        ui.collapsing(t("Supported formats"), |ui| {
            ui.monospace(&item.id);
            for f in &item.formats {
                let buffer = f
                    .buffer_frames
                    .map_or_else(|| t("Driver dependent"), |[lo, hi]| format!("{lo}–{hi}"));
                ui.label(format!(
                    "{} {} · {} · {}–{} Hz · {} {}",
                    f.channels,
                    t("channels"),
                    f.sample_format,
                    f.min_rate,
                    f.max_rate,
                    buffer,
                    t("frames")
                ));
            }
        });
    }
    !missing && (target.is_none() || valid)
}

fn stream(ui: &mut Ui, zh: bool, label: &str, info: &StreamInfo) {
    let t = |key: &str| tr(zh, key);
    let size = info
        .callback_frames
        .map_or_else(|| "—".into(), |v| v.to_string());
    ui.label(format!(
        "{} · {} · {} Hz · {} · {:?} / {} · {} {} · {} {}",
        t(label),
        info.name,
        info.sample_rate,
        info.sample_format,
        info.route,
        info.channels,
        t("Callback frames"),
        size,
        t("XRuns"),
        info.xruns
    ));
}

impl Editor {
    pub fn receive(&mut self, op: &str, reply: &Value) {
        if !matches!(
            op,
            "list_audio_devices" | "configure_audio" | "set_audio_input"
        ) {
            return;
        }
        self.error = reply["error"].as_str().map(str::to_owned);
        if op == "list_audio_devices" && reply["ok"] == true {
            match serde_json::from_value(reply["result"].clone()) {
                Ok(list) => self.list = Some(list),
                Err(e) => self.error = Some(e.to_string()),
            }
        }
    }

    fn sync(&mut self, settings: &AudioSettings) {
        if self.base.as_ref() != Some(settings) {
            self.draft = settings.clone();
            self.base = Some(settings.clone());
        }
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        status: &Status,
        project: Option<&Project>,
        zh: bool,
    ) -> Option<Value> {
        let t = |key: &str| tr(zh, key);
        let mut request = None;
        let state = &status.devices;
        self.sync(&state.settings);
        let draft = &mut self.draft;
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Refresh devices")).clicked() {
                request = Some(json!({"op":"list_audio_devices"}));
            }
            if self.list.is_none() {
                ui.label(t("Refresh to see available devices."));
            } else if let Some(list) = &self.list {
                ui.label(format!(
                    "{} {} · {} {}",
                    list.outputs.len(),
                    t("outputs"),
                    list.inputs.len(),
                    t("inputs")
                ));
            }
        });
        if let Some(list) = &self.list {
            for warning in &list.warnings {
                ui.colored_label(ui.visuals().warn_fg_color, warning);
            }
        }
        ui.horizontal_wrapped(|ui| {
            for (label, value, initial, max, unit) in [
                ("Sample rate", &mut draft.sample_rate, 48000, 768000, "Hz"),
                (
                    "Buffer size",
                    &mut draft.buffer_frames,
                    256,
                    65536,
                    "frames",
                ),
            ] {
                let mut custom = value.is_some();
                if ui.checkbox(&mut custom, t(label)).changed() {
                    *value = custom.then_some(initial);
                }
                if let Some(n) = value {
                    ui.add(DragValue::new(n).range(1..=max));
                    ui.label(t(unit));
                } else {
                    ui.weak(t("Automatic"));
                }
            }
        });
        let mut valid = true;
        for input in [false, true] {
            let list = self.list.as_ref().map(|list| {
                if input {
                    list.inputs.as_slice()
                } else {
                    list.outputs.as_slice()
                }
            });
            ui.push_id(if input { "input" } else { "output" }, |ui| {
                valid &= endpoint(ui, zh, list, input, draft, project);
            });
        }
        if let Err(error) = draft.validate() {
            let message = match error.as_str() {
                "Use one channel or two distinct channels numbered from 1."
                | "Specify a project, track and one or two distinct physical outputs." => {
                    t("Choose two different channels.")
                }
                _ if error.starts_with("Physical output ") => {
                    t("Each physical output can be assigned only once.")
                }
                _ => error,
            };
            ui.colored_label(ui.visuals().error_fg_color, message);
            valid = false;
        }
        if let Some(project) = project
            && draft.validate_project_outputs(project).is_err()
        {
            valid = false;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    *draft != state.settings && (valid || *draft == AudioSettings::default()),
                    Button::new(t("Apply devices")),
                )
                .clicked()
            {
                request = Some(json!({"op":"configure_audio","settings":draft}));
            }
            if ui.button(t("Revert")).clicked() {
                *draft = state.settings.clone();
                self.error = None;
            }
            if ui.button(t("Device defaults")).clicked() {
                *draft = AudioSettings::default();
            }
        });
        if *draft != state.settings {
            ui.label(t("Applying changes stops playback and disarms input."));
        }
        ui.separator();
        if let Some(info) = &state.output {
            stream(ui, zh, "Output active", info);
            for bus in &state.active_bus_outputs {
                ui.label(format!("{} · {} → {:?}", t("Bus"), bus.track, bus.channels));
            }
        } else {
            ui.weak(t("Output idle"));
        }
        if let Some(info) = &state.input {
            stream(ui, zh, "Input active", info);
        }
        if !state.recording_allowed {
            ui.weak(t("Audio recording is unavailable for this connection."));
        } else if state.input_allowed && state.owns_input && state.armed_track.is_some() {
            ui.weak(t("Use Record audio on the status bar to start a take."));
        }
        if !state.input_allowed {
            ui.label(t("Audio input is unavailable for this connection."));
        } else if let Some(track) = state.armed_track.as_deref() {
            let can_monitor =
                !state.recording_allowed || state.owns_input || state.monitoring_shared;
            if !can_monitor {
                ui.weak(t(
                    "Another client armed this input. Disarming discards any pending take.",
                ));
            }
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{} · {}", t("Input armed"), track));
                if ui.button(disarm_label(status, zh)).clicked() {
                    request = Some(disarm());
                }
                let mut monitor = state.monitoring;
                if ui
                    .add_enabled(
                        can_monitor,
                        egui::Checkbox::new(&mut monitor, t("Monitor through track")),
                    )
                    .changed()
                {
                    request = Some(arm(&state.settings, track, monitor));
                }
            });
            ui.label(t("Use headphones to avoid feedback."));
            if state.monitoring {
                ui.label(format!(
                    "{} {} · {} {}",
                    t("Dropped frames"),
                    state.monitor_drops,
                    t("Missing frames"),
                    state.monitor_misses
                ));
            }
        } else if state.settings.input.is_some() && *draft == state.settings {
            let tracks = project.map_or(&[][..], |p| p.tracks.as_slice());
            if !tracks
                .iter()
                .any(|track| self.track.as_ref() == Some(&track.id))
            {
                self.track = status
                    .track
                    .as_ref()
                    .filter(|id| tracks.iter().any(|track| &track.id == *id))
                    .cloned();
            }
            ui.horizontal_wrapped(|ui| {
                ComboBox::from_label(t("Input track"))
                    .selected_text(self.track.as_deref().unwrap_or("—"))
                    .show_ui(ui, |ui| {
                        for track in tracks {
                            ui.selectable_value(
                                &mut self.track,
                                Some(track.id.clone()),
                                format!("{} · {}", track.name, track.id),
                            );
                        }
                    });
                if let Some(track) = &self.track
                    && ui.button(t("Arm input")).clicked()
                {
                    request = Some(arm(&state.settings, track, false));
                }
            });
            ui.weak(t("Arming opens the selected input without recording."));
            ui.weak(t(
                "If input access is blocked, check your system microphone permissions.",
            ));
        } else {
            ui.weak(t("Choose an input and apply the settings to arm a track."));
            if self
                .list
                .as_ref()
                .is_some_and(|list| list.inputs.is_empty())
            {
                ui.weak(t("No audio inputs found. Check the device connection and system microphone permissions, then refresh."));
            }
        }
        for message in [&self.error, &state.input_error, &status.audio_error]
            .into_iter()
            .flatten()
        {
            ui.colored_label(ui.visuals().error_fg_color, error_text(zh, message));
        }
        request
    }
}
