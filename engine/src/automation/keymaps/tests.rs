use super::*;
use std::fs;

fn session(dir: &tempfile::TempDir) -> Session {
    let project = dir.path().join("copy.velto");
    if !project.exists() {
        fs::write(&project, include_str!("../../../../examples/Sketch.velto")).unwrap();
    }
    Session::open(project, dir.path().join("settings.json"))
}

fn call(s: &mut Session, request: Value) -> Outcome<Value> {
    s.execute(serde_json::from_value(request).unwrap())
}

fn change(s: &mut Session, edit: Value) -> Outcome<Value> {
    let request = json!({"op":"set_keymap","settings_version":s.settings.version(),"change":edit});
    call(s, request)
}

fn preset() -> Value {
    json!({"schema":1,"id":"mine","name":"My map","version":1,"keys":[
        {"id":"pick","command":"user.pick","key":"Ctrl+K Ctrl+P","when":"panel == piano","args":{"x":3}},
        {"id":"other","command":"velto.settings","key":"ctrl+k ctrl+p","when":"panel == mixer"}
    ]})
}

#[test]
fn preview_switch_query_and_restart_preserve_the_desktop() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(&dir);
    let revision = s.doc.revision;
    let desktop =
        json!({"keys":[],"layers":[],"placements":{"user.pick":{}},"gestures":{"zoom":true}});
    call(&mut s, json!({"op":"set_settings","desktop":desktop})).unwrap();
    let preview = call(&mut s, json!({"op":"get_keymaps","preset":preset()})).unwrap();
    assert_eq!(preview["unavailable"], json!(["pick"]));
    assert_eq!(preview["preview"]["conflicts"][0]["reason"], "conditional");
    assert_eq!(s.settings.desktop(), Some(&desktop));
    change(&mut s, json!({"action":"save","preset":preset()})).unwrap();
    change(&mut s, json!({"action":"switch","id":"mine"})).unwrap();
    let result = call(
        &mut s,
        json!({"op":"get_keymaps","key":"ctrl+k ctrl+p","command":"user.pick"}),
    )
    .unwrap();
    assert_eq!(result["preview"]["keys"].as_array().unwrap().len(), 1);
    assert_eq!(result["preview"]["keys"][0]["args"], json!({"x":3}));
    assert_eq!(result["preview"]["sources"]["pick"], "mine");
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty() && s.redo.is_empty() && s.automation.jobs.is_empty());
    drop(s);
    let mut restarted = session(&dir);
    let prefs = restarted.settings.desktop().unwrap();
    for field in ["layers", "gestures", "placements"] {
        assert_eq!(prefs[field], desktop[field]);
    }
    assert_eq!(prefs["keys"][0]["command"], "user.pick");
    change(&mut restarted, json!({"action":"switch","id":"velto"})).unwrap();
    assert_eq!(restarted.settings.desktop().unwrap()["keys"], json!([]));
    change(&mut restarted, json!({"action":"switch","id":"mine"})).unwrap();
    change(&mut restarted, json!({"action":"replace","keys":[]})).unwrap();
    drop(restarted);
    let mut cleared = session(&dir);
    assert_eq!(cleared.settings.desktop().unwrap()["keys"], json!([]));
    change(&mut cleared, json!({"action":"reset","binding":"pick"})).unwrap();
    assert_eq!(
        cleared.settings.desktop().unwrap()["keys"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn upgrades_only_refresh_unmodified_defaults_and_preserve_manual_clears() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(&dir);
    change(&mut s, json!({"action":"save","preset":preset()})).unwrap();
    change(&mut s, json!({"action":"switch","id":"mine"})).unwrap();
    let mut rows = s.settings.desktop().unwrap()["keys"].clone();
    rows[0]["key"] = json!("ctrl+w");
    change(&mut s, json!({"action":"replace","keys":rows})).unwrap();
    let path = s.settings.path().to_owned();
    drop(s);
    let mut doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    // Simulate upgrading a definition while the derived list is still at v1.
    let upstream = &mut doc["desktop"]["keymaps"]["custom"][0];
    upstream["version"] = json!(2);
    upstream["keys"][0]["key"] = json!("ctrl+l");
    upstream["keys"][1]["key"] = json!("ctrl+r");
    let mut update = upstream.clone();
    fs::write(&path, doc.to_string()).unwrap();
    let mut next = session(&dir);
    let keys = &next.settings.desktop().unwrap()["keys"];
    assert_eq!(keys[0]["key"], "ctrl+w");
    assert_eq!(keys[1]["key"], "ctrl+r");
    update["version"] = json!(3);
    update["keys"][1]["key"] = json!("ctrl+t");
    let check = call(&mut next, json!({"op":"get_keymaps","preset":update})).unwrap();
    assert_eq!(check["preview"]["changed"], json!(["other"]));
    drop(next);
    doc["desktop"]["keys"] = json!([]);
    fs::write(&path, doc.to_string()).unwrap();
    let mut cleared = session(&dir);
    assert_eq!(cleared.settings.desktop().unwrap()["keys"], json!([]));
    change(&mut cleared, json!({"action":"save","preset":update})).unwrap();
    assert_eq!(cleared.settings.desktop().unwrap()["keys"], json!([]));
}

#[test]
fn stale_invalid_and_external_writes_leave_memory_and_disk_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(&dir);
    let stale = s.settings.version().unwrap().to_owned();
    change(&mut s, json!({"action":"save","preset":preset()})).unwrap();
    let before = s.settings.describe();
    let disk = fs::read(s.settings.path()).unwrap();
    let mut broken = preset();
    broken["keys"][0]["when"] = json!("typo");
    let error = change(&mut s, json!({"action":"save","preset":broken})).unwrap_err();
    assert!(
        error.1.contains("pick") && error.1.contains("when"),
        "{error:?}"
    );
    for request in [
        json!({"op":"set_keymap","settings_version":stale,"change":{"action":"reset"}}),
        json!({"op":"set_settings","settings_version":stale,"desktop":{"keys":[]}}),
    ] {
        assert_eq!(call(&mut s, request).unwrap_err().0, "conflict");
    }
    assert!(call(&mut s, json!({"op":"set_settings","desktop":{}})).is_err());
    assert_eq!(fs::read(s.settings.path()).unwrap(), disk);
    let external = r#"{"language":"zh"}"#;
    fs::write(s.settings.path(), external).unwrap();
    assert_eq!(
        change(&mut s, json!({"action":"switch","id":"mine"}))
            .unwrap_err()
            .0,
        "settings"
    );
    assert_eq!(fs::read_to_string(s.settings.path()).unwrap(), external);
    assert_eq!(s.settings.describe(), before);
}

#[test]
fn permissions_are_enforced_for_script_reads_writes_and_mcp() {
    use scripts::events::{ReadQuery, Request};
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(&dir);
    let mut read = |grants: &[&str]| {
        let (reply, rx) = std::sync::mpsc::sync_channel(1);
        events::serve(
            &mut s,
            &json!({"permissions":grants}),
            &Value::Null,
            Request {
                query: ReadQuery::Keymaps(api::KeymapQuery::default()),
                reply,
            },
        );
        rx.try_recv().unwrap()
    };
    assert!(read(&["project.read"])["error"].is_object());
    let version = read(&["ui.read"])["result"]["settings_version"].clone();
    let mut run = |grants: &[&str], preview: bool| {
        let info =
            json!({"id":"user.setup","kind":"script","permissions":grants,"expose_to_mcp":false});
        let mut task = Task {
            targets: None,
            worker: None,
            armed_connection: None,
            status: json!({"base_revision":s.doc.revision,"preview":preview}),
            cause: s.automation.action_cause("cli", &info).unwrap(),
            info,
            trigger: Trigger {
                window: None,
                sample: None,
            },
            catalog: 1,
            stop_epoch: 0,
        };
        s.complete(
            &mut task,
            &mut json!({"edits":[],"actions":[{"id":"velto.set_keymap",
            "arguments":{"settings_version":version,"change":{"action":"replace","keys":[]}}}]}),
        )
    };
    assert_eq!(
        run(&["actions.invoke", "ui.write"], false).unwrap_err().0,
        "denied"
    );
    assert!(run(&["keyboard.write"], true).is_err());
    run(&["keyboard.write"], false).unwrap();
    assert_eq!(s.settings.desktop().unwrap()["keys"], json!([]));
    let mut action = s.automation.registry.remove("velto.get_settings").unwrap();
    action.info["expose_to_mcp"] = json!(false);
    s.automation.registry.insert("user.pick".into(), action);
    let before = s.settings.describe();
    let request = json!({"op":"set_keymap","settings_version":s.settings.version(),
        "change":{"action":"save","preset":preset()}});
    assert_eq!(
        s.run_command(serde_json::from_value(request).unwrap(), "mcp")
            .unwrap_err()
            .0,
        "denied"
    );
    assert_eq!(s.settings.describe(), before);
}
