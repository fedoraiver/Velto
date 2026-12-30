//! No audio device, preview, or render. Exercise text, positions and control messages.
use super::super::{Command, Outcome, Session, format};
use super::*;
use std::fs;

#[test]
fn script_conversion_checks_read_access_separately_from_writes_and_events() {
    use sha2::{Digest, Sha256};
    use std::time::{Duration, Instant};
    let (dir, mut s) = session();
    let script = r#"def run(ctx, mode):
    if mode == "write":
        with ctx.transaction() as tx:
            tx.edit("edit_time_map", changes=[dict(action="update", id="rise", tempo=177)])
    if mode == "raw":
        from velto_sdk import _read
        return _read("time/convert", {"beat":1})
    if mode == "events":
        from velto_sdk import _read
        return _read("events/read", {"since":0, "limit":1})
    return [ctx.project.time_map.meters[0].id, ctx.convert_time(bar=3).beat]
"#;
    fs::write(dir.path().join("map.py"), script).unwrap();
    let action = |id: &str, permissions: &[&str]| {
        json!({
            "id":id,"name":id,"description":"Check timing permissions","permissions":permissions,
            "path":"map.py","sha256":format!("{:x}",Sha256::digest(script)),"timeout_ms":30000,
            "inputSchema":{"type":"object","properties":{"mode":{"type":"string"}}}
        })
    };
    let manifest = dir.path().join("actions.json");
    fs::write(
        &manifest,
        json!({"actions":[
            action("user.read",&["project.read"]),action("user.events",&["events.read"]),
            action("user.write",&["project.read","project.write"])
        ]})
        .to_string(),
    )
    .unwrap();
    s.trust_actions(manifest).unwrap();
    let mut invoke = |id: &str, mode: &str| {
        let result = run(
            &mut s,
            json!({"op":"execute_action","id":id,"arguments":{"mode":mode}}),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(35);
        loop {
            s.poll_automation();
            let task =
                s.automation.tasks(result["job"].as_u64(), false).unwrap()["tasks"][0].clone();
            if task["state"] != "running" {
                break task;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let read = invoke("user.read", "read");
    assert_eq!(read["result"], json!(["six", 10.]), "{read}");
    assert_eq!(invoke("user.read", "write")["code"], "denied");
    for (id, mode) in [("user.events", "raw"), ("user.read", "events")] {
        let denied = invoke(id, mode);
        assert!(
            denied["error"]
                .as_str()
                .unwrap()
                .contains("permission denied"),
            "{denied}"
        );
    }
    assert_eq!(invoke("user.write", "write")["state"], "completed");
    assert_eq!(s.project().unwrap().tempo_at(10.), 177.);
    assert_eq!(s.undo.len(), 1);
}

const SOURCE: &str = r#"velto 1
title "Clock"
meter 4/4
tempo 120
bars 6
  tempo_point rise 3:1 240 linear  // arrival
track t "Keys"
  clip c 3:1.5 p
end
pattern p 1
  note 1:4 C4 1
end
meter_point six 2 6/8
meter_point three 4 3/4
tempo_point drop 4:1 60
finish"#;

fn session() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clock.velto");
    fs::write(&path, SOURCE.replace('\n', "\r\n")).unwrap();
    let session = Session::open(path, dir.path().join("settings.json"));
    assert!(session.doc.error.is_none(), "{:?}", session.doc.error);
    (dir, session)
}

fn run(s: &mut Session, request: Value) -> Outcome<Value> {
    s.execute(serde_json::from_value(request).unwrap())
}

fn edit(s: &mut Session, changes: Value) -> Outcome<Value> {
    run(
        s,
        json!({"op":"edit_time_map","revision":s.doc.revision,"changes":changes}),
    )
}

#[test]
fn grouped_meter_preview_commit_and_undo_preserve_header_comments_and_points() {
    let (_dir, mut s) = session();
    let original = s
        .doc
        .source
        .replace("meter 4/4", "  meter\t4/4  // first")
        .replace("six 2 6/8", "six 2 6/8  // bridge");
    fs::write(&s.path, &original).unwrap();
    s.external(Ok(original.clone()));
    let rev = s.doc.revision;
    let initial = json!({"meter":[7,8],"groups":[2,2,3],"accents":[3,2,2]});
    let operation = json!({"op":"edit_time_map","initial_meter":initial,
        "changes":[{"action":"update","id":"six","groups":[3,3]}]});
    let mut batch = json!({"op":"preview_transaction","revision":rev,"edits":[operation]});
    let preview = run(&mut s, batch.clone()).unwrap();
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    let expected = original
        .replace("4/4", "7/8 groups 2+2+3 accents 3+2+2")
        .replace("6/8", "6/8 groups 3+3");
    assert_eq!(preview["source"], expected);
    batch["op"] = "transaction".into();
    run(&mut s, batch).unwrap();
    assert_eq!(s.doc.source, expected);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.doc.revision, rev + 1);
    let one = run(
        &mut s,
        json!({"op":"convert_time","bar":1,"beat_in_bar":7.5}),
    )
    .unwrap();
    assert_eq!(one["groups"], json!([2, 2, 3]));
    assert_eq!(one["accents"], json!([3, 2, 2]));
    let two = run(&mut s, json!({"op":"convert_time","bar":2})).unwrap();
    assert_eq!(two["beat"], 7.);
    assert_eq!(two["quarter"], 3.5);
    assert_eq!(two["accents"], json!([3, 3]));
    assert_eq!(s.project().unwrap().tracks[0].clips[0].start, 13.5);
    run(
        &mut s,
        json!({"op":"edit_time_map","revision":rev+1,"initial_meter":initial}),
    )
    .unwrap();
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(
        run(
            &mut s,
            json!({"op":"edit_time_map","revision":rev,"initial_meter":initial})
        )
        .unwrap_err()
        .0,
        "conflict"
    );
    s.execute(Command::Undo {
        transaction_id: None,
        revision: rev + 1,
    })
    .unwrap();
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    assert!(s.undo.is_empty());
}

#[test]
fn grouped_meter_rejects_invalid_beats_grouping_and_external_conflicts() {
    let (_dir, mut s) = session();
    let rev = s.doc.revision;
    let original = s.doc.source.clone();
    for initial in [
        json!({"meter":[3,4]}), // The existing pattern uses beat 4.
        json!({"meter":[7,3]}),
        json!({"meter":[7,8],"groups":[2,2,2]}),
        json!({"meter":[7,8],"accents":[0,7]}),
        json!({"meter":[7,8],"groups":[2,2,3],"accents":[4,4]}),
    ] {
        let result = run(
            &mut s,
            json!({"op":"edit_time_map","revision":rev,"initial_meter":initial}),
        );
        assert!(result.is_err(), "{initial}");
    }
    for change in [
        json!({"id":"rise","action":"update","groups":[2,2]}),
        json!({"id":"six","action":"delete","accents":[]}),
        json!({"id":"six","action":"update","groups":[3,2]}),
        json!({"id":"six","action":"update","accents":[1,0,5]}),
    ] {
        assert!(edit(&mut s, json!([change])).is_err());
    }
    for option in [
        "groups 4 groups 4",
        "groups 1++3",
        "accents 4+0",
        "groups 3+2",
        "groups",
    ] {
        assert!(format::parse(&original.replace("4/4", &format!("4/4 {option}"))).is_err());
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    let external = format!("{original}\r\n// edited");
    fs::write(&s.path, &external).unwrap();
    let change = json!({"op":"edit_time_map","revision":rev,"initial_meter":{"meter":[7,8]}});
    assert_eq!(run(&mut s, change).unwrap_err().0, "conflict");
    assert_eq!(fs::read_to_string(&s.path).unwrap(), external);
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty());
}

#[test]
fn linear_quarter_tempo_crosses_a_denominator_change() {
    let p = format::parse(SOURCE).unwrap();
    assert_eq!(p.beats(), 25.);
    assert_eq!(p.bar_position(3.75), (1, 4.75));
    assert_eq!(p.bar_position(4.), (2, 1.));
    assert_eq!(p.bar_position(10.), (3, 1.));
    assert_eq!(p.bar_position(16.), (4, 1.));
    assert_eq!(p.bar_position(25.), (7, 1.));
    assert_eq!(p.meter_at(15.999), (6, 8));
    assert_eq!(p.meter_at(16.), (3, 4));
    assert_eq!(p.quarter_at(10.), 7.);
    assert_eq!(p.tempo_at(3.5), 180.);
    assert_eq!(p.tempo_at(10.), 240.);
    assert_eq!(p.tempo_at(16.), 60.);
    let arrival = 3.5 * 2_f64.ln();
    assert!((p.seconds_at(10.) - arrival).abs() < 1e-12);
    assert!((p.seconds_at(25.) - arrival - 0.75 - 9.).abs() < 1e-12);
    let clip = &p.tracks[0].clips[0];
    assert_eq!(
        (clip.start, clip.length, clip.notes[0].start),
        (10.5, 4., 3.)
    );
    assert_eq!(p.time_map.tempos[0].id, "rise");
    assert_eq!(p.time_map.meters[0].id, "six");
}

#[test]
fn rounded_frames_enter_the_new_tempo_and_meter_on_the_same_sample() {
    let mut p = format::parse(SOURCE).unwrap();
    p.push_tempo(
        "fraction".into(),
        18.125,
        128.,
        crate::model::time_map::Curve::Step,
    )
    .unwrap();
    for beat in [0., 4., 10., 16., 18.125, 25.] {
        for rate in [44_100., 48_000., 96_000.] {
            let frame = p.frame_at(beat, rate);
            assert_eq!(p.beat_at_frame(frame, rate), beat);
            if frame > 0 {
                assert!(p.beat_at_frame(frame - 1, rate) < beat);
            }
        }
    }
}

#[test]
fn inverse_remains_stable_on_falling_flat_and_shallow_ramps() {
    for bpm in ["20", "120", "120.00000001", "400"] {
        let p = format::parse(&SOURCE.replace("240 linear", &format!("{bpm} linear"))).unwrap();
        let p: Project = serde_json::from_value(json!(p)).unwrap();
        for step in 0..=2500 {
            let beat = f64::from(step) / 100.;
            let seconds = p.seconds_at(beat);
            assert!((p.beat_at_seconds(seconds) - beat).abs() < 1e-11);
            for hz in [44_100., 48_000., 96_000.] {
                let frame = p.frame_at(beat, hz);
                assert_eq!(p.frame_at(p.beat_at_frame(frame, hz), hz), frame);
                assert!((frame as f64 - seconds * hz).abs() <= 0.50000001);
            }
        }
    }
}

#[test]
fn conversion_is_read_only_and_rejects_ambiguous_or_outside_positions() {
    let (_dir, mut s) = session();
    let rev = s.doc.revision;
    let time = run(
        &mut s,
        json!({"op":"convert_time","bar":3,"beat_in_bar":2.5,"sample_rate":44100}),
    )
    .unwrap();
    assert_eq!(time["beat"], 11.5);
    assert_eq!(time["meter"], json!([6, 8]));
    assert_eq!(time["tempo"], 240.);
    assert_eq!(time["quarter"], 7.75);
    for unit in ["beat", "seconds", "frame"] {
        let out = run(
            &mut s,
            json!({"op":"convert_time",(unit):time[unit],"sample_rate":44100}),
        )
        .unwrap();
        assert_eq!(time["frame"], out["frame"]);
    }
    let end = run(&mut s, json!({"op":"convert_time","bar":7})).unwrap();
    assert_eq!(end["beat"], 25.);
    assert_eq!(
        run(&mut s, json!({"op":"convert_time","frame":end["frame"]})).unwrap(),
        end
    );
    for mut args in [
        json!({}),
        json!({"beat":1,"seconds":2}),
        json!({"beat":-1}),
        json!({"bar":0}),
        json!({"bar":2,"beat_in_bar":7}),
        json!({"bar":7,"beat_in_bar":2}),
        json!({"beat_in_bar":1}),
        json!({"frame":90000000}),
        json!({"seconds":100}),
        json!({"beat":0,"sample_rate":0}),
        json!({"beat":0,"sample_rate":768001}),
    ] {
        args["op"] = "convert_time".into();
        assert_eq!(run(&mut s, args).unwrap_err().0, "invalid");
    }
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty());
}

#[test]
fn edits_are_atomic_and_restore_source_bytes_and_stable_ids() {
    let (_dir, mut s) = session();
    let original = s.doc.source.clone();
    let rev = s.doc.revision;
    let changes = json!([
        {"action":"update","id":"rise","bar":2,"beat_in_bar":7.5,"tempo":180},
        {"action":"update","id":"six","meter":[7,8]},
        {"action":"delete","id":"drop"},
        {"action":"add","id":"coda","bar":7,"tempo":92,"curve":"linear"}
    ]);
    let operation = json!({"op":"edit_time_map","changes":changes});
    let preview = run(
        &mut s,
        json!({"op":"preview_transaction","revision":rev,"edits":[operation]}),
    )
    .unwrap();
    assert_eq!(s.doc.source, original);
    edit(&mut s, changes).unwrap();
    assert_eq!(s.doc.source, preview["source"]);
    assert!(
        s.doc
            .source
            .contains("  tempo_point rise 2:7.5 180 linear  // arrival\r\n")
    );
    assert!(s.doc.source.contains("clip c 3:1.5 p\r\n"));
    assert_eq!(s.project().unwrap().tracks[0].clips[0].start, 11.5);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.doc.revision, rev + 1);
    edit(&mut s, json!([{"action":"update","id":"rise","tempo":180}])).unwrap();
    assert_eq!(s.doc.revision, rev + 1);
    assert_eq!(
        run(
            &mut s,
            json!({"op":"edit_time_map","revision":rev,"changes":[]})
        )
        .unwrap_err()
        .0,
        "conflict"
    );
    s.execute(Command::Undo {
        transaction_id: None,
        revision: rev + 1,
    })
    .unwrap();
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    assert_eq!(s.project().unwrap().time_map.tempos[0].id, "rise");
    assert!(s.undo.is_empty());
}

#[test]
fn bad_points_and_external_saves_cannot_mutate_the_installed_map() {
    let (_dir, mut s) = session();
    let rev = s.doc.revision;
    let original = s.doc.source.clone();
    for changes in [
        json!([]),
        json!([{"action":"add","id":"rise","bar":2,"meter":[3,4]}]),
        json!([{"action":"add","id":"bad\nid","bar":2,"tempo":135}]),
        json!([{"action":"delete","id":"gone"}]),
        json!([{"action":"update","id":"rise","curve":"exponential"}]),
        json!([{"action":"update","id":"rise","tempo":401}]),
        json!([{"action":"update","id":"rise","bar":1}]),
        json!([{"action":"update","id":"six","bar":1}]),
        json!([{"action":"update","id":"six","meter":[6,3]}]),
        json!([{"action":"update","id":"six","beat_in_bar":1}]),
        json!([{"action":"add","id":"a","bar":2,"meter":[3,4]}]),
        json!([{"action":"add","id":"b","bar":3,"tempo":100}]),
        json!([{"action":"delete","id":"rise"},{"action":"delete","id":"rise"}]),
        json!([{"action":"delete","id":"drop"},{"action":"update","id":"six","tempo":88}]),
    ] {
        assert_eq!(
            edit(&mut s, changes.clone()).unwrap_err().0,
            "invalid",
            "{changes}"
        );
        assert_eq!(s.doc.revision, rev);
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    assert!(s.undo.is_empty());
    let broken = original.replace("rise 3:1", "rise 2:7");
    fs::write(&s.path, &broken).unwrap();
    assert_eq!(
        edit(&mut s, json!([{"action":"delete","id":"drop"}]))
            .unwrap_err()
            .0,
        "conflict"
    );
    s.external(Ok(broken));
    assert!(s.doc.error.as_ref().unwrap().starts_with("Line 6:"));
    assert_eq!(s.project().unwrap().tempo_at(10.), 240.);
    assert!(edit(&mut s, json!([{"action":"delete","id":"drop"}])).is_err());
}

#[test]
fn transaction_uses_new_bar_boundaries_and_keeps_header_tempo_independent() {
    let (_dir, mut s) = session();
    let revision = s.doc.revision;
    run(
        &mut s,
        json!({"op":"transaction","revision":revision,"edits":[
            {"op":"edit_time_map","changes":[{"action":"update","id":"six","meter":[5,8]}]},
            {"op":"set_tempo","tempo":100},
            {"op":"edit_clip","track":"t","clip":"c","action":"update","start":14.25},
            {"op":"edit_clip","track":"t","action":"add","start":4,"bars":2}
        ]}),
    )
    .unwrap();
    assert_eq!(s.undo.len(), 1);
    assert!(s.doc.source.contains("clip c 4:1.25 p"));
    let p = s.project().unwrap();
    assert_eq!(p.tempo_at(0.), 100.);
    assert_eq!(p.tempo_at(9.), 240.);
    assert_eq!(p.tracks[0].clips[1].length, 10.);
    assert_eq!(p.tracks[0].clips[0].notes[0].start, 3.);
}
