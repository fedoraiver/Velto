//! Edit a local draft. Only explicit clicks request discovery or a stream.
pub(crate) mod console;
use crate::tr;
use egui::{Button, ComboBox, DragValue, Ui};
use serde_json::{Value, json};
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
    json!({"op":"set_audio_input","input":settings.input,"track":track,"armed":true,"monitor":monitor})
}

fn endpoint(
    ui: &mut Ui,
    zh: bool,
    list: &[Endpoint],
    input: bool,
    id: &mut Option<String>,
    route: &mut Vec<u16>,
) {
    let t = |key: &str| tr(zh, key);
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
        let old = id.clone();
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
        if *id != old {
            route.clear();
        }
    });
    if input && id.is_none() {
        return;
    }
    let target = list
        .iter()
        .find(|item| id.as_ref().map_or(item.is_default, |v| *v == item.id));
    let max = target
        .and_then(|e| e.formats.iter().map(|f| f.channels).max())
        .unwrap_or(u16::MAX);
    ui.horizontal_wrapped(|ui| {
        ui.label(t("Channel routing"));
        for (mode, label) in [(0, "Automatic"), (1, "Mono"), (2, "Stereo")] {
            if ui
                .add_enabled(
                    mode <= usize::from(max),
                    Button::selectable(route.len() == mode, t(label)),
                )
                .clicked()
                && mode != route.len()
            {
                *route = (1..=mode as u16).collect();
            }
        }
        for channel in route {
            ui.add(
                DragValue::new(channel)
                    .range(1..=max)
                    .clamp_existing_to_range(false),
            );
        }
    });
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
        ui.push_id("output", |ui| {
            endpoint(
                ui,
                zh,
                self.list.as_ref().map_or(&[], |l| l.outputs.as_slice()),
                false,
                &mut draft.output,
                &mut draft.output_channels,
            )
        });
        ui.push_id("input", |ui| {
            endpoint(
                ui,
                zh,
                self.list.as_ref().map_or(&[], |l| l.inputs.as_slice()),
                true,
                &mut draft.input,
                &mut draft.input_channels,
            )
        });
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
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(*draft != state.settings, Button::new(t("Apply devices")))
                .clicked()
            {
                request = Some(json!({"op":"configure_audio","settings":draft}));
            }
            if ui.button(t("Revert")).clicked() {
                *draft = state.settings.clone();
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
