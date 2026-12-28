//! The record controls and keys share the keyboard queue, clock and socket.
use super::{Keyboard, Output, Ui, Value, json, tr};
use std::time::{Duration, Instant};
use velto_protocol::{Document, Status, live::Overlap};

#[derive(Default)]
pub(super) struct Controls {
    active: Option<Active>,
    saved: Option<(Instant, u64)>,
}

struct Active {
    epoch: u64,
    started: Instant,
    project_id: String,
    revision: u64,
    label: String,
    id: Option<u64>,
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
            && message["action"] != "cancel"
        {
            message["time_us"] = json!(queued.duration_since(active.started).as_micros() as u64);
        }
    }

    pub(super) fn receive(&mut self, result: Value) {
        if result["active"] == true
            && let Some(active) = &mut self.active
        {
            active.id = result["take_id"].as_u64();
        }
        if let Some(n) = result["recorded"].as_u64() {
            self.saved = Some((Instant::now(), n));
        }
    }
}

impl Output {
    fn start_take(
        &mut self,
        doc: &Document,
        label: String,
        beat: f64,
        targets: Vec<Value>,
        overlap: Overlap,
    ) {
        let Some(project) = &doc.project else { return };
        let epoch = self.epoch();
        self.recording.saved = None;
        self.recording.active = Some(Active {
            epoch,
            started: Instant::now(),
            project_id: project.id.clone(),
            revision: doc.revision,
            label,
            id: None,
        });
        if !self.send(epoch, json!({"op":"midi_recording","action":"start",
            "project_id":project.id,"revision":doc.revision,"beat":beat,"targets":targets,"overlap":overlap}))
        {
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
    pub(crate) fn recording_ui(&mut self, ui: &mut Ui, doc: &Document, status: &Status, zh: bool) {
        let Some(out) = &mut self.sender.output else {
            return;
        };
        if let Some(active) = &out.recording.active {
            if active.revision != doc.revision {
                out.abort();
                out.recording.active = None;
                out.error = Some(tr(zh, "Project changed. MIDI take discarded."));
                return;
            }
            ui.colored_label(ui.visuals().error_fg_color, tr(zh, "Recording MIDI"))
                .on_hover_text(&active.label);
            let ready = active.id.is_some();
            if ui
                .add_enabled(ready, egui::Button::new(tr(zh, "Stop and save")).small())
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
            let beat = if (clip.start..clip.start + clip.length).contains(&status.beat) {
                status.beat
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
            ui.label(tr(zh, "Only notes routed to armed tracks are saved."));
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
                    out.start_take(doc, label, beat, targets, mode);
                    ui.close();
                    break;
                }
            }
        });
        if let Some((when, count)) = out.recording.saved
            && when.elapsed() < Duration::from_secs(3)
        {
            ui.label(format!("{} {count}", tr(zh, "Notes recorded")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyboard::{Midi, MidiAction, Sender};

    #[test]
    fn record_controls_keys_and_focus_loss_share_one_timestamped_queue() {
        let (mut out, rx) = Output::recorder(12);
        let doc = Document {
            file: "take.velto".into(),
            revision: 12,
            project: crate::arrangement::tests::document().0.project,
            source: String::new(),
            error: None,
        };
        let targets = vec![json!({"track":"keys","clip_uid":"keys:first"})];
        out.start_take(&doc, "Keys".into(), 3., targets.clone(), Overlap::Merge);
        let (epoch, queued, start) = rx.recv().unwrap();
        let origin = out.recording.active.as_ref().unwrap().started;
        assert_eq!(start["targets"], json!(targets));
        assert_eq!(start["revision"], 12);
        assert_eq!(start["project_id"], doc.project.as_ref().unwrap().id);
        assert_ne!(start["project_id"], doc.file);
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
        out.recording.receive(json!({"active":true,"take_id":37}));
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
                assert_eq!(message["project_id"], start["project_id"]);
                assert_eq!(message["revision"], 12);
            }
        }
        sender.panic("main");
        assert!(rx.recv().unwrap().2.get("time_us").is_none());
    }

    #[test]
    fn cancel_and_epoch_change_never_rearm() {
        let (mut out, rx) = Output::recorder(8);
        let doc = Document {
            file: "p".into(),
            revision: 7,
            project: crate::arrangement::tests::document().0.project,
            source: String::new(),
            error: None,
        };
        for cancel in [true, false] {
            out.start_take(
                &doc,
                "Keys".into(),
                0.,
                vec![json!({"track":"keys","clip_uid":"keys:first"})],
                Overlap::Replace,
            );
            assert_eq!(rx.recv().unwrap().2["overlap"], "replace");
            out.recording.receive(json!({"active":true,"take_id":88}));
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
