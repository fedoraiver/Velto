//! The armed input and take belong to the same persistent Remote connection.
use crate::tr;
use egui::{Button, Ui};
use serde_json::{Value, json};
use velto_protocol::{Document, Status, devices::Punch};

pub(crate) fn count_in_control(ui: &mut Ui, value: &mut u8, zh: bool) {
    ui.horizontal(|ui| {
        ui.label(tr(zh, "Count-in (beats)"));
        ui.add(egui::DragValue::new(value).range(0..=velto_protocol::MAX_COUNT_IN_BEATS));
    });
}

#[cfg(test)]
#[test]
fn menu_builds_explicit_requests_only_for_the_arming_window() {
    let doc = Document {
        file: "project.velto".into(),
        revision: 42,
        source: String::new(),
        error: None,
        project: Some(
            serde_json::from_value(json!({
            "id":"p_example","id_persisted":true,"title":"Test","tempo":120,
            "meter":[4,4],"bars":4,"sections":[],"tracks":[]}))
            .unwrap(),
        ),
    };
    let mut status = Status {
        beat: 2.,
        ..Default::default()
    };
    status.devices.armed_track = Some("keys".into());
    status.devices.settings.input = Some("selected".into());
    assert!(start(&doc, &status, None).is_none());
    status.devices.recording_allowed = true;
    assert!(start(&doc, &status, None).is_none());
    status.devices.input_allowed = true;
    assert!(start(&doc, &status, None).is_none());
    status.devices.owns_input = true;
    let range = Some(Punch { start: 4., end: 8. });
    assert_eq!(
        start(&doc, &status, range).unwrap(),
        json!({
        "op":"audio_recording","action":"start","project_id":"p_example","revision":42,
        "input":"selected","track":"keys","beat":2.,"punch":{"start":4.,"end":8.}})
    );
    status.beat = 5.;
    assert!(start(&doc, &status, range).is_none());
    assert!(start(&doc, &status, None).unwrap().get("punch").is_none());

    let ctx = egui::Context::default();
    crate::preferences::click_input(&ctx, "Record audio", |ui| {
        assert!(controls(ui, &doc, &status, false).is_none());
    });
    let mut command = None;
    crate::preferences::click_input(&ctx, "Start at playhead", |ui| {
        if let Some(request) = controls(ui, &doc, &status, false) {
            command = Some(request);
        }
    });
    assert_eq!(
        command,
        Some(
            json!({"op":"audio_recording","action":"start","project_id":"p_example","revision":42,
            "input":"selected","track":"keys","beat":5.,"count_in_beats":0})
        )
    );
}

fn start(doc: &Document, status: &Status, punch: Option<Punch>) -> Option<Value> {
    let d = &status.devices;
    let p = doc.project.as_ref()?;
    if !d.input_allowed
        || !d.owns_input
        || !d.recording_allowed
        || d.recording.is_some()
        || doc.error.is_some()
        || status.beat >= p.beats()
        || punch.is_some_and(|r| status.beat > r.start)
    {
        return None;
    }
    let mut request = json!({"op":"audio_recording","action":"start","revision":doc.revision,
        "project_id":p.id,"input":d.settings.input.as_ref()?,"track":d.armed_track.as_ref()?,"beat":status.beat});
    if let Some(range) = punch {
        request["punch"] = json!(range);
    }
    Some(request)
}

pub fn controls(ui: &mut Ui, doc: &Document, status: &Status, zh: bool) -> Option<Value> {
    let t = |key: &str| tr(zh, key);
    let d = &status.devices;
    if !d.input_allowed || !d.recording_allowed {
        return None;
    }
    if let Some(take) = &d.recording {
        let label = if take.count_in_remaining > 0 {
            "Count-in"
        } else if take.ready {
            "Take ready"
        } else if take.waiting {
            "Waiting for punch"
        } else {
            "Recording audio"
        };
        ui.colored_label(
            ui.visuals().error_fg_color,
            if take.count_in_remaining > 0 {
                format!("{} · {}", t(label), take.count_in_remaining)
            } else {
                format!("{} · {:.3}", t(label), take.beat)
            },
        )
        .on_hover_text(format!(
            "{} · {} Hz · {} {}",
            take.track,
            take.sample_rate,
            take.frames,
            t("frames")
        ));
        if d.owns_input {
            if ui
                .add_enabled(take.frames > 0, Button::new(t("Stop and save")).small())
                .clicked()
            {
                return Some(
                    json!({"op":"audio_recording","action":"stop","take_id":take.take_id,"revision":take.revision}),
                );
            }
            if ui.small_button(t("Cancel")).clicked() {
                return Some(
                    json!({"op":"audio_recording","action":"cancel","take_id":take.take_id}),
                );
            }
        }
        return None;
    }
    if !d.owns_input {
        return None;
    }
    let mut request = None;
    ui.menu_button(t("Record audio"), |ui| {
        let Some(p) = &doc.project else { return };
        let range = Punch {
            start: status.loop_start,
            end: if status.loop_end == 0. {
                p.beats()
            } else {
                status.loop_end
            },
        };
        ui.strong(format!(
            "{} · {} {:.3}",
            d.armed_track.as_deref().unwrap_or_default(),
            t("Beat"),
            status.beat
        ));
        ui.label(t(
            "Uses the input clock. Playback and seeking stay independent.",
        ));
        let key = ui.id().with("audio-count-in");
        let mut beats = ui.data(|d| d.get_temp::<u8>(key).unwrap_or_default());
        count_in_control(ui, &mut beats, zh);
        ui.data_mut(|d| d.insert_temp(key, beats));
        for (label, punch) in [
            (t("Start at playhead"), None),
            (
                format!(
                    "{} · {:.3} – {:.3}",
                    t("Punch in loop range"),
                    range.start,
                    range.end
                ),
                Some(range),
            ),
        ] {
            let mut cmd = start(doc, status, punch);
            if let Some(cmd) = &mut cmd {
                cmd["count_in_beats"] = json!(beats);
            }
            if ui.add_enabled(cmd.is_some(), Button::new(label)).clicked() {
                request = cmd;
                ui.close();
            }
        }
        ui.weak(t(
            "For punch, set the loop range and seek to or before its start.",
        ));
    });
    request
}
