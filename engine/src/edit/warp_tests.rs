//! Timing and project metadata only. The declared source file never exists.
use super::*;
use crate::model::media::Region;

const SOURCE: &str = r#"velto 1 id warp_demo
title "Warp"
meter 4/4
tempo 120
bars 24
meter_point six 2 6/8
tempo_point ramp 3:1 180 linear
media voice "missing.mock" frames 480000 48000
media unknown "unknown.mock" 5
track keys "Keys"
  media_clip take 1:3 voice 1 3 x_vendor keep // original
  media_clip plain 1:1 unknown 0 1
  clip midi 1:1 notes
end
pattern notes 1
  note 1:1 C4 1 90
end
finish"#;

fn fixture() -> (Session, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("warp.velto");
    fs::write(&path, SOURCE.replace('\n', "\r\n")).unwrap();
    let s = Session::open(path, dir.path().join("prefs/settings.json"));
    assert_eq!(s.doc.error, None);
    (s, dir)
}

fn read(s: &mut Session, request: Value) -> Value {
    s.execute(serde_json::from_value(request).unwrap()).unwrap()
}

fn take(s: &Session) -> &Region {
    s.project().unwrap().tracks[0].clips[0]
        .media
        .as_ref()
        .unwrap()
}

fn close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-10, "{actual} != {expected}");
}

fn update(fields: Value) -> Value {
    let mut cmd = json!({"op":"edit_clip","action":"update","track":"keys","clip":"keys:take"});
    cmd.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    cmd
}

fn setup(reverse: bool) -> Value {
    update(
        json!({"pitch_semitones":-3.25, "stretch_ratio":2, "reverse":reverse,
        "warp":[{"id":"a","seconds":0.75,"source_seconds":0.5},
                {"id":"b","seconds":2.25,"source_seconds":1},
                {"id":"c","seconds":4,"source_seconds":2}]}),
    )
}

#[test]
fn batch_preview_reopen_template_and_undo_preserve_independent_settings() {
    let (mut s, dir) = fixture();
    let before = s.doc.source.clone();
    let edits = json!([
        update(json!({"pitch_semitones":7.5,"stretch_ratio":1.5})),
        update(json!({"warp_edit":{"action":"add","id":"hit","beat":6,"source_frame":96000}})),
        update(json!({"warp_edit":{"action":"update","id":"hit","beat":7}})),
        {"op":"edit_clip","action":"duplicate","track":"keys","clip":"keys:take","start":28},
        {"op":"set_parameter","address":"clip:keys:take:pitch_semitones","value":-2}
    ]);
    let preview = send(&mut s, json!({"op":"preview_transaction","edits":edits}));
    assert_eq!(preview["ok"], true, "{preview}");
    assert!(s.undo.is_empty());
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    save(&mut s, json!({"op":"transaction","edits":edits}));
    assert_eq!(s.doc.source, preview["result"]["source"]);
    assert!(s.doc.source.contains("x_vendor keep // original\r\n"));
    assert_eq!(s.undo.len(), 1);
    let rows = read(
        &mut s,
        json!({"op":"query","entity":"clips","filter":{"media_id":"voice"}}),
    );
    let row = &rows["items"][0];
    assert_eq!(row["media"]["duration_seconds"], 3.);
    assert_eq!(row["output_seconds"], 4.5);
    assert_eq!(row["media"]["pitch_semitones"], -2.);
    assert_eq!(rows["items"][1]["media"]["pitch_semitones"], 7.5);
    assert_eq!(rows["items"][1]["output_seconds"], 4.5);
    assert_ne!(rows["items"][1]["length"], row["length"]);
    let project = s.project().unwrap();
    let hit = &take(&s).edits.warp[0];
    close(hit.seconds, project.seconds_at(7.) - project.seconds_at(2.));
    close(hit.source_seconds, 1.);
    let expected = take(&s).clone();
    let reopened = Session::open(s.path.clone(), dir.path().join("second.json"));
    assert_eq!(take(&reopened), &expected);
    drop(reopened);
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    save(&mut s, json!({"op":"redo"}));
    for cmd in [
        json!({"op":"save_template","id":"Mapped"}),
        json!({"op":"new_from_template","id":"Mapped","path":"instance.velto"}),
    ] {
        let response = send(&mut s, cmd);
        assert_eq!(response["ok"], true, "{response}");
    }
    assert_ne!(s.project().unwrap().id, "warp_demo");
    assert_eq!(take(&s), &expected);
    assert!(!dir.path().join("missing.mock").exists());
}

#[test]
fn beat_seconds_and_source_frames_round_trip_across_ramp_meter_and_reverse() {
    for reverse in [false, true] {
        let (mut s, _dir) = fixture();
        save(&mut s, setup(reverse));
        for (seconds, distance) in [
            (0., 0.),
            (0.75, 0.5),
            (1.5, 0.75),
            (2.25, 1.),
            (4., 2.),
            (6., 3.),
        ] {
            let absolute = if reverse {
                4. - distance
            } else {
                1. + distance
            };
            let frame = (absolute * 48000.) as u64;
            let response = read(
                &mut s,
                json!({"op":"convert_time","clip":"keys:take","source_frame":frame,"sample_rate":44100}),
            );
            assert_eq!(response["source_frame"], frame);
            assert_eq!(response["source_sample_rate"], 48000);
            assert_eq!(response["sample_rate"], 44100);
            close(response["local_seconds"].as_f64().unwrap(), seconds);
            for (key, value) in [
                ("beat", response["beat"].clone()),
                ("seconds", response["seconds"].clone()),
                ("source_seconds", json!(absolute)),
                ("local_seconds", json!(seconds)),
            ] {
                let again = read(
                    &mut s,
                    json!({"op":"convert_time","clip":"keys:take",key:value}),
                );
                assert_eq!(again["source_frame"], frame, "{key} {again}");
                close(
                    again["beat"].as_f64().unwrap(),
                    response["beat"].as_f64().unwrap(),
                );
            }
        }
        let before = take(&s).clone();
        save(
            &mut s,
            json!({"op":"edit_time_map","changes":[
            {"action":"update","id":"ramp","tempo":90},
            {"action":"update","id":"six","meter":[5,8]}]}),
        );
        assert_eq!(take(&s), &before);
        let res = read(
            &mut s,
            json!({"op":"convert_time","clip":"keys:take","local_seconds":2.25}),
        );
        assert_eq!(res["source_frame"], if reverse { 144000 } else { 96000 });
        let plain = read(
            &mut s,
            json!({"op":"convert_time","clip":"keys:plain","local_seconds":0.5}),
        );
        assert!(plain["source_frame"].is_null());
    }
}

#[test]
fn source_frame_boundaries_follow_the_new_offset_direction_and_duration() {
    let (mut s, _dir) = fixture();
    save(
        &mut s,
        update(json!({
            "offset_frames":300001,"duration_frames":12345,"reverse":true,"stretch_ratio":1.3,
            "warp_edit":{"action":"add","id":"mark","source_frame":310001,"seconds":0.1}
        })),
    );
    let r = take(&s);
    close(r.edits.warp[0].source_seconds, 2345. / 48000.);
    let length = r.output_seconds();
    for (frame, seconds) in [(300001, length), (310001, 0.1), (312346, 0.)] {
        let result = read(
            &mut s,
            json!({"op":"convert_time","clip":"keys:take","source_frame":frame}),
        );
        close(result["local_seconds"].as_f64().unwrap(), seconds);
        assert_eq!(result["source_frame"], frame);
    }
    save(
        &mut s,
        json!({"op":"set_parameter","address":"clip:keys:take:warp","value":[]}),
    );
    assert!(take(&s).edits.warp.is_empty());
    close(take(&s).output_seconds(), length);
}

#[test]
fn trim_pullback_and_split_preserve_both_sides_of_every_warp_segment() {
    for reverse in [false, true] {
        let (mut s, dir) = fixture();
        save(&mut s, setup(reverse));
        let original = take(&s).clone();
        let project = s.project().unwrap();
        let beat = |t| project.beat_at_seconds(project.seconds_at(2.) + t);
        let (start, end, full, cut) = (beat(1.25), beat(3.75), beat(6.), beat(2.25));
        save(
            &mut s,
            json!({"op":"edit_clip","action":"trim","track":"keys","clip":"take","start":start,"end":end}),
        );
        assert!(take(&s).edits.warp[0].seconds < 0.);
        let points = &take(&s).edits.warp;
        for id in ["a", "b", "c", "warp_edge1", "warp_edge2"] {
            assert!(points.iter().any(|p| p.id == id), "{points:?}");
        }
        close(take(&s).output_seconds(), 2.5);
        for i in 0..=10 {
            let t = i as f64 / 4.;
            close(take(&s).source_at(t), original.source_at(t + 1.25));
        }
        let path = s.path.clone();
        drop(s);
        let mut s = Session::open(path, dir.path().join("again.json"));
        let points = take(&s).edits.warp.clone();
        let echoed = send(
            &mut s,
            json!({"op":"set_parameter","address":"clip:keys:take:warp","value":points}),
        );
        assert_eq!(echoed["ok"], true, "{echoed}");
        save(
            &mut s,
            json!({"op":"edit_clip","action":"trim","track":"keys","clip":"take","start":2,"end":full}),
        );
        for i in 0..=24 {
            let t = i as f64 / 4.;
            close(take(&s).source_at(t), original.source_at(t));
        }
        save(
            &mut s,
            json!({"op":"edit_clip","action":"split","track":"keys","clip":"take","at":cut}),
        );
        let p = s.project().unwrap();
        let clips = &p.tracks[0].clips;
        let left = take(&s);
        let right = clips[1].media.as_ref().unwrap();
        assert_ne!(clips[0].uid, clips[1].uid);
        close(left.output_seconds(), 2.25);
        close(right.output_seconds(), 3.75);
        let a = left.frame_range(&p.media[0]).unwrap();
        let b = right.frame_range(&p.media[0]).unwrap();
        if reverse {
            assert_eq!(a.start, b.end);
        } else {
            assert_eq!(a.end, b.start);
        }
        for (r, offset) in [(left, 0.), (right, 2.25)] {
            assert_eq!(r.edits.pitch_semitones, -3.25);
            for i in 0..=24 {
                let t = r.output_seconds() * i as f64 / 24.;
                close(r.source_at(t), original.source_at(t + offset));
                close(r.local_at(r.source_at(t)), t);
            }
        }
    }
}

#[test]
fn parameter_stretch_anchor_edits_pitch_curves_and_output_envelope() {
    let (mut s, _dir) = fixture();
    let pitch = "clip:keys:take:pitch_semitones";
    let ratio = "clip:keys:take:stretch_ratio";
    let warp = "clip:keys:take:warp";
    let point = json!({"id":"first","seconds":1,"source_seconds":1.5});
    save(
        &mut s,
        json!({"op":"transaction","edits":[
            {"op":"set_parameter","address":warp,"value":[point]},
            {"op":"set_parameter","address":ratio,"value":2},
            {"op":"set_parameter","address":pitch,"value":1.5},
            update(json!({"envelope":[{"id":"tail","seconds":5,"gain_db":-10}]}))
        ]}),
    );
    assert_eq!(
        read(&mut s, json!({"op":"get_parameter","address":warp}))["value"][0]["seconds"],
        2.
    );
    assert_eq!(
        read(&mut s, json!({"op":"get_parameter","address":pitch}))["value"],
        1.5
    );
    let gain = read(
        &mut s,
        json!({"op":"query","entity":"automation","filter":{"clip":"keys:take"}}),
    );
    assert!(gain["items"][0]["beat"].is_number());
    save(
        &mut s,
        json!({"op":"edit_curves","changes":[
            {"action":"add_source","source":{"id":"rise","length":2,"points":[
                {"id":"p","beat":0,"value":0},{"id":"q","beat":2,"value":1}]}},
            {"action":"add_instance","instance":{"id":"pitch","source":"rise","start":2,"length":4,
                "target":pitch,"transform":{"id":"scale","from":-12,"to":12}}}
        ]}),
    );
    assert_eq!(
        read(
            &mut s,
            json!({"op":"get_parameter","address":pitch,"beat":3})
        )["value"],
        -6.
    );
    save(
        &mut s,
        update(json!({"warp_edit":{"action":"delete","id":"first"}})),
    );
    assert!(take(&s).edits.warp.is_empty());
    save(&mut s, update(json!({"length":5,"stretch_ratio":1.5})));
    close(s.project().unwrap().tracks[0].clips[0].length, 5.);
    close(take(&s).output_seconds(), take(&s).duration_seconds * 1.5);
}

#[test]
fn invalid_units_ids_ranges_and_conflicts_leave_no_partial_edits() {
    let (mut s, _dir) = fixture();
    let before = s.doc.source.clone();
    for fields in [
        json!({"pitch_semitones":48.01}),
        json!({"stretch_ratio":0}),
        json!({"stretch_ratio":17}),
        json!({"warp":[{"id":"a","seconds":1,"source_seconds":0.01}]}),
        json!({"warp":[{"id":"a","seconds":2,"source_seconds":1},{"id":"b","seconds":3,"source_seconds":0.5}]}),
        json!({"warp":[{"id":"a","seconds":1,"source_seconds":1},{"id":"a","seconds":2,"source_seconds":2}]}),
        json!({"warp":[],"warp_edit":{"action":"delete","id":"a"}}),
        json!({"warp_edit":{"action":"update","id":"unknown","seconds":1}}),
        json!({"warp_edit":{"action":"delete","id":"a","seconds":2}}),
        json!({"warp_edit":{"action":"add","id":"art","seconds":1,"beat":3,"source_seconds":1}}),
        json!({"warp_edit":{"action":"add","id":"art","seconds":1,"source_frame":51200,"source_seconds":1}}),
        json!({"warp_edit":{"action":"add","id":"art","seconds":1,"source_frame":48000}}),
        json!({"warp_edit":{"action":"add","id":"a","seconds":1,"source_seconds":1}}),
        json!({"warp_edit":{"action":"add","id":"new","seconds":-1,"source_seconds":-1}}),
        json!({"clip":"midi","stretch_ratio":2}),
        json!({"action":"slip","offset_seconds":2,"pitch_semitones":1}),
    ] {
        let cmd = update(fields);
        let reply = send(
            &mut s,
            json!({"op":"transaction","edits":[setup(false),cmd]}),
        );
        assert_eq!(reply["ok"], false, "{cmd} {reply}");
    }
    for args in [
        json!({"source_frame":0}),
        json!({"clip":"keys:take","beat":0}),
        json!({"clip":"keys:take","beat":2,"local_seconds":0}),
        json!({"clip":"keys:take","source_seconds":0}),
        json!({"clip":"keys:plain","source_frame":0}),
        json!({"clip":"keys:midi","beat":2}),
    ] {
        let mut cmd = args;
        cmd["op"] = json!("convert_time");
        assert!(s.execute(serde_json::from_value(cmd).unwrap()).is_err());
    }
    assert!(s.undo.is_empty());
    assert_eq!(s.doc.source, before);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
}
