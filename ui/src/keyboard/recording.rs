//! The record controls and keys share the keyboard queue, clock and socket.
use super::{Keyboard, Output, Ui, Value, json, tr};
use std::time::{Duration, Instant};
use velto_protocol::{Document, Status, live::Overlap};

#[derive(Default)]
pub(super) struct Controls {
    active: Option<Active>,
    saved: Option<(Instant, u64, u64)>,
    port: Option<String>,
    count_in: u8,
    follow: bool,
}

struct Active {
    project_id: String,
    external: bool,
    epoch: u64,
    started: Instant,
    revision: u64,
    label: String,
    id: Option<u64>,
    polled: Instant,
    remaining: u8,
    waiting: bool,
    ready: bool,
    error: Option<String>,
}

impl Controls {
    pub(super) fn reconcile(&mut self, epoch: u64) {
        if self.active.as_ref().is_some_and(|a| a.epoch != epoch) {
            self.active = None;
        }
    }

    pub(super) fn stamp(&self, epoch: u64, queued: Instant, message: &mut Value) {
        if let Some(active) = &self.active
            && active.epoch == epoch
            && !active.external
            && !self.follow
            && message["action"] != "cancel"
            && message["action"] != "status"
        {
            message["time_us"] = json!(queued.duration_since(active.started).as_micros() as u64);
        }
    }

    pub(super) fn receive(&mut self, queued: Instant, result: Value) {
        // An outstanding status request may belong to the previous take on
        // this same connection, before the new start has returned its ID.
        if self
            .active
            .as_ref()
            .is_some_and(|active| queued < active.started)
        {
            return;
        }
        if result["active"] == true
            && let Some(active) = &mut self.active
            && active.id.is_none_or(|id| result["take_id"] == id)
        {
            active.id = result["take_id"].as_u64();
            active.remaining = result["count_in_remaining"].as_u64().unwrap_or(0) as u8;
            active.waiting = result["waiting"] == true;
            active.ready = result["ready"] == true;
            active.error = result["error"].as_str().map(str::to_owned);
        } else if result["active"] == false {
            self.active = None;
        }
        if let Some(n) = result["recorded"].as_u64() {
            self.saved = Some((Instant::now(), n, result["controls"].as_u64().unwrap_or(0)));
        }
    }
}

impl Output {
    fn start_take(
        &mut self,
        project_id: &str,
        revision: u64,
        label: String,
        beat: f64,
        targets: Vec<Value>,
        overlap: Overlap,
    ) {
        let epoch = self.epoch();
        let port = self.recording.port.take();
        self.recording.saved = None;
        self.recording.active = Some(Active {
            project_id: project_id.to_owned(),
            external: port.is_some(),
            epoch,
            started: Instant::now(),
            revision,
            label,
            id: None,
            polled: Instant::now(),
            remaining: self.recording.count_in,
            waiting: false,
            ready: false,
            error: None,
        });
        let mut request = json!({"op":"midi_recording","action":"start",
            "project_id":project_id,"revision":revision,"targets":targets,"overlap":overlap,
            "count_in_beats":self.recording.count_in});
        if self.recording.follow {
            request["follow_transport"] = json!(true);
        } else {
            request["beat"] = json!(beat);
        }
        if let Some(port) = port {
            request["input_port"] = json!(port);
        }
        if !self.send(epoch, request) {
            self.recording.active = None;
        }
    }

    fn end_take(&mut self, cancel: bool) {
        let Some(active) = &self.recording.active else {
            return;
        };
        let Some(id) = active.id else { return };
        let message = if cancel {
            json!({"op":"midi_recording","action":"cancel","take_id":id})
        } else {
            json!({"op":"midi_recording","action":"stop","take_id":id,
                "project_id":active.project_id,"revision":active.revision})
        };
        self.send(active.epoch, message);
        self.recording.active = None;
    }
}

impl Keyboard {
    pub(crate) fn recording_ui(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        status: &Status,
        ports: &crate::midi_ports::Ports,
        zh: bool,
    ) {
        let Some(out) = &mut self.sender.output else {
            return;
        };
        if let Some(active) = &mut out.recording.active {
            if active.revision != doc.revision
                || doc
                    .project
                    .as_ref()
                    .is_none_or(|p| p.id != active.project_id)
            {
                out.abort();
                out.recording.active = None;
                out.error = Some(tr(zh, "Project changed. MIDI take discarded."));
                return;
            }
            let label = if active.error.is_some() {
                tr(zh, "MIDI take failed")
            } else if active.ready {
                tr(zh, "MIDI take ready")
            } else if active.waiting {
                tr(zh, "Waiting for playback")
            } else if active.remaining > 0 {
                format!("{} · {}", tr(zh, "Count-in"), active.remaining)
            } else {
                tr(zh, "Recording MIDI")
            };
            ui.colored_label(ui.visuals().error_fg_color, label)
                .on_hover_text(active.error.as_ref().unwrap_or(&active.label));
            let ready = active.id.is_some();
            let save = ready && active.error.is_none() && (active.ready || active.remaining == 0);
            if ready
                && !active.ready
                && active.error.is_none()
                && active.polled.elapsed() >= Duration::from_millis(100)
            {
                active.polled = Instant::now();
                let epoch = active.epoch;
                out.send(epoch, json!({"op":"midi_recording","action":"status"}));
            }
            if ui
                .add_enabled(save, egui::Button::new(tr(zh, "Stop and save")).small())
                .clicked()
            {
                out.end_take(false);
            }
            if ui
                .add_enabled(ready, egui::Button::new(tr(zh, "Cancel")).small())
                .clicked()
            {
                out.end_take(true);
            }
            return;
        }
        ui.menu_button(tr(zh, "Record MIDI"), |ui| {
            let Some((track, clip)) =
                crate::arrangement::selected(doc, status).filter(|_| doc.error.is_none())
            else {
                ui.label(tr(zh, "Select a clip to record MIDI."));
                return;
            };
            crate::audio_recording::count_in_control(ui, &mut out.recording.count_in, zh);
            ui.checkbox(
                &mut out.recording.follow,
                tr(zh, "Follow playback and loops"),
            );
            let beat = if (clip.start..clip.start + clip.length).contains(&status.beat) {
                status.beat
            } else if out.recording.follow {
                ui.label(tr(zh, "Move the playhead inside the selected clip."));
                return;
            } else {
                clip.start
            };
            let label = format!(
                "{} / {} · {} {beat:.3}",
                track.name,
                clip.id,
                tr(zh, "Beat")
            );
            ui.strong(&label);
            ui.label(tr(zh, "Record notes, CC, pitch bend and channel pressure."));
            if ports.recording_inputs().next().is_some() || out.recording.port.is_some() {
                ui.radio_value(
                    &mut out.recording.port,
                    None,
                    tr(zh, "Keyboard on this connection"),
                );
                for (id, name) in ports.recording_inputs() {
                    ui.radio_value(&mut out.recording.port, Some(id.to_owned()), name);
                }
            }
            ui.small(tr(
                zh,
                if out.recording.port.is_some() {
                    "The input is recorded on every armed track before routing."
                } else {
                    "Only messages routed to armed tracks are saved."
                },
            ));
            let mut targets = vec![json!({"track":track.id,"clip_uid":clip.uid})];
            if let Some(project) = &doc.project
                && project.tracks.len() > 1
            {
                ui.small(tr(zh, "Arm more tracks"));
                egui::ScrollArea::vertical()
                    .max_height(180.)
                    .show(ui, |ui| {
                        for other in &project.tracks {
                            if other.id == track.id {
                                continue;
                            }
                            let id =
                                egui::Id::new(("recording", doc.revision, &clip.uid, &other.id));
                            let mut choice = ui.data(|d| d.get_temp::<String>(id));
                            for c in &other.clips {
                                if (c.start..c.start + c.length).contains(&beat) {
                                    let mut checked = choice.as_ref() == Some(&c.uid);
                                    if ui
                                        .checkbox(
                                            &mut checked,
                                            format!("{} / {}", other.name, c.id),
                                        )
                                        .changed()
                                    {
                                        choice = checked.then(|| c.uid.clone());
                                        ui.data_mut(|d| {
                                            d.remove::<String>(id);
                                            if let Some(uid) = &choice {
                                                d.insert_temp(id, uid.clone());
                                            }
                                        });
                                    }
                                }
                            }
                            if let Some(uid) = choice
                                && other.clips.iter().any(|c| {
                                    c.uid == uid && (c.start..c.start + c.length).contains(&beat)
                                })
                            {
                                targets.push(json!({"track":other.id,"clip_uid":uid}));
                            }
                        }
                    });
            }
            ui.separator();
            for (mode, title) in [
                (Overlap::Merge, "Start and keep existing notes"),
                (Overlap::Replace, "Start and replace same-pitch overlaps"),
            ] {
                if ui.button(tr(zh, title)).clicked() {
                    if let Some(project) = &doc.project {
                        out.start_take(&project.id, doc.revision, label, beat, targets, mode);
                    }
                    ui.close();
                    break;
                }
            }
        });
        if let Some((when, count, controls)) = out.recording.saved
            && when.elapsed() < Duration::from_secs(3)
        {
            ui.label(format!("{} {count}", tr(zh, "Notes recorded")));
            ui.label(format!("{} {controls}", tr(zh, "Controls recorded")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard::{Midi, MidiAction, Sender};

    #[test]
    fn clock_metadata_follow_requests_omit_client_timestamps_and_show_status() {
        let (mut out, rx) = Output::recorder(4);
        out.recording.count_in = 3;
        out.recording.follow = true;
        out.start_take(
            "p",
            7,
            "Keys".into(),
            1.,
            vec![json!({"track":"keys","clip_uid":"keys:first"})],
            Overlap::Merge,
        );
        let (_, queued, request) = rx.recv().unwrap();
        out.recording.receive(
            queued - Duration::from_secs(1),
            json!({"active":true,"take_id":10}),
        );
        assert!(out.recording.active.as_ref().unwrap().id.is_none());
        assert_eq!(request["count_in_beats"], 3);
        assert_eq!(request["follow_transport"], true);
        assert!(request.get("beat").is_none() && request.get("time_us").is_none());
        out.recording.receive(
            Instant::now(),
            json!({"active":true,"take_id":17,"waiting":true,"count_in_remaining":3}),
        );
        assert!(out.recording.active.as_ref().unwrap().waiting);
        out.recording.receive(
            Instant::now(),
            json!({"active":true,"take_id":17,"waiting":false,"count_in_remaining":1}),
        );
        assert_eq!(out.recording.active.as_ref().unwrap().remaining, 1);
        out.end_take(true);
        assert_eq!(
            rx.recv().unwrap().2,
            json!({"op":"midi_recording","action":"cancel","take_id":17})
        );
        assert!(out.recording.active.is_none());
    }

    #[test]
    fn record_controls_keys_and_focus_loss_share_one_timestamped_queue() {
        let (mut out, rx) = Output::recorder(12);
        let targets = vec![json!({"track":"keys","clip_uid":"keys:first"})];
        out.start_take(
            "take_id",
            12,
            "Keys".into(),
            3.,
            targets.clone(),
            Overlap::Merge,
        );
        let (epoch, queued, start) = rx.recv().unwrap();
        let origin = out.recording.active.as_ref().unwrap().started;
        assert_eq!(start["targets"], json!(targets));
        assert_eq!(start["revision"], 12);
        assert_eq!(start["project_id"], "take_id");
        assert_eq!(start["overlap"], "merge");
        assert_eq!(start["action"], "start");
        let mut synthetic = json!({"action":"note_on"});
        out.recording.stamp(
            epoch,
            queued + Duration::from_micros(125_000),
            &mut synthetic,
        );
        assert_eq!(
            synthetic["time_us"],
            start["time_us"].as_u64().unwrap() + 125_000
        );
        out.recording
            .receive(Instant::now(), json!({"active":true,"take_id":37}));
        let mut sender = Sender {
            output: Some(out),
            serial: 0,
        };
        sender
            .start(
                "main",
                &Midi::default(),
                MidiAction::NoteOn,
                &json!({"note":60}),
            )
            .unwrap();
        sender.panic("main");
        sender.output.as_mut().unwrap().end_take(false);
        for action in ["note_on", "panic", "stop"] {
            let (packet_epoch, sent, message) = rx.recv().unwrap();
            assert_eq!(packet_epoch, epoch);
            assert_eq!(message["action"], action);
            assert_eq!(
                message["time_us"],
                sent.duration_since(origin).as_micros() as u64
            );
            if action == "stop" {
                assert_eq!(message["take_id"], 37);
                assert_eq!(message["project_id"], "take_id");
                assert_eq!(message["revision"], 12);
            }
        }
        sender.panic("main");
        assert!(rx.recv().unwrap().2.get("time_us").is_none());
    }

    #[test]
    fn selecting_an_input_uses_its_clock_for_only_one_take() {
        let (mut out, rx) = Output::recorder(8);
        let targets = vec![json!({"track":"keys","clip_uid":"keys:first"})];
        out.recording.port = Some("midi:in:approved".into());
        out.start_take("p", 7, "Keys".into(), 0., targets.clone(), Overlap::Merge);
        let start = rx.recv().unwrap().2;
        assert_eq!(start["input_port"], "midi:in:approved");
        assert!(start.get("time_us").is_none());
        out.recording
            .receive(Instant::now(), json!({"active":true,"take_id":23}));
        out.end_take(false);
        let stop = rx.recv().unwrap().2;
        assert_eq!(stop["take_id"], 23);
        assert!(stop.get("time_us").is_none());
        out.start_take("p", 7, "Keys".into(), 0., targets, Overlap::Merge);
        let next = rx.recv().unwrap().2;
        assert!(next.get("input_port").is_none());
        assert!(next["time_us"].is_u64());
    }

    #[test]
    fn cancel_and_epoch_change_never_rearm() {
        let (mut out, rx) = Output::recorder(8);
        for cancel in [true, false] {
            out.start_take(
                "p",
                7,
                "Keys".into(),
                0.,
                vec![json!({"track":"keys","clip_uid":"keys:first"})],
                Overlap::Replace,
            );
            assert_eq!(rx.recv().unwrap().2["overlap"], "replace");
            out.recording
                .receive(Instant::now(), json!({"active":true,"take_id":88}));
            if cancel {
                out.end_take(true);
                assert_eq!(
                    rx.recv().unwrap().2,
                    json!({"op":"midi_recording","action":"cancel","take_id":88})
                );
            } else {
                out.abort();
                out.poll();
            }
            assert!(out.recording.active.is_none());
        }
    }
}
