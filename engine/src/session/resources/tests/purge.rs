use super::*;

#[test]
fn shared_plugin_bytes_stay_readable_for_active_instances_templates_and_copies() {
    let (dir, mut s) = fixture();
    let first = Target {
        instance: "first",
        plugin: "unknown",
        version: 3,
    };
    let second = Target {
        instance: "second",
        plugin: "other",
        version: 7,
    };
    let bytes = Snapshot {
        component: vec![42; 1024],
        controller: Some(vec![7; 31]),
    };
    s.insert_plugin_state(s.doc.revision, first, bytes.clone())
        .unwrap();
    s.insert_plugin_state(s.doc.revision, second, bytes.clone())
        .unwrap();
    let find = |s: &Session, plugin: &str| {
        s.list_resources(Some(json!({"name":plugin})), None, None)
            .unwrap()["resources"][0]["id"]
            .clone()
    };
    let old = find(&s, "other");
    edit(&mut s, json!({"op":"save_copy","path":"other.velto"}));
    edit(&mut s, json!({"op":"save_template","id":"Example"}));
    edit(&mut s, json!({"op":"undo"}));
    let plan = preview(&mut s, true, true);
    assert_eq!(plan["candidates"], json!([old]));
    assert_eq!(plan["affected_history"], json!(["redo:1"]));
    let row = plan["resources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == old)
        .unwrap();
    assert_eq!(row["dependencies"].as_array().unwrap().len(), 2);
    assert_eq!(row["shared_dependencies"], row["dependencies"]);
    assert!(plan["reclaimable_bytes"].as_u64().unwrap() < 1024);
    let source = s.doc.source.clone();
    confirm(&mut s, &plan, true).unwrap();
    assert_eq!(s.doc.source, source);
    assert_eq!(s.undo.len(), 1);
    assert!(s.redo.is_empty());
    assert_eq!(s.plugin_snapshot(s.doc.revision, first).unwrap(), bytes);
    let copy = open(&dir.path().join("other.velto"));
    assert_eq!(
        copy.plugin_snapshot(copy.doc.revision, second).unwrap(),
        bytes
    );
    edit(
        &mut s,
        json!({"op":"new_from_template","id":"Example","path":"new.velto"}),
    );
    assert_eq!(s.plugin_snapshot(s.doc.revision, second).unwrap(), bytes);
}

#[test]
fn duplicate_owners_unknown_manifests_and_out_of_band_history_changes_are_refused() {
    let (dir, mut s) = fixture();
    edit(&mut s, json!({"op":"persist_project_id"}));
    unused(&mut s);
    let source = s.doc.source.clone();
    let p = preview(&mut s, true, true);
    s.undo[0].push_str("\r\n// unrelated text");
    assert_eq!(confirm(&mut s, &p, true).unwrap_err().0, "conflict");
    let p = preview(&mut s, true, true);
    let duplicate = dir.path().join("manual.velto");
    fs::copy(&s.path, &duplicate).unwrap();
    assert_eq!(confirm(&mut s, &p, true).unwrap_err().0, "conflict");
    assert!(run(&mut s, json!({"op":"preview_purge_unused_data"})).is_err());
    fs::remove_file(&duplicate).unwrap();
    let index = fs::read_dir(dir.path().join(".velto-resources"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().unwrap() == "json")
        .unwrap();
    let mut data: Value = serde_json::from_slice(&fs::read(&index).unwrap()).unwrap();
    let entry = &data["entries"][RIFF];
    let duplicate = format!(
        r#"{{"format":1,"owner":{},"entries":{{"pattern:riff":{entry},"pattern:riff":{entry}}}}}"#,
        data["owner"]
    );
    fs::write(&index, duplicate).unwrap();
    assert!(run(&mut s, json!({"op":"preview_purge_unused_data"})).is_err());
    data["format"] = json!(999);
    let unknown = serde_json::to_vec(&data).unwrap();
    fs::write(&index, &unknown).unwrap();
    assert!(run(&mut s, json!({"op":"preview_purge_unused_data"})).is_err());
    assert_eq!(fs::read(&index).unwrap(), unknown);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), source);
}

#[test]
fn source_only_purge_preserves_bom_comments_and_line_endings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unused.velto");
    let source = SOURCE.replace('\n', "\r\n");
    let expected = format!("\u{feff}{}", source.replace("finish", "// keep\r\nfinish"));
    let input = expected.replace("finish", "pattern orphan 1\r\nend\r\nfinish");
    fs::write(&path, &input).unwrap();
    let mut s = open(&path);
    let plan = preview(&mut s, false, false);
    assert_eq!(plan["candidates"], json!(["pattern:orphan"]));
    assert_eq!(plan["reclaimable_bytes"], input.len() - expected.len());
    confirm(&mut s, &plan, false).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    assert!(!dir.path().join(".velto-resources").exists());
}

#[test]
fn cli_and_mcp_share_one_strict_catalog_and_latest_preview() {
    let (_dir, mut s) = fixture();
    unused(&mut s);
    let revision = s.doc.revision;
    let request = |s: &mut Session, source, command| -> Value {
        serde_json::from_str(&s.dispatch_from(5, serde_json::from_value(command).unwrap(), source))
            .unwrap()
    };
    let catalog = request(&mut s, "mcp", json!({"op":"describe"}));
    for op in ["preview_purge_unused_data", "purge_unused_data"] {
        let tool = catalog["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == op)
            .unwrap();
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        assert!(
            serde_json::from_value::<Command>(
                json!({"op":op,"revision":revision,"path":"external"})
            )
            .is_err()
        );
    }
    let preview = request(
        &mut s,
        "cli",
        json!({"op":"preview_purge_unused_data","revision":revision}),
    );
    assert_eq!(preview["result"]["candidates"], json!([]));
    let batch = request(
        &mut s,
        "mcp",
        json!({"op":"transaction","revision":revision,
        "edits":[{"op":"purge_unused_data","preview_id":preview["result"]["preview_id"]}]}),
    );
    assert_eq!(batch["ok"], false);
    let result = request(
        &mut s,
        "mcp",
        json!({"op":"purge_unused_data","revision":revision,
        "preview_id":preview["result"]["preview_id"],"confirm_history":true}),
    );
    assert_eq!(result["result"]["purged"], json!([]));
    assert_eq!(result["result"]["revision"], revision);
    assert_eq!(s.undo.len(), 2);
}

fn preview(s: &mut Session, recursive: bool, history: bool) -> Value {
    run(
        s,
        json!({"op":"preview_purge_unused_data","recursive":recursive,
        "include_history":history}),
    )
    .unwrap()
}

fn confirm(s: &mut Session, plan: &Value, history: bool) -> Outcome<Value> {
    run(
        s,
        json!({"op":"purge_unused_data","preview_id":plan["preview_id"],
        "confirm_history":history}),
    )
}

fn unused(s: &mut Session) {
    edit(
        s,
        json!({"op":"edit_clip","action":"delete","track":"a","clip":"original:x"}),
    );
    edit(s, json!({"op":"edit_track","action":"delete","track":"b"}));
}

#[test]
fn references_protection_and_each_stack_gate_a_one_time_confirmation() {
    let (_dir, mut s) = fixture();
    assert_eq!(preview(&mut s, true, true)["resources"][0]["users"], 2);
    unused(&mut s);
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    let basic = preview(&mut s, false, false);
    assert_eq!(basic["candidates"], json!([]));
    assert_eq!(
        basic["resources"][0]["history"],
        json!(["undo:1", "undo:2"])
    );
    assert_eq!(basic["affected_history"], json!([]));
    assert_eq!(s.doc.revision, revision);
    edit(&mut s, json!({"op":"undo"}));
    let used = preview(&mut s, true, true);
    assert_eq!(used["resources"][0]["users"], 1);
    assert_eq!(used["candidates"], json!([]));
    assert_eq!(used["resources"][0]["history"], json!(["redo:1", "undo:1"]));
    edit(&mut s, json!({"op":"redo"}));
    let force = preview(&mut s, true, true);
    assert_eq!(force["candidates"], json!([RIFF]));
    assert_eq!(force["affected_history"], json!(["undo:1", "undo:2"]));
    assert_eq!(confirm(&mut s, &force, false).unwrap_err().0, "invalid");
    assert_eq!(s.doc.source, before);
    assert_eq!(s.undo.len(), 2);
    edit(
        &mut s,
        json!({"op":"protect_resource","id":RIFF,"protected":true}),
    );
    assert_eq!(confirm(&mut s, &force, true).unwrap_err().0, "conflict");
    assert_eq!(preview(&mut s, true, true)["candidates"], json!([]));
    edit(
        &mut s,
        json!({"op":"protect_resource","id":RIFF,"protected":false}),
    );
    let plan = preview(&mut s, true, true);
    let result = confirm(&mut s, &plan, true).unwrap();
    assert_eq!(result["purged"], json!([RIFF]));
    assert_eq!(result["reclaimed_bytes"], plan["reclaimable_bytes"]);
    assert_eq!(
        s.doc.source,
        before.split("pattern riff").next().unwrap().to_owned() + "finish"
    );
    assert!(s.undo.is_empty() && s.redo.is_empty());
    assert_eq!(confirm(&mut s, &plan, true).unwrap_err().0, "conflict");
    assert_eq!(s.list_resources(None, None, None).unwrap()["total"], 0);
    assert_eq!(
        open(&s.path).list_resources(None, None, None).unwrap()["total"],
        0
    );
}

#[test]
fn ordinary_purge_after_history_reset_leaves_copies_and_unrelated_files_intact() {
    let (dir, mut s) = fixture();
    unused(&mut s);
    edit(&mut s, json!({"op":"save_copy","path":"other.velto"}));
    let original = dir.path().join("original.mid");
    fs::write(&original, b"external").unwrap();
    let path = s.path.clone();
    drop(s);
    let mut s = open(&path);
    let plan = preview(&mut s, false, false);
    assert_eq!(plan["candidates"], json!([RIFF]));
    assert!(plan["reclaimable_bytes"].as_u64().unwrap() > 0);
    let result = confirm(&mut s, &plan, false).unwrap();
    assert_eq!(result["revision"], plan["revision"].as_u64().unwrap() + 1);
    assert_eq!(result["affected_history"], json!([]));
    assert_eq!(fs::read(original).unwrap(), b"external");
    assert_eq!(
        item(&open(&dir.path().join("other.velto")), RIFF)["users"],
        0
    );
    let none = preview(&mut s, true, false);
    assert_eq!(
        confirm(&mut s, &none, false).unwrap()["revision"],
        none["revision"]
    );
}

#[test]
fn stale_source_pool_recovery_and_corrupt_blobs_never_commit() {
    let (dir, mut s) = fixture();
    unused(&mut s);
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    let locate = |ext: &str| {
        fs::read_dir(dir.path().join(".velto-resources"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.extension().unwrap() == ext)
            .unwrap()
    };
    let manifest = locate("json");
    let bytes = fs::read(&manifest).unwrap();
    let blob = locate("blob");
    let original = fs::read(&blob).unwrap();
    let a = preview(&mut s, false, true);
    let b = preview(&mut s, true, true);
    assert_eq!(confirm(&mut s, &a, true).unwrap_err().0, "conflict");
    fs::write(&s.path, b"external").unwrap();
    assert_eq!(confirm(&mut s, &b, true).unwrap_err().0, "conflict");
    assert_eq!(fs::read(&s.path).unwrap(), b"external");
    fs::write(&s.path, &before).unwrap();
    let p = preview(&mut s, true, true);
    fs::write(&manifest, [bytes.as_slice(), b" "].concat()).unwrap();
    assert_eq!(confirm(&mut s, &p, true).unwrap_err().0, "conflict");
    fs::write(&manifest, &bytes).unwrap();
    let p = preview(&mut s, true, true);
    let root = dir.path().join("settings.backups");
    fs::create_dir(&root).unwrap();
    let interrupted = root.join("interrupted.velto-backup");
    fs::write(&interrupted, SOURCE).unwrap();
    assert_eq!(confirm(&mut s, &p, true).unwrap_err().0, "conflict");
    assert_eq!(preview(&mut s, true, true)["candidates"], json!([]));
    fs::write(&interrupted, "unknown").unwrap();
    assert!(run(&mut s, json!({"op":"preview_purge_unused_data"})).is_err());
    fs::remove_file(interrupted).unwrap();
    let p = preview(&mut s, true, true);
    fs::write(&blob, vec![42; original.len()]).unwrap();
    assert!(confirm(&mut s, &p, true).is_err());
    assert!(run(&mut s, json!({"op":"preview_purge_unused_data"})).is_err());
    assert_eq!(fs::read(&manifest).unwrap(), bytes);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.undo.len(), 2);
}
