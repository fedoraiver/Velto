//! Exercise the offline encoder with synthetic mappings. No handler, editor,
//! installed registry or launch-time permission is involved.
use super::*;
use crate::{reload::Watcher, session::Outcome, settings::SettingsStore};
use std::fs;

fn request(s: &mut Session, mut body: Value) -> Outcome<Value> {
    if body["op"] != "get_parameter" {
        body["revision"] = json!(s.doc.revision);
    }
    s.execute(serde_json::from_value(body).unwrap())
}

#[test]
fn replacing_an_approved_cc_table_invalidates_only_the_old_macro_binding() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("project.velto");
    let source = "velto 1 id test\ntitle \"CC\"\nmeter 4/4\ntempo 120\nbars 2\n\
        track a \"A\"\ngain -9\nend\nparameter_macro mix 0 \"Mix\"\n\
        macro_target mix track:a:gain -12 0 forward\nfinish\n";
    fs::write(&file, source).unwrap();
    let mut s = Session::empty(
        file,
        SettingsStore::passive(temp.path().join("unused.json")),
        Watcher::passive(),
    );
    s.external(Ok(source.into()));
    assert_eq!(s.doc.error, None);
    let root = temp.path().join("synthetic");
    fs::create_dir(&root).unwrap();
    let marker = b"{}";
    fs::write(root.join("adapters.json"), marker).unwrap();
    let field = json!({"key":"expression","type":"integer","provider":"midi_cc","source":11,
        "min":0,"max":127,"step":1,"readable":true,"writable":true,
        "automatable":false,"realtime":false,"undoable":true});
    let header = json!({"format":"velto.offline/1","class_id":"synthetic","plugin_version":"1.0.0",
        "slots":[[{"provider":"midi_cc","source":11,"readable":true,"writable":true}]]});
    let state = Snapshot {
        component: format!("{header}\n5\n").into_bytes(),
        controller: None,
    };
    let target = Target {
        instance: "fx",
        plugin: PLUGIN,
        version: 1,
    };
    s.insert_plugin_state(s.doc.revision, target, state.clone())
        .unwrap();
    let attach = |s: &mut Session, table: Vec<u8>| {
        let plan = serde_json::from_value(json!({"version":1,"handler_sha256":"b".repeat(64),
            "vendors":[],"binding":{"interface":"adapter","format":"vst3","instance_id":"fx",
            "class_id":"synthetic","plugin_version":"1.0.0","registry_sha256":super::super::registry::digest(marker),
            "adapter_id":"synthetic","adapter_version":"1.0.0","sha256":"c".repeat(64),
            "permissions":["code.run","plugins.load"],"parameters":[field]},
            "routes":[{"key":"expression","read":"expression","write":"expression","cc":table}]
        })).unwrap();
        let grant = Grant::new(root.clone(), plan, &state, None).unwrap();
        let adapter = Offline {
            grant: Rc::new(grant),
            state: state.clone(),
        };
        s.attach_plugin(s.doc.revision, target, &adapter).unwrap();
        request(
            s,
            json!({"op":"get_parameter","address":"plugin:fx:expression"}),
        )
        .unwrap()["parameter"]
            .clone()
    };
    let old = attach(&mut s, (0..=127).collect());
    let bind = |row: &Value| {
        json!({"op":"edit_parameter_macro","change":{"action":"bind",
        "id":"mix","address":"plugin:fx:expression","min":0,"max":127,"reverse":false,
        "binding_id":row["macro_binding_id"]}})
    };
    request(&mut s, bind(&old)).unwrap();
    let set = json!({"op":"set_parameter","address":"macro:mix","value":1});
    request(&mut s, set.clone()).unwrap();
    assert!(
        s.plugins.active["fx"]
            .capture()
            .unwrap()
            .component
            .ends_with(b"\n127\n")
    );
    request(&mut s, json!({"op":"undo"})).unwrap();
    let mut table: Vec<_> = (0..=127).collect();
    table.swap(126, 127);
    let current = attach(&mut s, table);
    for key in [
        "address",
        "adapter_id",
        "adapter_version",
        "sha256",
        "write_source",
        "source",
        "value",
    ] {
        assert_eq!(old[key], current[key]);
    }
    assert_ne!(old["macro_binding_id"], current["macro_binding_id"]);
    let before = json!([s.doc, s.undo, s.redo, s.plugins.index]);
    assert_eq!(s.redo.len(), 1);
    for edit in [
        set.clone(),
        json!({"op":"preview_transaction","edits":[set]}),
        json!({"op":"transaction","edits":[set]}),
        json!({"op":"edit_parameter_macro","change":{"action":"remap","id":"mix",
            "address":"plugin:fx:expression","min":1,"max":127,"reverse":true}}),
    ] {
        assert_eq!(request(&mut s, edit).unwrap_err().0, "denied");
        assert_eq!(json!([s.doc, s.undo, s.redo, s.plugins.index]), before);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), s.doc.source);
        assert_eq!(s.plugins.active["fx"].capture().unwrap(), state);
    }
    request(
        &mut s,
        json!({"op":"edit_parameter_macro","change":{
        "action":"unbind","id":"mix","address":"plugin:fx:expression"}}),
    )
    .unwrap();
    assert_eq!(request(&mut s, bind(&old)).unwrap_err().0, "denied");
    request(&mut s, bind(&current)).unwrap();
    request(&mut s, set).unwrap();
    assert!(
        s.plugins.active["fx"]
            .capture()
            .unwrap()
            .component
            .ends_with(b"\n126\n")
    );
    let value = request(
        &mut s,
        json!({"op":"get_parameter","address":"plugin:fx:expression"}),
    )
    .unwrap();
    assert_eq!(value["value"], 127);
}
