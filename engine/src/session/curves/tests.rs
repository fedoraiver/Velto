//! Project and worker messages only. No stream, device events or rendering.
use super::super::{Outcome, Session};
use super::*;
use std::fs;
#[path = "chain_tests.rs"]
mod chain_tests;
#[path = "io_tests.rs"]
mod io_tests;

const SOURCE: &str = r#"velto 1 id song
title "Shapes"
meter 4/4
tempo 120
bars 4
track keys "Keys"
  gain -4
  point gain old 1 -10 hold  // keep this
  clip melody 2:1 notes
end
pattern notes 1
  note 1:2 C4 1 80
  note 1:2 E4 1 94
end
meter_point six 2 6/8
finish"#;
const CC1: &str = "midi:keys:1:cc:1";
const CC11: &str = "midi:keys:1:cc:11";
const REVERB: &str = "mock:keys:reverb";

fn session() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shapes.velto");
    fs::write(&path, SOURCE.replace('\n', "\r\n")).unwrap();
    let s = Session::open(path, dir.path().join("settings.json"));
    assert!(s.doc.error.is_none(), "{:?}", s.doc.error);
    (dir, s)
}

fn run(s: &mut Session, request: Value) -> Outcome<Value> {
    s.execute(serde_json::from_value(request).unwrap())
}

fn edit(s: &mut Session, changes: Value) -> Outcome<Value> {
    run(
        s,
        json!({"op":"edit_curves","revision":s.doc.revision,"changes":changes}),
    )
}

fn sample(s: &mut Session, address: &str, beat: f64) -> Value {
    run(
        s,
        json!({"op":"sample_curve","address":address,"beat":beat}),
    )
    .unwrap()
}

fn place(id: &str, target: &str, from: i32, to: i32) -> Value {
    json!({"action":"add_instance","instance":{"id":id,"source":"rise","start":2,"length":6,
        "target":target,"transform":{"id":format!("map_{id}"),"from":from,"to":to}}})
}

fn shared() -> Value {
    json!([
        {"action":"add_source","source":{"id":"rise","length":2,
            "points":[{"id":"a","beat":0,"value":0},{"id":"b","beat":2,"value":1}]}},
        place("modulation",CC1,20,110),place("expression",CC11,45,125),place("wet",REVERB,30,10)
    ])
}

#[test]
fn one_shape_three_mappings_independent_ranges_detach_and_reopen() {
    let (dir, mut s) = session();
    edit(&mut s, shared()).unwrap();
    for (target, expected) in [
        (CC1, [20., 65., 110.]),
        (CC11, [45., 85., 125.]),
        (REVERB, [30., 20., 10.]),
    ] {
        for (beat, y) in [2., 5., 8.].into_iter().zip(expected) {
            let result = sample(&mut s, target, beat);
            assert_eq!(result["value"], y);
            assert_eq!(result["source"], "rise");
            assert_eq!(result["local_beat"], (beat - 2.) / 3.);
        }
    }
    assert_eq!(sample(&mut s, CC1, 5.)["seconds"], 2.25);
    assert!(sample(&mut s, CC11, 9.)["value"].is_null());
    edit(
        &mut s,
        json!([{"action":"update_instance","id":"expression","from":25,"to":95}]),
    )
    .unwrap();
    assert_eq!(sample(&mut s, CC11, 5.)["value"], 60.);
    assert_eq!(sample(&mut s, CC1, 5.)["value"], 65.);
    assert_eq!(sample(&mut s, REVERB, 5.)["value"], 20.);
    edit(&mut s,json!([
        {"action":"detach","id":"expression","source":"copy"},
        {"action":"replace_range","source":"rise","start":0,"end":2,
            "points":[{"id":"a","beat":0,"value":1,"curve":"hold"},{"id":"b","beat":2,"value":0}]}
    ])).unwrap();
    let path = s.path.clone();
    let curves = s.project().unwrap().curves.clone();
    assert!(
        s.doc
            .source
            .contains("  point gain old 1 -10 hold  // keep this\r\n")
    );
    assert!(!s.doc.source.replace("\r\n", "").contains('\n'));
    drop(s);
    let mut reopened = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(reopened.project().unwrap().curves, curves);
    assert_eq!(sample(&mut reopened, CC11, 5.)["value"], 60.);
    assert_eq!(sample(&mut reopened, CC1, 5.)["value"], 110.);
    assert_eq!(sample(&mut reopened, REVERB, 5.)["value"], 10.);
    let page = run(
        &mut reopened,
        json!({"op":"query","entity":"curve_instances","filter":{"target":CC11}}),
    )
    .unwrap();
    assert_eq!(page["items"][0]["transform"]["id"], "map_expression");
    assert_eq!(page["items"][0]["source"], "copy");
    let points = run(
        &mut reopened,
        json!({"op":"query","entity":"curve_points","filter":{"source":"copy"}}),
    )
    .unwrap();
    assert_eq!(points["items"][0]["id"], "a");
    assert_eq!(points["total"], 2);
}

#[test]
fn unreferenced_sources_survive_detach_delete_and_reopen_for_reuse() {
    let (dir, mut s) = session();
    edit(&mut s, shared()).unwrap();
    assert_eq!(s.project().unwrap().curves.instances_for("rise").count(), 3);
    let original = s.project().unwrap().curves.source("rise").unwrap().clone();
    edit(
        &mut s,
        json!([
            {"action":"delete_instance","id":"modulation"},
            {"action":"delete_instance","id":"expression"},
            {"action":"detach","id":"wet","source":"private"}
        ]),
    )
    .unwrap();
    let saved = s.doc.source.clone();
    assert!(edit(&mut s, json!([{"action":"delete_source","id":"private"}])).is_err());
    assert_eq!(s.doc.source, saved);
    edit(&mut s, json!([{"action":"delete_instance","id":"wet"}])).unwrap();
    let path = s.path.clone();
    drop(s);
    let mut reopened = Session::open(path, dir.path().join("settings.json"));
    let curves = &reopened.project().unwrap().curves;
    assert_eq!(curves.source("rise"), Some(&original));
    assert_eq!(curves.sources.len(), 2);
    assert!(curves.instances.is_empty());
    let page = run(
        &mut reopened,
        json!({"op":"query","entity":"curve_sources"}),
    )
    .unwrap();
    assert_eq!(page["total"], 2);
    edit(&mut reopened, json!([place("again", CC11, 0, 126)])).unwrap();
    let page = run(
        &mut reopened,
        json!({"op":"query","entity":"curve_instances","filter":{"source":"rise"}}),
    )
    .unwrap();
    assert_eq!(page["items"][0]["id"], "again");
    assert_eq!(sample(&mut reopened, CC11, 5.)["value"], 63.);
}

#[test]
fn native_units_switches_velocity_onsets_and_legacy_fallback() {
    let (_dir, mut s) = session();
    let mut changes = shared();
    let gain = "track:keys:gain";
    let pan = "track:keys:pan";
    let pressure = "midi:keys:16:channel_pressure";
    let bend = "midi:keys:16:pitch_bend";
    let sustain = "midi:keys:16:cc:64";
    let velocity = "track:keys:velocity";
    changes.as_array_mut().unwrap().extend([
        place("gain", gain, -12, 0),
        place("pan", pan, -1, 1),
        place("press", pressure, 0, 127),
        place("bend", bend, -8192, 8191),
        place("pedal", sustain, 0, 127),
        place("vel", velocity, 1, 127),
    ]);
    edit(&mut s, changes).unwrap();
    for (address, beat, y) in [
        (gain, 0., -4.),
        (gain, 1., -10.),
        (gain, 5., -6.),
        (gain, 9., -10.),
        (pan, 5., 0.),
        (sustain, 7.99, 0.),
        (sustain, 8., 127.),
        (pressure, 5., 64.),
        (bend, 2., -8192.),
        (bend, 8., 8191.),
    ] {
        assert_eq!(sample(&mut s, address, beat)["value"], y);
    }
    assert_eq!(
        run(
            &mut s,
            json!({"op":"get_parameter","address":gain,"beat":5})
        )
        .unwrap()["value"],
        -6.
    );
    let notes = s.project().unwrap().tracks[0].clips[0].notes.clone();
    for n in &notes {
        let sample = run(
            &mut s,
            json!({"op":"sample_curve","address":velocity,"note_id":n.id}),
        )
        .unwrap();
        assert_eq!(sample["beat"], 5.);
        assert_eq!(sample["value"], 64);
    }
    assert_eq!(s.project().unwrap().tracks[0].clips[0].notes, notes);
    for bad in [
        json!({"address":velocity,"beat":2}),
        json!({"address":velocity,"note_id":"missing"}),
        json!({"address":pan,"beat":23}),
        json!({"address":CC1,"note_id":"x"}),
    ] {
        assert!(run(&mut s, crate::model::command("sample_curve", bad).unwrap()).is_err());
    }
}

#[test]
fn track_and_clip_parameters_reject_note_specific_queries_and_bindings() {
    let text = SOURCE
        .replace("track keys", "media file \"missing.mock\" 1\ntrack keys")
        .replace(
            "  clip melody",
            "  media_clip take 1:1 file 0 1\n  clip melody",
        );
    let project = crate::format::parse(&text).unwrap();
    let id = &project.tracks[0]
        .clips
        .iter()
        .flat_map(|c| &c.notes)
        .next()
        .unwrap()
        .id;
    for address in ["track:keys:pan", "clip:keys:take:pitch_semitones"] {
        let read = |note_id| {
            super::sample(
                &project,
                1,
                CurveQuery {
                    address: address.into(),
                    beat: Some(0.),
                    note_id,
                },
            )
        };
        assert_eq!(read(None).unwrap()["value"], 0.);
        assert!(read(Some(id.clone())).is_err(), "{address}");
        let text = text.replace(
            "finish",
            &format!(
                "curve_source shape 1\ncurve_point shape p 0 0 hold\n\
             curve_instance i shape note {id} {address} map 0 1\nfinish"
            ),
        );
        assert!(
            crate::format::parse(&text)
                .unwrap_err()
                .contains("note expression")
        );
    }
}

#[test]
fn long_stroke_preview_cancel_commit_undo_redo_and_conflict() {
    let (_dir, mut s) = session();
    edit(&mut s, shared()).unwrap();
    let before = s.doc.source.clone();
    let rev = s.doc.revision;
    let points: Vec<_> = (0..=9000)
        .map(|n| json!({"id":format!("n{n}"),"beat":n as f64/4500.,"value":n%2}))
        .collect();
    let edits = json!([{"op":"edit_curves","changes":[
        {"action":"replace_range","source":"rise","start":0,"end":2,"points":points}
    ]}]);
    let preview = run(
        &mut s,
        json!({"op":"preview_transaction","revision":rev,"edits":edits}),
    )
    .unwrap();
    assert_eq!(preview["count"], 1);
    assert_eq!(
        preview["project"]["curves"]["sources"][0]["points"]
            .as_array()
            .unwrap()
            .len(),
        9001
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    assert_eq!((s.doc.revision, s.undo.len()), (rev, 1));
    let request = json!({"op":"transaction","revision":rev,"edits":edits});
    run(&mut s, request.clone()).unwrap();
    assert_eq!(s.doc.source, preview["source"].as_str().unwrap());
    assert_eq!((s.doc.revision, s.undo.len()), (rev + 1, 2));
    assert_eq!(run(&mut s, request).unwrap_err().0, "conflict");
    run(&mut s, json!({"op":"undo","revision":rev+1})).unwrap();
    assert_eq!(s.doc.source, before);
    run(&mut s, json!({"op":"redo","revision":rev+2})).unwrap();
    assert_eq!(s.doc.source, preview["source"].as_str().unwrap());
    fs::write(&s.path, "external").unwrap();
    assert_eq!(
        edit(&mut s, json!([{"action":"delete_instance","id":"wet"}]))
            .unwrap_err()
            .0,
        "conflict"
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "external");
}

#[test]
fn invalid_edits_leave_disk_and_history_unchanged() {
    let (_dir, mut s) = session();
    let before = s.doc.source.clone();
    for invalid in [
        place("clash", CC1, 10, 20),
        place("wet", "track:keys:pan", 0, 1),
        place("other", "midi:other:1:cc:11", 0, 127),
        place("x", "midi:keys:1:pitch_bend", -8193, 0),
        place("v", "track:keys:velocity", 0, 127),
        place("bus", "mock:keys:param", 0, 101),
        json!({"action":"update_instance","id":"wet","length":21}),
        json!({"action":"update_instance","id":"expression","from":35.5}),
        json!({"action":"update_instance","id":"modulation","target":"midi:keys:1:cc:1\nfinish"}),
        json!({"action":"delete_source","id":"rise"}),
        json!({"action":"detach","id":"expression","source":"bad\nfinish"}),
        json!({"action":"replace_range","source":"rise","start":0,"end":2,"points":[
            {"id":"a","beat":0,"value":0,"curve":"bezier","handles":[[2,0],[1,1]]},{"id":"b","beat":2,"value":1}]}),
    ] {
        let mut changes = shared();
        changes.as_array_mut().unwrap().push(invalid.clone());
        assert!(edit(&mut s, changes).is_err(), "{invalid}");
    }
    let mut duplicate = shared();
    duplicate[2]["instance"]["transform"]["id"] = json!("map_wet");
    assert!(edit(&mut s, duplicate).is_err());
    let bad = json!({"op":"transaction","revision":s.doc.revision,"edits":[
        {"op":"set_tempo","tempo":90},{"op":"edit_curves","changes":[{"action":"delete_source","id":"missing"}]}]});
    assert!(run(&mut s, bad).is_err());
    assert_eq!(s.doc.source, before);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    assert!(s.undo.is_empty());

    // The later meter point extends the project to 22 beats. Touching
    // instances share a beat without making their values ambiguous.
    let mut changes = shared();
    let mut tail = place("tail", CC1, 0, 127);
    tail["instance"]["start"] = json!(8);
    tail["instance"]["length"] = json!(14);
    changes.as_array_mut().unwrap().push(tail);
    edit(&mut s, changes).unwrap();
    assert_eq!(sample(&mut s, CC1, 8.)["value"], 0.);
    assert_eq!(sample(&mut s, CC1, 22.)["value"], 127.);
    let saved = s.doc.source.clone();
    let rev = s.doc.revision;
    assert!(
        run(
            &mut s,
            json!({"op":"edit_time_map","revision":rev,
        "changes":[{"action":"update","id":"six","meter":[4,4]}]})
        )
        .is_err()
    );
    assert_eq!(s.doc.revision, rev);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), saved);
}

#[test]
fn patches_only_change_affected_rows_and_keep_boundary_handles() {
    let (_dir, mut s) = session();
    let text = s.doc.source.replace(
        "finish",
        concat!(
            "curve_source rise 2.000  // shape\r\n",
            "curve_point rise b 2.0 1.0 linear // untouched\r\n",
            "  curve_point rise a 0 0 bezier 0 1 1 0 // handle\r\n",
            "curve_instance wet rise 0 4 mock:keys:reverb scale 30 10\r\nfinish"
        ),
    );
    let revision = s.doc.revision;
    run(
        &mut s,
        json!({"op":"apply","revision":revision,"source":text}),
    )
    .unwrap();
    let old = s.project().unwrap().curves.clone();
    let changes = json!([{"action":"replace_range","source":"rise","start":0.5,"end":1.5,
        "points":[{"id":"m","beat":0.5,"value":1,"curve":"hold"}]}]);
    edit(&mut s, changes.clone()).unwrap();
    let saved = s.doc.source.clone();
    assert!(saved.contains(
        "curve_source rise 2.000  // shape\r\ncurve_point rise b 2.0 1.0 linear // untouched\r\n"
    ));
    assert!(saved.contains(" // handle\r\n"));
    let rev = s.doc.revision;
    edit(&mut s, changes).unwrap();
    assert_eq!(s.doc.revision, rev);
    assert_eq!(s.doc.source, saved);
    let parsed = crate::format::parse(&saved).unwrap();
    for beat in [0.25, 0.99, 3., 3.5, 4.] {
        assert!(
            (parsed.curves.at(REVERB, beat).unwrap() - old.at(REVERB, beat).unwrap()).abs() < 1e-9
        );
    }
    edit(
        &mut s,
        json!([{"action":"delete_instance","id":"wet"},{"action":"delete_source","id":"rise"}]),
    )
    .unwrap();
    assert!(s.doc.source.contains("// handle\r\n"));
    assert!(s.doc.source.contains("// untouched\r\n"));
    assert!(s.project().unwrap().curves.sources.is_empty());
}

#[test]
fn scripts_require_separate_read_and_write_grants_for_curves() {
    use sha2::{Digest, Sha256};
    use std::time::{Duration, Instant};
    let (dir, mut s) = session();
    edit(&mut s, shared()).unwrap();
    let script = r#"def run(ctx, mode):
    if mode == "raw":
        from velto_sdk import _read
        return _read("curve/sample", {"address":"midi:keys:1:cc:1","beat":5})
    if mode == "read":
        return [ctx.project.curves.sources[0].id, ctx.sample_curve("midi:keys:1:cc:1", beat=5).value]
    if mode == "curve_io":
        data = [dict(id=f"p{i}", x=i / 200, y=i / 200) for i in range(201)]
        snapped = ctx.preview_curve_transform("quantize", data, y={"grid":{"kind":"levels","min":0,"max":1,"count":3}})
        samples = ctx.preview_curve_transform("resample", snapped.points, interval={"kind":"beats","step":0.5})
        steps = ctx.preview_curve_transform("staircase", samples.points)
        proposal = ctx.preview_curve_import({"format":"points","points":[[p.x,p.y] for p in steps.points]})
        text = ctx.export_curve(proposal.paths[0].source).text
        brush = ctx.preview_curve_import({"format":"preset","text":text})
        with ctx.transaction() as tx:
            tx.edit_curves(brush.changes)
        return [steps.interpolation, len(steps.points), brush.paths[0].source.id]
    if mode == "curve_file":
        return ctx.preview_curve_import({"format":"csv","path":"stroke.csv"}).paths[0].source.length
    if mode == "curve_save":
        return ctx.export_curve("rise", "csv", path="stroke.csv")
    if mode == "curve_raw":
        from velto_sdk import _read
        return _read("curve/export", {"source":"rise","format":"csv","path":"forbidden.csv"})
    if mode == "curve_denied":
        from velto_sdk import _read
        return _read("curve/transform", {"kind":"staircase","points":[]})
    if "project.read" not in ctx.capabilities:
        assert "project" not in ctx
    changes = [dict(action="update_instance", id="modulation", to=100),
               dict(action="set_chain", id="wet", chain=[
                   dict(id="flip", enabled=True, effect=dict(op="invert"))]),
               dict(action="save_preset", id="wet", preset="reverse")]
    if mode == "invoke":
        ctx.actions.invoke("velto.edit_curves", changes=changes)
    else:
        with ctx.transaction() as tx:
            tx.edit_curves(changes)
"#;
    fs::write(dir.path().join("curve.py"), script).unwrap();
    let action = |id: &str, permissions: &[&str]| {
        json!({"id":id,"name":id,"description":"Test curve permissions",
        "inputSchema":{"type":"object","properties":{"mode":{"type":"string"}},"required":["mode"]},
        "permissions":permissions,"timeout_ms":30000,"path":"curve.py","sha256":format!("{:x}",Sha256::digest(script))})
    };
    let manifest = dir.path().join("actions.json");
    fs::write(&manifest,json!({"actions":[action("user.read",&["project.read"]),action("user.events",&["events.read"]),
        action("user.write",&["project.write"]),action("user.invoke",&["project.write","actions.invoke"]),
        action("user.io",&["project.read","project.write","actions.invoke"]),
        action("user.files",&["project.read","files.read","files.write","actions.invoke"])]}).to_string()).unwrap();
    s.trust_actions(manifest).unwrap();
    let invoke = |s: &mut Session, id: &str, mode: &str, preview: bool| {
        let r = run(
            s,
            json!({"op":"execute_action","id":id,"arguments":{"mode":mode},"preview":preview}),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(35);
        loop {
            s.poll_automation();
            let task = run(s, json!({"op":"get_actions_status","job":r["job"]})).unwrap()["tasks"]
                [0]
            .clone();
            if task["state"] != "running" {
                break task;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let read = invoke(&mut s, "user.read", "read", false);
    let proposal = invoke(&mut s, "user.io", "curve_io", true);
    assert_eq!(
        proposal["result"],
        json!(["hold", 3, "shape_1"]),
        "{proposal}"
    );
    assert_eq!(proposal["edits"][0]["op"], "edit_curves");
    assert_eq!(
        invoke(&mut s, "user.io", "curve_save", false)["code"],
        "denied"
    );
    assert_eq!(
        invoke(&mut s, "user.files", "curve_save", true)["code"],
        "invalid"
    );
    assert!(!dir.path().join("stroke.csv").exists());
    for (action, mode) in [
        ("user.io", "curve_file"),
        ("user.files", "curve_raw"),
        ("user.events", "curve_denied"),
    ] {
        let task = invoke(&mut s, action, mode, false);
        assert!(
            task["error"]
                .as_str()
                .unwrap()
                .contains("permission denied"),
            "{task}"
        );
    }
    assert!(!dir.path().join("forbidden.csv").exists());
    let saved = invoke(&mut s, "user.files", "curve_save", false);
    assert_eq!(saved["state"], "completed", "{saved}");
    let loaded = invoke(&mut s, "user.files", "curve_file", false);
    assert_eq!(loaded["result"], 2., "{loaded}");
    assert_eq!(read["result"], json!(["rise", 65.]), "{read}");
    assert!(
        invoke(&mut s, "user.events", "raw", false)["error"]
            .as_str()
            .unwrap()
            .contains("permission denied")
    );
    assert_eq!(invoke(&mut s, "user.read", "edit", true)["code"], "denied");
    assert_eq!(
        invoke(&mut s, "user.read", "invoke", false)["code"],
        "denied"
    );
    let preview = invoke(&mut s, "user.write", "edit", true);
    assert_eq!(preview["edits"][0]["op"], "edit_curves", "{preview}");
    assert_eq!(s.undo.len(), 1);
    let committed = invoke(&mut s, "user.invoke", "invoke", false);
    assert_eq!(committed["state"], "completed", "{committed}");
    assert_eq!(sample(&mut s, CC1, 5.)["value"], 60.);
    assert_eq!(sample(&mut s, REVERB, 2.)["value"], 10.);
    assert_eq!(s.project().unwrap().curves.presets[0].id, "reverse");
    assert_eq!(s.undo.len(), 2);
}
