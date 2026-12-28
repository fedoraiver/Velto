//! Project and placeholder bytes only. No media reader, device or playback.
use super::*;

const PROJECT: &str = r#"velto 1 id demo
title "Cuts"
meter 4/4
tempo 120
bars 16
media mic "original.mock" frames 480000 48000 // source
track a "Left"
  media_clip take 1:3 mic 1 4 x_vendor keep-me gain_db -3 fade_in_seconds 0.25 fade_out_seconds 0.5 envelope q:0:-12:linear,r:2:0:hold // placement
  media_clip b 3:1 mic 3 3
end
track b "Right"
  media_clip take 1:1 mic 0 1
end
finish"#;

fn fixture() -> (Session, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    fs::write(&path, PROJECT.replace('\n', "\r\n")).unwrap();
    fs::write(dir.path().join("original.mock"), b"opaque original").unwrap();
    let session = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(session.doc.error, None);
    (session, dir)
}

fn read(s: &mut Session, q: Value) -> Value {
    s.execute(serde_json::from_value(q).unwrap()).unwrap()
}

fn first(s: &Session) -> &crate::model::Clip {
    &s.project().unwrap().tracks[0].clips[0]
}

#[test]
fn committed_source_and_placement_events_are_distinct_and_exclude_paths() {
    let (mut s, _dir) = fixture();
    let events = |s: &mut Session| {
        read(
            s,
            json!({"op":"get_changes","since":0,"topics":["clip","media"]}),
        )["events"]
            .clone()
    };
    let edits = json!([
        {"op":"edit_media","action":"relink","id":"mic","path":"private.mock"},
        {"op":"edit_clip","action":"crossfade","track":"a","clip":"take","other_clip":"b","shape":"linear"}
    ]);
    let before = events(&mut s);
    assert_eq!(
        send(&mut s, json!({"op":"preview_transaction","edits":edits}))["ok"],
        true
    );
    assert_eq!(events(&mut s), before);
    save(&mut s, json!({"op":"transaction","edits":edits}));
    let events = events(&mut s);
    let added = &events.as_array().unwrap()[before.as_array().unwrap().len()..];
    assert_eq!(added.len(), 2);
    assert_eq!(added[0]["topic"], "media");
    assert_eq!(added[0]["data"]["ids"], json!(["mic"]));
    assert_eq!(added[1]["topic"], "clip");
    assert_eq!(added[1]["data"]["ids"], json!(["a:take", "a:b"]));
    assert_eq!(added[0]["change_id"], added[1]["change_id"]);
    assert!(!events.to_string().contains(".mock"));
}

#[test]
fn trim_reopen_restore_slip_and_reverse_preserve_frame_bounds_and_original() {
    let (mut s, dir) = fixture();
    let original = first(&s).clone();
    save(
        &mut s,
        json!({"op":"edit_clip","action":"trim","track":"a","clip":"a:take","start":4,"end":8}),
    );
    let mut reopened = Session::open(s.path.clone(), dir.path().join("second.json"));
    assert!(reopened.undo.is_empty());
    let s = &mut reopened;
    assert_eq!(
        first(s).media.as_ref().unwrap().edits.envelope[0].seconds,
        -1.
    );
    save(
        s,
        json!({"op":"edit_clip","action":"trim","track":"a","clip":"take","start":2,"end":10}),
    );
    assert_eq!(first(s).media, original.media);
    assert_eq!(first(s).uid, original.uid);
    let before = s.doc.source.clone();
    save(
        s,
        json!({"op":"edit_clip","action":"slip","track":"a","clip":"a:take","offset_frames":96001}),
    );
    let placement = first(s);
    assert_eq!(
        (placement.start, placement.length),
        (original.start, original.length)
    );
    let source = &s.project().unwrap().media[0];
    assert_eq!(
        placement.media.as_ref().unwrap().frame_range(source),
        Some(96001..288001)
    );
    assert_eq!(
        read(
            s,
            json!({"op":"query","entity":"clips","filter":{"uid":"a:take"}})
        )["items"][0]["source_frames"],
        json!({"start":96001,"end":288001})
    );
    save(s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    save(
        s,
        json!({"op":"edit_clip","action":"update","track":"a","clip":"take","reverse":true}),
    );
    let reversed = first(s).media.clone();
    save(
        s,
        json!({"op":"edit_clip","action":"trim","track":"a","clip":"take","start":3,"end":8}),
    );
    assert_eq!(first(s).media.as_ref().unwrap().offset_seconds, 2.);
    save(
        s,
        json!({"op":"edit_clip","action":"trim","track":"a","clip":"take","start":2,"end":10}),
    );
    assert_eq!(first(s).media, reversed);
    save(
        s,
        json!({"op":"edit_clip","action":"split","track":"a","clip":"take","at":5}),
    );
    let p = s.project().unwrap();
    let c = &p.tracks[0].clips;
    let a = c[0].media.as_ref().unwrap();
    let b = c[1].media.as_ref().unwrap();
    assert_eq!(a.frame_range(&p.media[0]), Some(168000..240000));
    assert_eq!(b.frame_range(&p.media[0]), Some(48000..168000));
    assert_eq!(
        (a.edits.fade_out_seconds, b.edits.fade_in_seconds),
        (0., 0.)
    );
    assert_eq!(b.edits.envelope[0].seconds, -1.5);
    assert_ne!(c[0].uid, c[1].uid);
    assert_eq!(c[0].uid, "a:take");
    let right = c[1].uid.clone();
    let left = a.clone();
    save(
        s,
        json!({"op":"set_parameter","address":format!("clip:{right}:gain_db"),"value":-9}),
    );
    assert_eq!(first(s).media.as_ref().unwrap(), &left);
    assert_eq!(s.doc.source.matches("x_vendor keep-me").count(), 2);
    assert!(s.doc.source.contains("// placement\r\n"));
    assert_eq!(
        fs::read(dir.path().join("original.mock")).unwrap(),
        b"opaque original"
    );
}

#[test]
fn crossfade_preview_atomic_rollback_and_conflicts_touch_neither_source_nor_history() {
    let (mut s, dir) = fixture();
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    let edits = json!([
        {"op":"edit_clip","action":"slip","track":"a","clip":"a:take","offset_seconds":0.25},
        {"op":"edit_clip","action":"crossfade","track":"a","clip":"a:take","other_clip":"a:b"},
        {"op":"set_parameter","address":"clip:a:b:reverse","value":true}
    ]);
    let preview = send(&mut s, json!({"op":"preview_transaction","edits":edits}));
    assert_eq!(preview["ok"], true, "{preview}");
    let clips = &preview["result"]["project"]["tracks"][0]["clips"];
    assert_eq!(clips[0]["media"]["fade_out_seconds"], 1.);
    assert_eq!(clips[1]["media"]["fade_in_seconds"], 1.);
    assert_eq!(clips[0]["media"]["fade_out_shape"], "equal_power");
    assert_eq!(clips[1]["media"]["fade_in_shape"], "equal_power");
    assert_eq!(clips[1]["media"]["reverse"], true);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    assert!(s.undo.is_empty());
    for invalid in [
        json!({"op":"edit_clip","action":"slip","track":"a","clip":"b","start":2,"offset_seconds":0}),
        json!({"op":"edit_clip","action":"slip","track":"a","clip":"b","offset_frames":336001}),
        json!({"op":"edit_clip","action":"update","track":"a","clip":"b","duration_frames":0}),
        json!({"op":"edit_clip","action":"update","track":"a","clip":"b","offset_frames":1,"offset_seconds":1}),
        json!({"op":"edit_clip","action":"update","track":"a","clip":"b","fade_in_seconds":-1}),
        json!({"op":"edit_clip","action":"trim","track":"a","clip":"take","start":0,"end":10}),
        json!({"op":"edit_clip","action":"crossfade","track":"a","clip":"b","other_clip":"take"}),
        json!({"op":"edit_clip","action":"update","track":"a","clip":"b","envelope":[{"id":"p","seconds":1,"gain_db":0},{"id":"p","seconds":2,"gain_db":0}]}),
        json!({"op":"set_parameter","address":"clip:a:b:gain_db","value":18}),
        json!({"op":"set_parameter","address":"clip:a:b:gain_db","record_at":4,"value":-7}),
        json!({"op":"set_parameter","address":"clip:a:b:reverse","value":1}),
        json!({"op":"edit_media","action":"relink","id":"mic","path":"changed.mock","frames":12,"sample_rate":48000}),
    ] {
        let mut failed = edits.clone();
        failed.as_array_mut().unwrap().push(invalid.clone());
        let result = send(&mut s, json!({"op":"transaction","edits":failed}));
        assert_eq!(result["ok"], false, "{invalid} {result}");
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty());
        assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    }
    save(&mut s, json!({"op":"transaction","edits":edits}));
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.doc.source, preview["result"]["source"]);
    assert_eq!(
        send(
            &mut s,
            json!({"op":"transaction","revision":revision,"edits":edits})
        )["code"],
        "conflict"
    );
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    fs::write(&s.path, "another editor").unwrap();
    for op in ["preview_transaction", "transaction"] {
        assert_eq!(
            send(&mut s, json!({"op":op,"edits":edits}))["code"],
            "conflict"
        );
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "another editor");
    assert_eq!(
        fs::read(dir.path().join("original.mock")).unwrap(),
        b"opaque original"
    );
}

#[test]
fn discover_record_and_link_clip_parameters_across_moves_without_changing_copies() {
    let (mut s, _dir) = fixture();
    let address = "clip:a:take:gain_db";
    let rows = read(
        &mut s,
        json!({"op":"query","entity":"parameters","filter":{"clip":"a:take"}}),
    );
    assert_eq!(rows["total"], 12);
    let catalog = crate::api::describe();
    let edit = catalog["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "edit_clip")
        .unwrap();
    let properties = &edit["inputSchema"]["properties"];
    assert!(
        properties["action"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "slip")
    );
    assert!(
        properties["action"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "crossfade")
    );
    for row in rows["items"].as_array().unwrap() {
        let found = read(
            &mut s,
            json!({"op":"get_parameter","address":row["address"]}),
        );
        assert_eq!(found["parameter"], *row);
        assert_eq!(found["value"], row["value"]);
        assert!(properties.get(row["key"].as_str().unwrap()).is_some());
    }
    let value = |s: &mut Session, b: f64| {
        read(s, json!({"op":"get_parameter","address":address,"beat":b}))["value"].clone()
    };
    assert_eq!(value(&mut s, 4.), -6.);
    save(
        &mut s,
        json!({"op":"transaction","edits":[
            {"op":"set_parameter","address":address,"record_at":4,"value":-7},
            {"op":"set_parameter","address":address,"record_at":4,"value":-5},
            {"op":"set_parameter","address":"clip:a:take:fade_in_shape","value":"s_curve"},
            {"op":"edit_automation","address":address,"action":"update","point_id":"r","value":-2},
            {"op":"edit_clip","action":"duplicate","track":"a","clip":"take","start":16}
        ]}),
    );
    let points = read(
        &mut s,
        json!({"op":"query","entity":"automation","filter":{"address":address}}),
    );
    assert_eq!(points["total"], 3);
    assert_eq!(points["items"][1]["seconds"], 1.);
    assert_eq!(value(&mut s, 4.), -5.);
    assert_eq!(first(&s).media.as_ref().unwrap().edits.gain_db, -3.);
    let copy = s.project().unwrap().tracks[0].clips[2].clone();
    assert_eq!(copy.media, first(&s).media);
    assert_ne!(copy.uid, "a:take");
    let changes = json!([
        {"action":"add_source","source":{"id":"rise","length":2,"points":[
            {"id":"p","beat":0,"value":0},{"id":"q","beat":2,"value":1}]}},
        {"action":"add_instance","instance":{"id":"g","source":"rise","start":2,"length":4,"target":address,
            "transform":{"id":"tg","from":-20,"to":0}}},
        {"action":"add_instance","instance":{"id":"f","source":"rise","start":2,"length":4,"target":"clip:a:take:fade_out_shape",
            "transform":{"id":"tf","from":0,"to":2}}},
        {"action":"add_instance","instance":{"id":"rev","source":"rise","start":2,"length":4,"target":"clip:a:take:reverse",
            "transform":{"id":"tr","from":0,"to":1}}}
    ]);
    save(&mut s, json!({"op":"edit_curves","changes":changes}));
    save(
        &mut s,
        json!({"op":"transaction","edits":[
            {"op":"edit_clip","action":"update","track":"a","clip":"take","target_track":"b","gain_db":-9},
            {"op":"edit_automation","address":address,"action":"delete","point_id":"q"}
        ]}),
    );
    assert_eq!(value(&mut s, 4.), -10.);
    assert_eq!(value(&mut s, 7.), -2.);
    assert_eq!(
        read(
            &mut s,
            json!({"op":"sample_curve","address":address,"beat":4})
        )["value"],
        -10.
    );
    assert_eq!(
        read(
            &mut s,
            json!({"op":"get_parameter","address":"clip:a:take:reverse","beat":6})
        )["value"],
        true
    );
    assert_eq!(
        read(
            &mut s,
            json!({"op":"get_parameter","address":"clip:a:take:fade_out_shape","beat":6})
        )["value"],
        "s_curve"
    );
    let query = read(
        &mut s,
        json!({"op":"query","entity":"curve_instances","filter":{"track":"b"}}),
    );
    assert_eq!(query["total"], 3);
    let p = s.project().unwrap();
    assert_eq!(p.tracks[1].clips[1].uid, "a:take");
    assert_eq!(p.tracks[0].clips[1].media, copy.media);
    assert_eq!(
        p.tracks[1].clips[0].media.as_ref().unwrap().edits.gain_db,
        0.
    );
}

#[test]
fn trusted_worker_separates_metadata_reads_from_batch_writes_and_denies_raw_reads() {
    use sha2::{Digest, Sha256};
    use std::time::{Duration, Instant};
    let (mut s, dir) = fixture();
    let script = r#"def run(ctx, mode):
    address = "clip:a:take:gain_db"
    if mode == "raw":
        from velto_sdk import _read
        return _read("parameter/get", {"address":address})
    if mode == "observe":
        return [e.data for e in ctx.events.read(since=0, topics=["clip", "media"]).events]
    if mode == "read":
        return [ctx.project.tracks[0].clips[0].media.gain_db, ctx.get_parameter(address, beat=4).value]
    if mode == "map":
        point = ctx.convert_time(clip="a:take", source_frame=72000)
        return [point.local_seconds, ctx.get_parameter("clip:a:take:pitch_semitones").value]
    if "project.read" not in ctx.capabilities:
        assert "project" not in ctx
        try:
            ctx.get_parameter(address)
        except PermissionError:
            pass
        else:
            raise AssertionError("Read without project.read")
    with ctx.transaction() as tx:
        tx.edit_clip("a", "slip", clip="a:take", offset_frames=24000)
        tx.edit_clip("a", "update", clip="a:take", pitch_semitones=3.5, stretch_ratio=1.5,
                     warp_edit=dict(action="add", id="hit", seconds=2, source_frame=72000))
        tx.set_parameter("clip:a:b:gain_db", -7)
        tx.edit_media("add", "new", path="not-checked.mock", sample_rate=48000, frames=48000)
        tx.edit_clip("b", "add", start=5, media_id="new", offset_frames=240, duration_frames=24000)
"#;
    fs::write(dir.path().join("worker_test.py"), script).unwrap();
    let action = |id: &str, permissions: &[&str]| {
        json!({"id":id,"name":id,"description":"Edit placement metadata",
        "inputSchema":{"type":"object","properties":{"mode":{"type":"string"}},"required":["mode"]},
        "permissions":permissions,"timeout_ms":30000,"path":"worker_test.py","sha256":format!("{:x}",Sha256::digest(script))})
    };
    let manifest = dir.path().join("actions.json");
    fs::write(
        &manifest,
        json!({"actions":[action("user.read",&["project.read"]),
        action("user.events",&["events.read"]),action("user.write",&["project.write"])]})
        .to_string(),
    )
    .unwrap();
    s.trust_actions(manifest).unwrap();
    let invoke = |s: &mut Session, id: &str, mode: &str, preview: bool| {
        let job = read(
            s,
            json!({"op":"execute_action","id":id,"arguments":{"mode":mode},"preview":preview}),
        );
        let deadline = Instant::now() + Duration::from_secs(35);
        loop {
            s.poll_automation();
            let task =
                read(s, json!({"op":"get_actions_status","job":job["job"]}))["tasks"][0].clone();
            if task["state"] != "running" {
                break task;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let before = s.doc.source.clone();
    let result = invoke(&mut s, "user.read", "read", false);
    assert_eq!(result["result"], json!([-3., -6.]), "{result}");
    // Only event or project readers have a request pipe. Exercise the engine's
    // method-level guard with an open pipe but without a project read grant.
    let denied = invoke(&mut s, "user.events", "raw", false);
    assert!(
        denied["error"]
            .as_str()
            .unwrap()
            .contains("permission denied"),
        "{denied}"
    );
    assert_eq!(invoke(&mut s, "user.read", "edit", true)["code"], "denied");
    let preview = invoke(&mut s, "user.write", "edit", true);
    assert_eq!(
        preview["edits"].as_array().map(Vec::len),
        Some(5),
        "{preview}"
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    assert!(s.undo.is_empty());
    let commit = invoke(&mut s, "user.write", "edit", false);
    assert_eq!(commit["state"], "completed", "{commit}");
    assert_eq!(
        invoke(&mut s, "user.read", "map", false)["result"],
        json!([2., 3.5])
    );
    let observed = invoke(&mut s, "user.events", "observe", false);
    let events = observed["result"].as_array().unwrap();
    assert!(events.len() >= 2, "{observed}");
    assert!(
        events
            .iter()
            .all(|data| *data == json!({"revision":data["revision"]}) && data["revision"].is_u64())
    );
    assert_eq!(first(&s).media.as_ref().unwrap().offset_seconds, 0.5);
    assert_eq!(
        s.project().unwrap().tracks[1].clips[1]
            .media
            .as_ref()
            .unwrap()
            .duration_seconds,
        0.5
    );
    assert_eq!(s.undo.len(), 1);
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    assert_eq!(
        fs::read(dir.path().join("original.mock")).unwrap(),
        b"opaque original"
    );
}
