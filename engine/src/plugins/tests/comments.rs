//! Synthetic catalog entries only. No discovery, binaries, host or audio stream.
use super::*;
use crate::{model::plugins::plugin_device_names, session::Session};

const HEADER: &str =
    "velto 1\r\ntitle \"Silent\"\r\ntempo 120\r\nmeter 4/4\r\nbars 1\r\ntrack keys \"Keys\"\r\n";

fn catalog() -> PluginCatalog {
    serde_json::from_value(json!({
        "discovered":true, "busy":false, "modules":[{
            "id":"offline", "format":"vst3", "path":"private", "source":"cache",
            "fingerprint":"a".repeat(64), "duplicates":[], "classes":[
                {"cid":"1234567890ABCDEF1234567890ABCDEF", "name":"Echo", "vendor":"Wrong", "role":"unknown"},
                {"cid":CID, "name":"Echo", "vendor":"Studio", "role":"effect"}
            ]
        }]
    }))
    .unwrap()
}

fn send(s: &mut Session, request: Value) -> Value {
    let command = serde_json::from_value(request).unwrap();
    serde_json::from_str(&s.dispatch_from(1, command, "mcp")).unwrap()
}

fn commit(s: &mut Session, mut request: Value) -> Value {
    request["revision"] = send(s, json!({"op":"source"}))["result"]["revision"].clone();
    let reply = send(s, request);
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

#[test]
fn annotate_is_explicit_previewable_and_undoable_without_a_host() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.velto");
    let row = format!(
        "\tplugin_device fx keys s vst3 {CID} {} on // keep\r\n",
        "A".repeat(64)
    );
    let source =
        format!("{HEADER}insert s 0\r\nend\r\n// velto-plugin personal note\r\n{row}finish");
    fs::write(&path, &source).unwrap();
    let mut s = Session::open(path.clone(), dir.path().join("settings.json"));
    let edit = json!({"op":"edit_plugin_device","action":"annotate","instance":"fx"});
    let mut request = edit.clone();
    request["revision"] = send(&mut s, json!({"op":"source"}))["result"]["revision"].clone();
    assert_eq!(send(&mut s, request.clone())["code"], "invalid");
    s.discovery.catalog = catalog();
    let before = send(&mut s, json!({"op":"list_plugin_devices"}));
    assert_eq!(before["result"]["devices"][0]["load_authorized"], false);
    let preview = commit(&mut s, json!({"op":"preview_transaction","edits":[edit]}));
    assert_eq!(preview["changed"], true);
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    let result = commit(&mut s, json!({"op":"transaction","edits":[edit]}));
    let saved = fs::read_to_string(&path).unwrap();
    assert_eq!(preview["source"], saved);
    let label = saved
        .lines()
        .find(|l| l.starts_with("\t// velto-plugin "))
        .unwrap();
    assert!(label.contains(r#""vendor":"Studio","role":"effect""#));
    assert_eq!(saved, source.replace(&row, &format!("{label}\r\n{row}")));
    assert_eq!(plugin_device_names(&saved)["fx"], "Echo");
    assert_eq!(send(&mut s, request)["code"], "conflict");
    let again = commit(&mut s, edit);
    assert_eq!(again["changed"], false);
    assert_eq!(again["revision"], result["revision"]);
    let after = send(&mut s, json!({"op":"list_plugin_devices"}));
    assert_eq!(before["result"]["devices"], after["result"]["devices"]);
    commit(&mut s, json!({"op":"undo"}));
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    commit(&mut s, json!({"op":"redo"}));
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    drop(s);
    let mut reopened = Session::open(path.clone(), dir.path().join("offline.json"));
    let offline = send(&mut reopened, json!({"op":"list_plugin_devices"}));
    assert_eq!(offline["result"]["devices"][0]["status"], "unknown");
    assert_eq!(offline["result"]["devices"][0]["gui_authorized"], false);
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
}

#[test]
fn device_edits_update_only_their_own_generated_comments() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new.velto");
    let source = format!("{HEADER}end\r\n// keep\r\nfinish\r\n");
    fs::write(&path, &source).unwrap();
    let mut s = Session::open(path.clone(), dir.path().join("settings.json"));
    s.discovery.catalog = catalog();
    let add = json!({"op":"edit_plugin_device","action":"add","track":"keys",
        "new_instance":"fx","class_id":CID,"fingerprint":"a".repeat(64)});
    commit(&mut s, add);
    let read = || fs::read_to_string(&path).unwrap();
    assert_eq!(plugin_device_names(&read())["fx"], "Echo");
    commit(
        &mut s,
        json!({"op":"edit_plugin_device","action":"copy","instance":"fx","new_instance":"copy"}),
    );
    assert_eq!(plugin_device_names(&read()).len(), 2);
    let replace = json!({"op":"edit_plugin_device","action":"replace","instance":"fx",
        "new_instance":"fresh","class_id":CID,"fingerprint":"a".repeat(64)});
    s.discovery.catalog.modules[0].classes[1].name = "New name".into();
    commit(&mut s, replace);
    let saved = read();
    assert_eq!(plugin_device_names(&saved)["fresh"], "New name");
    assert_eq!(plugin_device_names(&saved)["copy"], "Echo");
    assert_eq!(saved.matches("// velto-plugin ").count(), 2);
    commit(
        &mut s,
        json!({"op":"edit_plugin_device","action":"replace","instance":"fresh",
        "new_instance":"unknown","class_id":CID,"fingerprint":"b".repeat(64)}),
    );
    assert!(!read().contains("New name"));
    assert_eq!(plugin_device_names(&read()).len(), 1);
    commit(
        &mut s,
        json!({"op":"edit_plugin_device","action":"delete","instance":"copy"}),
    );
    assert!(!read().contains("// velto-plugin "));
    assert!(read().contains("// keep\r\n"));
}
