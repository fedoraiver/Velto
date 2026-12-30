use super::*;

const GAIN: &str = "track:keys:gain";
const PAN: &str = "track:keys:pan";

fn read(s: &mut Session, request: Value) -> Value {
    s.execute(serde_json::from_value(request).unwrap()).unwrap()
}

#[test]
fn mute_solo_direct_writes_and_actions_only_switch_the_target_track() {
    let (mut s, _dir) = session();
    save(
        &mut s,
        json!({"op":"execute_action","id":"velto.toggle_solo","selection":{"tracks":["keys","master"]}}),
    );
    let tracks = &s.project().unwrap().tracks;
    assert!(tracks.iter().all(|t| t.solo && !t.mute));
    assert!(!s.doc.source.contains("mute false"));
    let both = s.doc.source.clone();
    save(
        &mut s,
        json!({"op":"set_parameter","address":"track:keys:mute","value":true}),
    );
    let tracks = &s.project().unwrap().tracks;
    assert!(tracks[0].mute && !tracks[0].solo);
    assert!(tracks[1].solo && !tracks[1].mute);
    let muted = s.doc.source.clone();
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, both);
    let revision = s.doc.revision;
    let off = json!({"op":"set_track","track":"keys","mute":false});
    assert_eq!(send(&mut s, off)["ok"], true);
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.doc.source, both);
    save(&mut s, json!({"op":"redo"}));
    assert_eq!(s.doc.source, muted);
    save(
        &mut s,
        json!({"op":"set_track","track":"keys","solo":true,"pan":0.25}),
    );
    let tracks = &s.project().unwrap().tracks;
    assert!(tracks.iter().all(|t| t.solo && !t.mute));
    assert_eq!(tracks[0].pan, 0.25);
    save(
        &mut s,
        json!({"op":"set_parameter","address":"track:keys:solo","value":false}),
    );
    let tracks = &s.project().unwrap().tracks;
    assert!(!tracks[0].mute && !tracks[0].solo);
    assert!(tracks[1].solo && !tracks[1].mute);
}

#[test]
fn mute_solo_transaction_uses_edit_order_and_one_undo_step() {
    let (mut s, _dir) = session();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let edits = vec![
        json!({"op":"set_track","track":"keys","mute":true,"gain":-3}),
        json!({"op":"set_parameter","address":"track:keys:solo","value":true}),
        json!({"op":"set_parameter","address":"track:master:solo","value":true}),
        json!({"op":"set_track","track":"master","mute":true}),
    ];
    let preview = s.transaction(revision, edits.clone(), true).unwrap();
    let tracks = &preview["project"]["tracks"];
    assert_eq!(tracks[0]["mute"], false);
    assert_eq!(tracks[0]["solo"], true);
    assert_eq!(tracks[1]["mute"], true);
    assert_eq!(tracks[1]["solo"], false);
    assert_eq!(s.doc.source, original);
    s.transaction(revision, edits, false).unwrap();
    assert_eq!(s.doc.source, preview["source"]);
    assert_eq!(s.project().unwrap().tracks[0].gain_db, -3.);
    assert_eq!(s.undo.len(), 1);
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
    save(&mut s, json!({"op":"redo"}));
    assert_eq!(s.doc.source, preview["source"]);
}

#[test]
fn mute_solo_conflicting_request_never_commits_other_fields_or_edits() {
    let (mut s, _dir) = session();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    let conflict = json!({"op":"set_track","track":"keys","mute":true,"solo":true,"gain":-3});
    let edits = json!([{"op":"set_track","track":"master","pan":0.25}, conflict]);
    for request in [
        conflict,
        json!({"op":"preview_transaction","edits":edits}),
        json!({"op":"transaction","edits":edits}),
    ] {
        assert_eq!(send(&mut s, request)["code"], "invalid");
        assert_eq!(s.doc.revision, revision);
        assert_eq!(s.doc.source, original);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
        assert!(s.undo.is_empty());
    }
}

#[test]
fn mute_solo_existing_conflicts_stay_silent_without_rewriting_unrelated_text() {
    for rows in [
        "  mute\ttrue// M\r\n  solo true  // S\r\n",
        "  solo true  // S\r\n  mute\ttrue// M\r\n",
    ] {
        let (mut s, _dir) = session();
        let source = s
            .doc
            .source
            .replace("  sound sine", &format!("{rows}  sound sine"));
        save(&mut s, json!({"op":"apply","source":source}));
        assert_eq!(s.doc.source, source);
        let track = &s.project().unwrap().tracks[0];
        assert!(track.mute && !track.solo);
        save(&mut s, json!({"op":"set_track","track":"keys","gain":-4}));
        let before = source.replace(rows, &format!("  gain -4\r\n{rows}"));
        assert_eq!(s.doc.source, before);
        save(
            &mut s,
            json!({"op":"set_track","track":"keys","mute":false}),
        );
        let track = &s.project().unwrap().tracks[0];
        assert!(!track.mute && !track.solo);
        assert_eq!(
            s.doc.source,
            before.replace(rows, &rows.replace("true", "false"))
        );
        save(&mut s, json!({"op":"undo"}));
        assert_eq!(s.doc.source, before);
        let track = &s.project().unwrap().tracks[0];
        assert!(track.mute && !track.solo);
        save(
            &mut s,
            json!({"op":"set_parameter","address":"track:keys:solo","value":true}),
        );
        assert_eq!(s.doc.source, before.replace("mute\ttrue", "mute\tfalse"));
        let track = &s.project().unwrap().tracks[0];
        assert!(track.solo && !track.mute);
    }
}

#[test]
fn addresses_survive_reorder_and_share_base_edits_with_set_track() {
    let (mut s, _dir) = session();
    let page = read(
        &mut s,
        json!({"op":"query","entity":"parameters","filter":{"track":"keys"}}),
    );
    assert_eq!(page["total"], 4);
    let first = &page["items"][0];
    assert_eq!(first["address"], GAIN);
    assert_eq!(first["unit"], "dB");
    assert_eq!(first["min"], -90.);
    assert_eq!(first["max"], 12.);
    assert_eq!(first["value"], -6.);
    assert_eq!(page["items"][1]["unit"], "normalized");
    assert_eq!(page["items"][2]["automatable"], false);
    save(
        &mut s,
        json!({"op":"edit_track","action":"update","track":"keys","name":"New","position":1}),
    );
    save(
        &mut s,
        json!({"op":"set_parameter","address":GAIN,"value":-12}),
    );
    save(
        &mut s,
        json!({"op":"set_parameter","address":"track:keys:solo","value":true}),
    );
    assert!(s.project().unwrap().tracks[1].solo);
    assert_eq!(s.project().unwrap().tracks[1].gain_db, -12.);
    assert!(!s.project().unwrap().tracks[0].solo);
    save(
        &mut s,
        json!({"op":"set_track","track":"keys","gain":-4.5,"solo":false}),
    );
    assert_eq!(
        read(&mut s, json!({"op":"get_parameter","address":GAIN}))["value"],
        -4.5
    );
    assert_eq!(
        read(
            &mut s,
            json!({"op":"get_parameter","address":"track:keys:solo"})
        )["value"],
        false
    );
    for (op, perm) in [
        ("get_parameter", "project.read"),
        ("set_parameter", "project.write"),
        ("edit_automation", "project.write"),
    ] {
        let action = read(
            &mut s,
            json!({"op":"describe_action","id":format!("velto.{op}"),"origin":"mcp"}),
        );
        assert_eq!(action["permissions"], json!([perm]));
    }
}

#[test]
fn record_and_edit_curves_preserve_source_ids_and_history() {
    let (mut s, _dir) = session();
    let source = s.doc.source.replace(
        "  sound sine",
        "  point gain fade 1.5 -5 hold  // shape\r\n  sound sine",
    );
    save(&mut s, json!({"op":"apply","source":source}));
    let revision = s.doc.revision;
    let edits = vec![
        json!({"op":"set_parameter","address":PAN,"value":0.5}),
        json!({"op":"set_parameter","address":GAIN,"record_at":5.5,"value":5}),
        json!({"op":"set_parameter","address":GAIN,"record_at":1.5,"value":-3}),
        json!({"op":"edit_automation","address":PAN,"action":"add","point_id":"fade","beat":0,"value":-1}),
    ];
    let preview = s.transaction(revision, edits.clone(), true).unwrap();
    assert_eq!(s.doc.source, source);
    s.transaction(revision, edits, false).unwrap();
    assert_eq!(s.doc.source, preview["source"]);
    assert!(
        s.doc
            .source
            .contains("  point gain fade 1.5 -3 hold  // shape\r\n")
    );
    let changed = s.doc.source.clone();
    save(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, source);
    save(&mut s, json!({"op":"redo"}));
    assert_eq!(s.doc.source, changed);
    let at = |s: &mut Session, b: f64| {
        read(s, json!({"op":"get_parameter","address":GAIN,"beat":b}))["value"].clone()
    };
    assert_eq!(at(&mut s, 0.), -6.);
    assert_eq!(at(&mut s, 3.5), -3.);
    assert_eq!(at(&mut s, 5.5), 5.);
    assert_eq!(at(&mut s, 48.), 5.);
    save(
        &mut s,
        json!({"op":"edit_automation","action":"update","address":GAIN,"point_id":"fade","beat":0.5,"curve":"linear"}),
    );
    assert_eq!(at(&mut s, 3.), 1.);
    let page = read(
        &mut s,
        json!({"op":"query","entity":"automation","filter":{"address":GAIN},"fields":["id","value","beat","curve"]}),
    );
    assert_eq!(page["total"], 2);
    assert_eq!(
        page["items"][0],
        json!({"id":"fade","value":-3.,"beat":0.5,"curve":"linear"})
    );
    let id = page["items"][1]["id"].clone();
    save(
        &mut s,
        json!({"op":"set_parameter","address":GAIN,"record_at":5.5,"value":0}),
    );
    save(
        &mut s,
        json!({"op":"edit_automation","action":"delete","address":GAIN,"point_id":id}),
    );
    save(
        &mut s,
        json!({"op":"edit_automation","action":"delete","address":GAIN,"point_id":"fade"}),
    );
    assert!(s.doc.source.contains("// shape\r\n"));
    assert_eq!(at(&mut s, 3.), -6.);
    assert_eq!(
        read(&mut s, json!({"op":"get_parameter","address":PAN,"beat":1}))["value"],
        -1.
    );
}

#[test]
fn unchanged_writes_preserve_defaults_text_revision_and_redo() {
    let (mut s, _dir) = session();
    let source = s.doc.source.replace(
        "  sound sine",
        "  pan 0.2500 // retain precision\r\n  point pan  fade  2.00  0.50  hold // user text\r\n  sound sine",
    );
    save(&mut s, json!({"op":"apply","source":source}));
    save(
        &mut s,
        json!({"op":"set_parameter","address":PAN,"value":-0.5}),
    );
    save(&mut s, json!({"op":"undo"}));
    let revision = s.doc.revision;
    let history = (s.undo.clone(), s.redo.clone());
    let edits = vec![
        json!({"op":"set_parameter","address":GAIN,"value":-6}),
        json!({"op":"set_track","track":"keys","pan":0.25,"mute":false}),
        json!({"op":"set_parameter","address":PAN,"record_at":2,"value":0.5}),
        json!({"op":"edit_automation","address":PAN,"point_id":"fade","action":"update","curve":"hold"}),
    ];
    for request in &edits {
        assert_eq!(send(&mut s, request.clone())["ok"], true);
    }
    let batch = s.transaction(revision, edits, false).unwrap();
    assert_eq!(batch["changed"], false);
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.doc.source, source);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), source);
    assert_eq!((&s.undo, &s.redo), (&history.0, &history.1));
    save(&mut s, json!({"op":"redo"}));
    assert_eq!(s.project().unwrap().tracks[0].pan, -0.5);
}

#[test]
fn invalid_points_and_conflicting_batches_never_partially_commit() {
    let (mut s, _dir) = session();
    let original = s.doc.source.clone();
    let base = json!({"op":"set_parameter","address":GAIN,"value":2});
    let point = json!({"op":"edit_automation","address":PAN,"action":"add","point_id":"a","beat":2,"value":1});
    for invalid in [
        json!({"op":"set_parameter","address":"track:missing:gain","value":0}),
        json!({"op":"set_parameter","address":GAIN,"value":12.1}),
        json!({"op":"set_parameter","address":PAN,"value":true}),
        json!({"op":"set_parameter","address":"track:keys:mute","value":1}),
        json!({"op":"set_parameter","address":"track:keys:mute","value":true,"record_at":1}),
        json!({"op":"set_parameter","address":PAN,"value":-1.1,"record_at":1}),
        json!({"op":"set_parameter","address":PAN,"value":0,"record_at":48.1}),
        json!({"op":"edit_automation","address":PAN,"action":"add","point_id":"a","beat":3,"value":0}),
        json!({"op":"edit_automation","address":PAN,"action":"add","point_id":"b","beat":2,"value":0}),
        json!({"op":"edit_automation","address":PAN,"action":"add","point_id":"a\nend","beat":3,"value":0}),
        json!({"op":"edit_automation","address":PAN,"action":"delete","point_id":"wrong"}),
        json!({"op":"edit_automation","address":PAN,"action":"update","point_id":"a","curve":"wrong"}),
    ] {
        assert!(
            s.transaction(
                s.doc.revision,
                vec![base.clone(), point.clone(), invalid.clone()],
                false
            )
            .is_err(),
            "{invalid}"
        );
        assert_eq!(s.doc.source, original);
        assert!(s.undo.is_empty());
    }
    for line in [
        "point gain a 0 0 unknown",
        "point pan p -1 0 linear",
        "point gain a 0 0 hold\npoint gain b 0 0 linear",
        "point gain a 1 0 hold\npoint gain a 2 1 linear",
    ] {
        assert!(format::parse(&SOURCE.replace("  sound sine", line)).is_err());
    }
    let mut stale = base.clone();
    stale["revision"] = json!(s.doc.revision - 1);
    assert_eq!(send(&mut s, stale)["code"], "conflict");
    fs::write(&s.path, "external").unwrap();
    assert_eq!(send(&mut s, base)["code"], "conflict");
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "external");
    assert!(s.undo.is_empty());
}

#[test]
fn script_parameter_snapshots_preview_and_writes_follow_project_permissions() {
    use sha2::{Digest, Sha256};
    use std::time::{Duration, Instant};
    let (mut s, dir) = session();
    let source = r#"def run(ctx):
    if "project.read" in ctx.capabilities:
        p = ctx.project.parameters[0]
        assert p.address == "track:keys:gain" and p.value == -6 and p.unit == "dB"
    else:
        assert "project" not in ctx
    with ctx.transaction() as tx:
        tx.set_parameter("track:keys:gain", -4)
        tx.edit_automation("track:keys:pan", "add", beat=2, value=0.25)
"#;
    fs::write(dir.path().join("script.py"), source).unwrap();
    let entry = |id: &str, permissions: &[&str]| {
        json!({"id":id,"name":id,"description":"Edit a parameter",
        "permissions":permissions,"path":"script.py","sha256":format!("{:x}",Sha256::digest(source))})
    };
    let manifest = dir.path().join("manifest.json");
    fs::write(&manifest,json!({"actions":[entry("user.none",&[]),entry("user.read",&["project.read"]),entry("user.write",&["project.read","project.write"])]}).to_string()).unwrap();
    s.trust_actions(manifest).unwrap();
    for (id, preview) in [
        ("user.none", false),
        ("user.read", true),
        ("user.write", true),
        ("user.write", false),
    ] {
        let job = read(
            &mut s,
            json!({"op":"execute_action","id":id,"preview":preview}),
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        let task = loop {
            s.poll_automation();
            let tasks = read(&mut s, json!({"op":"get_actions_status","job":job["job"]}));
            let task = &tasks["tasks"][0];
            if task["state"] != "running" {
                break task.clone();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        };
        if id != "user.write" {
            assert_eq!(task["code"], "denied", "{task}");
        } else {
            assert_eq!(task["state"], "completed", "{task}");
            if preview {
                assert_eq!(task["edits"].as_array().unwrap().len(), 2);
            } else {
                break;
            }
        }
        assert!(s.undo.is_empty());
    }
    assert_eq!(s.undo.len(), 1);
    let track = &s.project().unwrap().tracks[0];
    assert_eq!(track.gain_db, -4.);
    assert_eq!(track.automation[0].value, 0.25);
}
