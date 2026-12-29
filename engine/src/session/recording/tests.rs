use super::*;
use crate::audio::Audio;
use std::fs;

#[path = "clock_metadata.rs"]
mod clock_metadata;

const PROJECT: &str = r#"velto 1
title "Recording"
tempo 120
meter 4/4
bars 4
meter_point change 2 6/8
tempo_point ramp 2:1 60 linear

track keys "Keys"
  clip first 1:1 shared
  clip twin 3:1 shared
end
track pad "Pad"
  clip pad1 1:1 shared
end

pattern shared 2
  note 1:1 60 1 91 id untouched
  note 1:2 60 1 92 id old
  note 1:2 61 1 93 id other
end
finish
"#;

fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("take.velto");
    fs::write(&path, PROJECT).unwrap();
    let session = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(session.doc.error, None);
    (dir, session)
}

fn send(s: &mut Session, id: u64, request: Value) -> Value {
    serde_json::from_str(&s.dispatch_from(id, serde_json::from_value(request).unwrap(), "client"))
        .unwrap()
}

fn ok(s: &mut Session, id: u64, request: Value) -> Value {
    let result = send(s, id, request);
    assert_eq!(result["ok"], true, "{result}");
    result["result"].clone()
}

fn start(s: &Session) -> Value {
    json!({"op":"midi_recording","action":"start","project_id":s.project().unwrap().id,
        "revision":s.doc.revision,"beat":0,"time_us":100,
        "targets":[{"track":"keys","clip_uid":"keys:first"},{"track":"pad","clip_uid":"pad:pad1"}]})
}

fn stop(start: &Value, take: &Value, us: u64) -> Value {
    json!({"op":"midi_recording","action":"stop","project_id":start["project_id"],
        "revision":start["revision"],"time_us":us,"take_id":take["take_id"]})
}

fn chord(at: u64) -> Value {
    json!({"action":"chord","source":"keyboard","window":"main","trigger_id":"a",
        "targets":["keys","pad"],"channel":1,"notes":[72,76],"velocity":83,"time_us":at})
}

fn off(at: u64) -> Value {
    json!({"action":"note_off","source":"keyboard","window":"main","trigger_id":"a","time_us":at})
}

fn live(mut input: Value) -> Value {
    input["op"] = json!("midi_input");
    input
}

fn cc(at: u64, controller: u8, value: u8) -> Value {
    json!({"action":"cc","source":"keyboard","window":"main","trigger_id":"cc",
        "target":"keys","channel":4,"controller":controller,"value":value,"time_us":at})
}

#[test]
fn keyboard_controls_are_armed_timestamped_and_committed_once() {
    let (_dir, mut s) = fixture();
    ok(&mut s, 1, live(cc(0, 7, 10)));
    let mut request = start(&s);
    request["beat"] = json!(3.5);
    let take = ok(&mut s, 1, request.clone());
    assert_eq!(take["project_id"], request["project_id"]);
    ok(&mut s, 2, live(cc(200, 7, 20)));
    let mut press = cc(100, 11, 40);
    press["release_value"] = json!(5);
    ok(&mut s, 1, live(press));
    let pedal = json!({"action":"sustain","target":"selected_track","channel":4,"time_us":100100,
        "source":"keyboard","window":"main","trigger_id":"pedal"});
    ok(&mut s, 1, live(pedal));
    ok(&mut s, 2, json!({"op":"select","track":"pad"}));
    for id in ["pedal", "cc"] {
        ok(
            &mut s,
            1,
            live(
                json!({"action":"note_off","source":"keyboard","window":"main",
            "trigger_id":id,"time_us":600100}),
            ),
        );
    }
    let status = ok(&mut s, 1, json!({"op":"midi_recording","action":"status"}));
    assert_eq!(status["controls"], 4);
    assert_eq!(s.read().unwrap(), PROJECT);
    assert!(s.undo.is_empty() && s.audio.is_none());
    let result = ok(&mut s, 1, stop(&request, &take, 1_000_100));
    assert_eq!(result["controls"], 4);
    assert_eq!(result["recorded"], 0);
    assert_eq!(s.undo.len(), 1);
    let p = s.project().unwrap();
    let beat = |t: f64| p.beat_at_seconds(p.seconds_at(3.5) + t);
    assert_eq!(p.curves.instances.len(), 2);
    assert_eq!(p.curves.at("midi:keys:4:cc:11", 3.5), Some(40.));
    assert_eq!(p.curves.at("midi:keys:4:cc:64", beat(0.09)), None);
    assert_eq!(p.curves.at("midi:keys:4:cc:64", beat(0.1)), Some(127.));
    assert_eq!(p.curves.at("midi:keys:4:cc:64", beat(0.6)), Some(0.));
    assert_eq!(p.curves.at("midi:keys:4:cc:11", beat(0.6)), Some(5.));
    assert_eq!(p.tracks[0].clips[0].notes[0].velocity, 91);
    ok(
        &mut s,
        1,
        json!({"op":"undo","revision":result["revision"]}),
    );
    assert_eq!(s.read().unwrap(), PROJECT);
}

#[test]
fn batch_orders_same_beat_controls_and_notes_with_one_global_undo() {
    let (_dir, mut s) = fixture();
    let mut request = start(&s);
    request["action"] = json!("commit");
    request["events"] = json!([
        cc(0, 1, 1),
        cc(0, 1, 99),
        cc(0, 11, 35),
        chord(0),
        off(100_000)
    ]);
    request["time_us"] = json!(200_000);
    let result = ok(&mut s, 1, request);
    assert_eq!(result["recorded"], 4);
    assert_eq!(result["controls"], 3);
    let p = s.project().unwrap();
    let (inst, source) = p.curves.active("midi:keys:4:cc:1", 0.).unwrap();
    assert_eq!(source.event_count(), 2);
    assert_eq!(inst.at(source, 0.), Some(99.));
    assert!(
        p.tracks[0].clips[0]
            .notes
            .iter()
            .any(|n| n.midi == 72 && n.velocity == 83)
    );
    assert!(s.audio.is_none());
    assert_eq!(s.undo.len(), 1);
    ok(
        &mut s,
        1,
        json!({"op":"undo","revision":result["revision"]}),
    );
    assert_eq!(s.read().unwrap(), PROJECT);
}

#[test]
fn controls_do_not_survive_cancel_disconnect_conflict_or_message_overflow() {
    let (_dir, mut s) = fixture();
    let request = start(&s);
    let take = ok(&mut s, 1, request.clone());
    ok(&mut s, 1, live(cc(100, 11, 15)));
    ok(
        &mut s,
        1,
        json!({"op":"midi_recording","action":"cancel","take_id":take["take_id"]}),
    );
    let take = ok(&mut s, 1, request.clone());
    ok(&mut s, 1, live(cc(100, 11, 15)));
    s.disconnect(1);
    assert_eq!(
        send(&mut s, 1, stop(&request, &take, 500))["code"],
        "invalid"
    );
    let take = ok(&mut s, 1, request.clone());
    let input = serde_json::from_value(cc(100, 1, 42)).unwrap();
    for _ in 0..=16384 {
        s.recordings.input(1, &input, 0);
    }
    assert_eq!(
        send(&mut s, 1, stop(&request, &take, 500))["code"],
        "invalid"
    );
    assert!(s.undo.is_empty());
    assert_eq!(s.read().unwrap(), PROJECT);
    let take = ok(&mut s, 1, request.clone());
    ok(&mut s, 1, live(cc(100, 1, 100)));
    fs::write(&s.path, "other writer").unwrap();
    assert_eq!(
        send(&mut s, 1, stop(&request, &take, 500))["code"],
        "conflict"
    );
    assert_eq!(s.read().unwrap(), "other writer");
    assert!(s.undo.is_empty() && s.audio.is_none());
}

#[test]
fn mapped_chord_commits_once_and_undo_restores_source() {
    let (_dir, mut s) = fixture();
    s.audio = Some(Audio::input_only());
    let mut request = start(&s);
    request["beat"] = json!(3.5);
    let revision = s.doc.revision;
    let take = ok(&mut s, 1, request.clone());
    assert_eq!(take["started_us"], 100);
    let press = live(chord(100_100));
    ok(&mut s, 1, press.clone());
    assert_eq!(ok(&mut s, 1, press)["repeated"], true);
    ok(&mut s, 2, json!({"op":"select","track":"pad"}));
    ok(&mut s, 1, live(off(1_100_100)));
    assert_eq!(s.read().unwrap(), PROJECT);
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
    let result = ok(&mut s, 1, stop(&request, &take, 1_500_100));
    assert_eq!(result["recorded"], 4);
    assert_eq!(result["revision"], revision + 1);
    assert_eq!(s.undo.len(), 1);
    let p = s.project().unwrap();
    let origin = p.seconds_at(3.5);
    for track in &p.tracks {
        let clip = &track.clips[0];
        assert_eq!(clip.notes.len(), 5);
        for pitch in [72, 76] {
            let note = clip.notes.iter().find(|n| n.midi == pitch).unwrap();
            assert_eq!(note.velocity, 83);
            assert!(note.start < 4. && note.start + note.length > 4.);
            assert!((p.seconds_at(note.start) - origin - 0.1).abs() < 1e-9);
            assert!((p.seconds_at(note.start + note.length) - origin - 1.1).abs() < 1e-9);
        }
    }
    assert_eq!(p.tracks[0].clips[1].notes.len(), 3);
    ok(&mut s, 1, json!({"op":"undo","revision":revision+1}));
    assert_eq!(s.read().unwrap(), PROJECT);
    assert!(s.undo.is_empty());
    assert_eq!(s.redo.len(), 1);
}

#[test]
fn scripted_trace_replaces_only_overlapping_pitch_and_clamps_at_clip_end() {
    let (_dir, mut s) = fixture();
    let mut request = start(&s);
    request["action"] = json!("commit");
    request["targets"] = json!([{"track":"keys","clip_uid":"keys:first"}]);
    request["beat"] = json!(1.);
    request["overlap"] = json!("replace");
    request["time_us"] = json!(10_000_000);
    let mut held = chord(0);
    held["notes"] = json!([60, 62]);
    request["events"] = json!([held, held, off(9_000_000), chord(9_500_000)]);
    let result = ok(&mut s, 1, request);
    assert_eq!(result["recorded"], 2);
    assert_eq!(result["count"], 3);
    let p = s.project().unwrap();
    let notes = &p.tracks[0].clips[0].notes;
    assert_eq!(notes.len(), 4);
    assert!(notes.iter().any(|n| n.velocity == 91));
    assert!(!notes.iter().any(|n| n.velocity == 92));
    assert!(notes.iter().any(|n| n.velocity == 93));
    for n in notes.iter().filter(|n| n.velocity == 83) {
        assert_eq!((n.start, n.length), (1., 7.));
    }
    assert_eq!(p.tracks[1].clips[0].notes.len(), 3);
    assert!(s.audio.is_none());
    assert_eq!(s.undo.len(), 1);
}

#[test]
fn improvisation_cancel_disconnect_and_empty_stop_preserve_history() {
    let (_dir, mut s) = fixture();
    s.audio = Some(Audio::input_only());
    let start = start(&s);
    let status = json!({"op":"midi_recording","action":"status"});
    let revision = s.doc.revision;
    ok(&mut s, 1, live(chord(0)));
    let take = ok(&mut s, 1, start.clone());
    ok(&mut s, 1, live(off(200)));
    assert_eq!(send(&mut s, 1, start.clone())["code"], "busy");
    assert_eq!(ok(&mut s, 2, status.clone())["active"], false);
    ok(&mut s, 2, live(chord(300)));
    assert_eq!(send(&mut s, 2, stop(&start, &take, 350))["code"], "invalid");
    assert_eq!(ok(&mut s, 1, stop(&start, &take, 400))["changed"], false);
    let next = ok(&mut s, 1, start.clone());
    ok(&mut s, 1, live(chord(500)));
    assert_eq!(send(&mut s, 1, stop(&start, &take, 550))["code"], "invalid");
    assert_eq!(ok(&mut s, 1, status.clone())["notes"], 4);
    ok(
        &mut s,
        1,
        json!({"op":"midi_recording","action":"cancel","take_id":next["take_id"]}),
    );
    ok(&mut s, 1, live(off(600)));
    ok(&mut s, 1, start);
    ok(&mut s, 1, live(chord(700)));
    s.disconnect(1);
    assert_eq!(ok(&mut s, 1, status)["active"], false);
    assert_eq!(s.audio.as_ref().unwrap().live.len(), 4);
    s.disconnect(2);
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.read().unwrap(), PROJECT);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn focus_loss_and_stop_close_independent_unisons_by_window() {
    let (_dir, mut s) = fixture();
    s.audio = Some(Audio::input_only());
    let mut request = start(&s);
    request["beat"] = json!(4.);
    let take = ok(
        &mut s,
        1,
        json!({"op":"execute_action","id":"midi.recording",
        "arguments":{"action":"start","targets":request["targets"],"beat":4,
        "project_id":request["project_id"],"revision":request["revision"],"time_us":100}}),
    );
    let press = live(chord(100));
    let mut other = press.clone();
    other["window"] = json!("other");
    ok(&mut s, 1, press);
    ok(&mut s, 1, other);
    ok(
        &mut s,
        1,
        json!({"op":"midi_input","action":"panic","source":"keyboard","window":"main","time_us":250_100}),
    );
    assert_eq!(ok(&mut s, 1, stop(&request, &take, 500_100))["recorded"], 8);
    let p = s.project().unwrap();
    for t in &p.tracks {
        let played: Vec<_> = t.clips[0].notes.iter().filter(|n| n.midi == 72).collect();
        assert_eq!(played.len(), 2);
        assert!(played.iter().any(|n| n.length == 0.5));
        assert!(played.iter().any(|n| n.length == 1.));
    }
    assert_eq!(s.undo.len(), 1);
    s.disconnect(1);
}

#[test]
fn stale_base_wrong_object_and_disk_race_never_commit() {
    let (_dir, mut s) = fixture();
    let start = start(&s);
    for (key, bad, code) in [
        ("project_id", json!("elsewhere"), "conflict"),
        ("project_id", json!(s.doc.file), "conflict"),
        ("revision", json!(0), "conflict"),
        (
            "targets",
            json!([{"track":"pad","clip_uid":"keys:first"}]),
            "invalid",
        ),
        (
            "targets",
            json!([{"track":"keys","clip_uid":"first"}]),
            "invalid",
        ),
        (
            "targets",
            json!([start["targets"][0], start["targets"][0]]),
            "invalid",
        ),
        ("beat", json!(8), "invalid"),
    ] {
        let mut request = start.clone();
        request[key] = bad;
        assert_eq!(send(&mut s, 1, request)["code"], code, "{key}");
    }
    let take = ok(&mut s, 1, start.clone());
    s.recordings
        .input(1, &serde_json::from_value(chord(100)).unwrap(), 0);
    let stop = stop(&start, &take, 300_100);
    let mut wrong = stop.clone();
    wrong["project_id"] = json!("elsewhere");
    assert_eq!(send(&mut s, 1, wrong)["code"], "conflict");
    fs::write(&s.path, "broken").unwrap();
    assert_eq!(send(&mut s, 1, stop.clone())["code"], "conflict");
    assert_eq!(s.read().unwrap(), "broken");
    s.external_change(Ok("broken".into()));
    assert_eq!(send(&mut s, 1, stop)["code"], "conflict");
    let mut current = start;
    current["revision"] = json!(s.doc.revision);
    assert_eq!(send(&mut s, 1, current)["code"], "invalid");
    assert!(s.undo.is_empty());
    assert!(s.audio.is_none());
}

#[test]
fn bad_trace_or_reversed_clock_is_atomic() {
    let (_dir, mut s) = fixture();
    let mut request = start(&s);
    request["action"] = json!("commit");
    request["time_us"] = json!(1_000_000);
    let mut bad = chord(600);
    bad["targets"] = json!(["keys", "unknown"]);
    let mut missing = off(800);
    missing.as_object_mut().unwrap().remove("time_us");
    for events in [
        json!([chord(300), off(500), bad]),
        json!([chord(500), off(499)]),
        json!([chord(0), off(1_000_001)]),
        json!([chord(300), missing]),
    ] {
        request["events"] = events;
        assert_eq!(send(&mut s, 1, request.clone())["code"], "invalid");
    }
    assert_eq!(s.read().unwrap(), PROJECT);
    assert_eq!(s.doc.revision, request["revision"]);
    assert!(s.undo.is_empty() && s.audio.is_none());
}

#[test]
fn sdk_requires_grants_and_cannot_control_live_takes() {
    use sha2::{Digest, Sha256};
    use std::time::{Duration, Instant};
    let (dir, mut s) = fixture();
    let source = r#"def run(ctx, mode):
    if mode == "start":
        ctx.actions.invoke("midi.recording", action="start")
    else:
        ctx.midi.record(ctx.project.id, [{"track":"keys","clip_uid":"keys:first"}],
            [{"action":"note_on","source":"trace","window":"main","trigger_id":"one",
              "channel":1,"note":77,"velocity":100,"target":"keys","time_us":0},
             {"action":"cc","source":"trace","window":"main","trigger_id":"expression",
              "channel":1,"controller":11,"value":16,"target":"keys","time_us":0}],
            beat=4, duration_us=125000)
"#;
    let entry = |name: &str, permissions: Value| {
        json!({"id":format!("user.{name}"),"name":name,"description":"Record a trace",
            "permissions":permissions,"path":"record.py","sha256":format!("{:x}",Sha256::digest(source)),
            "timeout_ms":30000,"inputSchema":{"type":"object","properties":{"mode":{"type":"string"}}}})
    };
    let manifest = dir.path().join("actions.json");
    fs::write(dir.path().join("record.py"), source).unwrap();
    fs::write(
        &manifest,
        json!({"actions":[
            entry("approved",json!(["project.read","project.write","actions.invoke","midi.write"])),
            entry("read_only",json!(["project.read","actions.invoke","midi.write"])),
            entry("no_midi",json!(["project.read","project.write","actions.invoke"])),
            entry("no_invoke",json!(["project.read","project.write","midi.write"]))
        ]})
        .to_string(),
    )
    .unwrap();
    s.trust_actions(manifest).unwrap();
    let run = |s: &mut Session, name: &str, mode: &str, preview: bool| {
        let job = ok(
            s,
            7,
            json!({"op":"execute_action","id":format!("user.{name}"),
            "arguments":{"mode":mode},"preview":preview}),
        );
        let deadline = Instant::now() + Duration::from_secs(32);
        loop {
            s.poll_automation();
            let task =
                ok(s, 7, json!({"op":"get_actions_status","job":job["job"]}))["tasks"][0].clone();
            if task["state"] != "running" {
                return task;
            }
            assert!(Instant::now() < deadline, "{task}");
            std::thread::sleep(Duration::from_millis(15));
        }
    };
    for name in ["read_only", "no_midi", "no_invoke"] {
        let result = run(&mut s, name, "commit", false);
        assert_eq!(result["code"], "denied", "{result}");
    }
    assert_eq!(run(&mut s, "approved", "start", false)["code"], "denied");
    assert_eq!(run(&mut s, "approved", "commit", true)["code"], "invalid");
    assert!(s.undo.is_empty() && s.recordings.active.is_empty());
    let result = run(&mut s, "approved", "commit", false);
    assert_eq!(result["state"], "completed", "{result}");
    assert_eq!(result["recorded"], 1);
    assert_eq!(result["controls"], 1);
    assert_eq!(
        s.project().unwrap().curves.at("midi:keys:1:cc:11", 4.),
        Some(16.)
    );
    assert_eq!(s.undo.len(), 1);
    assert!(s.audio.is_none());
}

#[test]
fn fake_engine_clock_uses_offsets_and_closes_sustain() {
    let (_dir, s) = fixture();
    let project = s.project().unwrap();
    let targets = serde_json::from_value(start(&s)["targets"].clone()).unwrap();
    let mut take = Take::arm(&s.doc, targets, 4., Default::default(), None, 9_000_000).unwrap();
    for (time, mut packet) in [
        (
            9_000_000,
            json!({"action":"sustain","source":"keyboard","window":"main","trigger_id":"pedal","channel":1,"target":"keys"}),
        ),
        (9_250_000, chord(0)),
        (9_500_000, off(0)),
    ] {
        packet.as_object_mut().unwrap().remove("time_us");
        take.input(&serde_json::from_value(packet).unwrap(), time);
    }
    let (mut edits, controls) = take
        .edits(project, None, 10_000_000, &Default::default())
        .unwrap();
    assert_eq!(controls, 2);
    assert_eq!(
        edits.pop().unwrap()["changes"][1]["instance"]["target"],
        "midi:keys:1:cc:64"
    );
    assert_eq!(edits.len(), 4);
    for edit in edits {
        assert_eq!(edit["start"], 4.5);
        assert_eq!(edit["length"], 0.5);
    }
}

#[test]
fn registry_status_and_active_takes_are_local_to_the_owning_package_session() {
    let (_dir, mut s) = fixture();
    let request = start(&s);
    let desc = ok(
        &mut s,
        1,
        json!({"op":"describe_action","id":"midi.recording"}),
    );
    assert_eq!(
        desc["permissions"],
        json!(["project.write", "midi.write", "actions.invoke"])
    );
    let status =
        json!({"op":"execute_action","id":"midi.recording","arguments":{"action":"status"}});
    let take = ok(&mut s, 1, request.clone());
    assert_eq!(ok(&mut s, 1, status.clone())["take_id"], take["take_id"]);
    assert_eq!(ok(&mut s, 2, status.clone())["active"], false);
    let (_root, mut second) = s.packed_test_copy("second.veltopack");
    let before = second.doc.source.clone();
    assert_eq!(ok(&mut second, 1, status.clone())["active"], false);
    let mut stale = stop(&request, &take, 1000);
    stale["revision"] = json!(second.doc.revision);
    assert_eq!(send(&mut second, 1, stale)["code"], "conflict");
    assert_eq!(fs::read_to_string(&second.path).unwrap(), before);
    assert!(second.undo.is_empty() && second.redo.is_empty());
    assert_eq!(ok(&mut s, 1, status.clone())["take_id"], take["take_id"]);
    s.disconnect(1);
    assert_eq!(ok(&mut s, 1, status)["active"], false);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), PROJECT);
}

#[test]
fn selection_resolves_at_press_and_clip_offsets_are_local() {
    let (_dir, mut s) = fixture();
    s.audio = Some(Audio::input_only());
    let mut request = start(&s);
    request["targets"] = json!([{"track":"keys","clip_uid":"keys:twin"}]);
    request["beat"] = json!(11.);
    let take = ok(&mut s, 1, request.clone());
    let mut on = live(chord(100));
    on.as_object_mut().unwrap().remove("targets");
    on["target"] = json!("selected_track");
    assert_eq!(ok(&mut s, 1, on.clone())["target"], "keys");
    ok(&mut s, 2, json!({"op":"select","track":"pad"}));
    ok(&mut s, 1, live(off(250_100)));
    on["time_us"] = json!(300_100);
    assert_eq!(ok(&mut s, 1, on)["target"], "pad");
    assert_eq!(ok(&mut s, 1, stop(&request, &take, 500_100))["recorded"], 2);
    let clip = &s.project().unwrap().tracks[0].clips[1];
    for pitch in [72, 76] {
        let n = clip.notes.iter().find(|n| n.midi == pitch).unwrap();
        assert_eq!((n.start, n.length), (1., 0.5));
    }
    s.disconnect(1);
}
