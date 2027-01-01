//! Inert in-memory adapter snapshots. No external module or device is used.
use super::*;
use crate::{
    model::parameters::{Kind, Provider},
    plugin_state::Snapshot,
    session::plugin_history::{Adapter, Target, parameters::Registration},
};
use std::{cell::Cell, fs, rc::Rc};
use tempfile::TempDir;

fn reopen(path: std::path::PathBuf) -> Session {
    let settings = crate::settings::SettingsStore::passive(path.with_file_name("unused.json"));
    let mut session = Session::empty(path, settings, crate::reload::Watcher::passive());
    session.external(session.read());
    assert_eq!(session.doc.error, None);
    session
}

fn fixture() -> (TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project.velto");
    let source = "velto 1 id song\ntitle \"Macro\"\nmeter 4/4\ntempo 120\nbars 8\n\
        track keys \"Keys\"\n  gain -12 // keep\nend\ntrack bus \"Bus\"\nend\nfinish";
    fs::write(&path, source.replace('\n', "\r\n")).unwrap();
    let session = reopen(path);
    assert_eq!(session.doc.error, None);
    (dir, session)
}

fn run(s: &mut Session, mut body: Value) -> Outcome<Value> {
    if !matches!(body["op"].as_str(), Some("get_parameter" | "query"))
        && body.get("revision").is_none()
    {
        body["revision"] = json!(s.doc.revision);
    }
    s.execute(serde_json::from_value(body).unwrap())
}

fn change(s: &mut Session, change: Value) -> Outcome<Value> {
    run(s, json!({"op":"edit_parameter_macro","change":change}))
}

fn make(s: &mut Session) {
    change(s, json!({"action":"add","id":"space","name":"Space"})).unwrap();
    change(
        s,
        json!({"action":"bind","id":"space","address":"track:keys:gain",
            "min":-24,"max":0,"reverse":false}),
    )
    .unwrap();
}

fn set(n: f64) -> Value {
    json!({"op":"set_parameter","address":"macro:space","value":n})
}

fn read(s: &mut Session, address: &str) -> Value {
    run(s, json!({"op":"get_parameter","address":address})).unwrap()["value"].clone()
}

#[test]
fn preview_commit_reopen_unbind_and_undo_use_one_public_parameter() {
    let (_dir, mut s) = fixture();
    make(&mut s);
    change(
        &mut s,
        json!({"action":"bind","id":"space","address":"track:bus:pan",
            "min":-1,"max":1,"reverse":true}),
    )
    .unwrap();
    let result = run(
        &mut s,
        json!({"op":"query","entity":"parameters","filter":{"address":"macro:space"}}),
    )
    .unwrap();
    assert_eq!(result["items"][0]["target_count"], 2);
    let source = s.doc.source.clone();
    let revision = s.doc.revision;
    let steps = s.undo.len();
    let mut preview = Value::Null;
    for n in [0.25, 0.5, 0.75] {
        preview = run(&mut s, json!({"op":"preview_transaction","edits":[set(n)]})).unwrap();
        assert_eq!(s.doc.revision, revision);
        assert_eq!(s.undo.len(), steps);
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), source);
    run(&mut s, json!({"op":"transaction","edits":[set(0.75)]})).unwrap();
    assert_eq!(s.doc.source, preview["source"]);
    assert_eq!(s.undo.len(), steps + 1);
    assert_eq!(read(&mut s, "track:keys:gain"), -6.);
    assert_eq!(read(&mut s, "track:bus:pan"), -0.5);
    assert_eq!(read(&mut s, "macro:space"), 0.75);
    assert_eq!(run(&mut s, set(0.75)).unwrap()["changed"], false);
    assert_eq!(s.undo.len(), steps + 1);
    assert!(s.doc.source.contains("gain -6 // keep\r\n"));
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(s.doc.source, source);
    run(&mut s, json!({"op":"redo"})).unwrap();
    let path = s.path.clone();
    drop(s);
    let mut s = reopen(path);
    assert_eq!(read(&mut s, "macro:space"), 0.75);
    change(
        &mut s,
        json!({"action":"unbind","id":"space","address":"track:bus:pan"}),
    )
    .unwrap();
    change(
        &mut s,
        json!({"action":"remap","id":"space","address":"track:keys:gain",
            "min":-20,"max":0,"reverse":true}),
    )
    .unwrap();
    run(&mut s, set(1.)).unwrap();
    assert_eq!(read(&mut s, "track:keys:gain"), -20.);
    assert_eq!(read(&mut s, "track:bus:pan"), -0.5);
}

#[test]
fn invalid_edits_and_conflicts_do_not_consume_redo() {
    let (_dir, mut s) = fixture();
    make(&mut s);
    run(&mut s, set(0.25)).unwrap();
    run(&mut s, json!({"op":"undo"})).unwrap();
    let original = s.doc.source.clone();
    let revision = s.doc.revision;
    for bad in [
        json!({"action":"bind","id":"space","address":"macro:space","min":0,"max":1,"reverse":true}),
        json!({"action":"bind","id":"space","address":"track:keys:gain","min":-12,"max":1,"reverse":true}),
        json!({"action":"unbind","id":"space","address":"track:keys:pan"}),
        json!({"action":"add","id":"space","name":"Again"}),
    ] {
        assert!(change(&mut s, bad).is_err());
    }
    for bad in [
        set(1.5),
        json!({"op":"set_parameter","address":"macro:space","value":true}),
        json!({"op":"set_parameter","address":"macro:space","value":0,"record_at":1}),
        json!({"op":"get_parameter","address":"macro:space","beat":0}),
        json!({"op":"transaction","edits":[set(1.),set(0.)]}),
    ] {
        assert!(run(&mut s, bad).is_err());
    }
    let mut stale = set(1.);
    stale["revision"] = json!(revision - 1);
    assert_eq!(run(&mut s, stale).unwrap_err().0, "conflict");
    assert_eq!(s.doc.source, original);
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.redo.len(), 1);
    fs::write(&s.path, format!("{original}\r\n// external")).unwrap();
    assert_eq!(run(&mut s, set(0.6)).unwrap_err().0, "conflict");
    assert_eq!(s.doc.source, original);
    assert_eq!(s.redo.len(), 1);
}

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    Denied,
    Route,
    Restore,
    Write,
    WrongValue,
    StagedRoute,
}

struct Mock {
    state: Snapshot,
    fault: Rc<Cell<Fault>>,
}

impl Adapter for Mock {
    fn stage(&self, state: &Snapshot) -> Result<Box<dyn Adapter>, String> {
        if self.fault.get() == Fault::Restore {
            return Err("Detached readback failed.".into());
        }
        Ok(Box::new(Self {
            state: state.clone(),
            fault: if self.fault.get() == Fault::StagedRoute {
                Rc::new(Cell::new(Fault::Route))
            } else {
                self.fault.clone()
            },
        }))
    }

    fn capture(&self) -> Result<Snapshot, String> {
        Ok(self.state.clone())
    }

    fn parameters(&self) -> Option<&dyn Access> {
        Some(self)
    }
}

impl Access for Mock {
    fn binding(&self) -> Result<Binding, String> {
        Ok(Binding {
            module: None,
            class_id: "macro_fixture".into(),
            plugin_version: "1.0.0".into(),
            plugin_id: "mock_macro".into(),
            state_version: 1,
            registration: Some(Registration {
                id: "inert".into(),
                version: "1.0.0".into(),
                sha256: "c".repeat(64),
            }),
            editor_generation: None,
            fallback: None,
            fields: vec![Definition {
                key: "level".into(),
                kind: Kind::Integer,
                provider: Provider::Macro,
                source: json!("level"),
                min: Some(0.),
                max: Some(100.),
                step: Some(1.),
                unit: Some("%".into()),
                choices: vec![],
                readable: true,
                writable: self.fault.get() != Fault::Denied,
                undoable: true,
                realtime: false,
                automatable: false,
            }],
        })
    }

    fn write_source(&self, _: &Definition) -> Value {
        let route = if self.fault.get() == Fault::Route {
            "different"
        } else {
            "level"
        };
        json!({"provider":"macro","source":route})
    }

    fn read(&self, state: &Snapshot, _: &Definition) -> Result<ParameterValue, String> {
        Ok(ParameterValue::Integer(state.component[0].into()))
    }

    fn write(
        &self,
        state: &mut Snapshot,
        _: &Definition,
        value: &ParameterValue,
    ) -> Result<(), String> {
        let ParameterValue::Integer(level) = value else {
            return Err("Expected an integer.".into());
        };
        state.component[0] = *level as u8;
        if self.fault.get() == Fault::Write {
            return Err("Rejected the detached write.".into());
        }
        if self.fault.get() == Fault::WrongValue {
            state.component[0] += 1;
        }
        Ok(())
    }
}

fn attach(s: &mut Session, instance: &str) -> Rc<Cell<Fault>> {
    let target = Target {
        instance,
        plugin: "mock_macro",
        version: 1,
    };
    let fault = Rc::new(Cell::new(Fault::None));
    let adapter = Mock {
        state: Snapshot {
            component: vec![5],
            controller: None,
        },
        fault: fault.clone(),
    };
    s.insert_plugin_state(s.doc.revision, target, adapter.state.clone())
        .unwrap();
    s.attach_plugin(s.doc.revision, target, &adapter).unwrap();
    let address = format!("plugin:{instance}:level");
    let row = run(s, json!({"op":"get_parameter","address":address})).unwrap();
    let pin = &row["parameter"]["macro_binding_id"];
    assert!(pin.is_string());
    let mut bind = json!({"action":"bind","id":"space","address":address,
        "min":10,"max":90,"reverse":instance=="b","binding_id":"a".repeat(64)});
    assert_eq!(change(s, bind.clone()).unwrap_err().0, "denied");
    bind["binding_id"] = pin.clone();
    change(s, bind).unwrap();
    fault
}

#[test]
fn hosted_field_identity_survives_only_the_generation_change() {
    let fixture = Mock {
        state: Snapshot {
            component: vec![0],
            controller: None,
        },
        fault: Rc::new(Cell::new(Fault::None)),
    };
    let mut binding = fixture.binding().unwrap();
    let mut field = binding.fields.remove(0);
    field.provider = Provider::Vst3;
    field.source = json!(42);
    field.key = "host.1.level".into();
    let original = binding.macro_binding_id("fx", &field, None);
    assert!(original.is_string());
    field.key = "host.2.level".into();
    assert_eq!(original, binding.macro_binding_id("fx", &field, None));
    assert_ne!(original, binding.macro_binding_id("other", &field, None));
    field.source = json!(43);
    assert_ne!(original, binding.macro_binding_id("fx", &field, None));
    field.source = json!(42);
    binding.plugin_version = "2.0.0".into();
    assert_ne!(original, binding.macro_binding_id("fx", &field, None));
    field.provider = Provider::Window;
    assert!(binding.macro_binding_id("fx", &field, None).is_null());
}

#[test]
fn mixed_instances_recheck_grants_and_roll_back_as_one_history_entry() {
    let (_dir, mut s) = fixture();
    make(&mut s);
    attach(&mut s, "a");
    let fault = attach(&mut s, "b");
    let source = s.doc.source.clone();
    let steps = s.undo.len();
    let revision = s.doc.revision;
    let index = s.plugins.index.clone();
    let history = json!([s.undo, s.redo]);
    for failure in [
        Fault::Denied,
        Fault::Route,
        Fault::Restore,
        Fault::Write,
        Fault::WrongValue,
        Fault::StagedRoute,
    ] {
        fault.set(failure);
        assert!(run(&mut s, set(0.25)).is_err());
        assert!(
            run(
                &mut s,
                json!({"op":"preview_transaction","edits":[set(0.25)]})
            )
            .is_err()
        );
        assert_eq!(s.doc.revision, revision);
        assert_eq!(s.doc.source, source);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), source);
        assert_eq!(s.undo.len(), steps);
        assert_eq!(s.plugins.index, index);
        assert_eq!(json!([s.undo, s.redo]), history);
        assert_eq!(read(&mut s, "plugin:a:level"), 5);
        assert_eq!(read(&mut s, "plugin:b:level"), 5);
        assert_eq!(read(&mut s, "track:keys:gain"), -12.);
    }
    fault.set(Fault::None);
    let preview = run(
        &mut s,
        json!({"op":"preview_transaction","edits":[set(0.25)]}),
    )
    .unwrap();
    assert_eq!(s.doc.source, source);
    assert_eq!(s.plugins.index, index);
    assert_eq!(json!([s.undo, s.redo]), history);
    run(&mut s, set(0.25)).unwrap();
    assert_eq!(s.doc.source, preview["source"]);
    assert_eq!(s.undo.len(), steps + 1);
    assert_eq!(read(&mut s, "plugin:a:level"), 30);
    assert_eq!(read(&mut s, "plugin:b:level"), 70);
    assert_eq!(read(&mut s, "track:keys:gain"), -18.);
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(s.doc.source, source);
    assert_eq!(read(&mut s, "plugin:a:level"), 5);
    assert_eq!(read(&mut s, "plugin:b:level"), 5);
    run(&mut s, json!({"op":"redo"})).unwrap();
    assert_eq!(read(&mut s, "plugin:b:level"), 70);
    assert_eq!(read(&mut s, "plugin:a:level"), 30);
    run(&mut s, json!({"op":"undo"})).unwrap();
    let path = s.path.clone();
    drop(s);
    let mut s = reopen(path);
    assert!(run(&mut s, set(1.)).is_err());
    assert_eq!(s.doc.source, source);
    assert!(s.plugins.active.is_empty());
    change(
        &mut s,
        json!({"action":"unbind","id":"space","address":"plugin:b:level"}),
    )
    .unwrap();
}

#[test]
fn linked_mix_targets_must_agree_before_any_instance_is_published() {
    let (_dir, mut s) = fixture();
    let grouped = s
        .doc
        .source
        .replace("finish", "track_group pair active gain keys bus\r\nfinish");
    fs::write(&s.path, &grouped).unwrap();
    s.external(Ok(grouped));
    make(&mut s);
    attach(&mut s, "a");
    change(
        &mut s,
        json!({"action":"bind","id":"space","address":"track:bus:gain",
        "min":-24,"max":0,"reverse":false}),
    )
    .unwrap();
    let before = json!([s.doc, s.undo, s.redo, s.plugins.index]);
    for action in [
        set(0.25),
        json!({"op":"preview_transaction","edits":[set(0.25)]}),
    ] {
        let error = run(&mut s, action).unwrap_err();
        assert!(error.1.contains("conflicting macro targets"), "{error:?}");
        assert_eq!(json!([s.doc, s.undo, s.redo, s.plugins.index]), before);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), s.doc.source);
        assert_eq!(read(&mut s, "plugin:a:level"), 5);
    }
    change(
        &mut s,
        json!({"action":"unbind","id":"space","address":"track:bus:gain"}),
    )
    .unwrap();
    let old = read(&mut s, "track:bus:gain").as_f64().unwrap();
    let steps = s.undo.len();
    run(&mut s, set(0.25)).unwrap();
    assert_eq!(read(&mut s, "track:bus:gain"), old - 6.);
    assert_eq!(read(&mut s, "plugin:a:level"), 30);
    assert_eq!(s.undo.len(), steps + 1);
    run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(read(&mut s, "track:bus:gain"), old);
    assert_eq!(read(&mut s, "plugin:a:level"), 5);
}

#[test]
fn mixed_macro_transactions_and_cross_instance_pins_never_publish_a_prefix() {
    let (_dir, mut s) = fixture();
    make(&mut s);
    attach(&mut s, "a");
    attach(&mut s, "b");
    change(
        &mut s,
        json!({"action":"unbind","id":"space","address":"plugin:b:level"}),
    )
    .unwrap();
    let pin = run(
        &mut s,
        json!({"op":"get_parameter","address":"plugin:a:level"}),
    )
    .unwrap()["parameter"]["macro_binding_id"]
        .clone();
    change(&mut s, json!({"action":"add","id":"other","name":"Other"})).unwrap();
    run(&mut s, set(0.75)).unwrap();
    run(&mut s, json!({"op":"undo"})).unwrap();
    let before = json!([s.doc, s.undo, s.redo, s.plugins.index]);
    let bind = json!({"action":"bind","id":"other","address":"plugin:b:level",
        "min":0,"max":100,"reverse":false,"binding_id":pin});
    assert_eq!(change(&mut s, bind).unwrap_err().0, "denied");
    let rename = json!({"op":"edit_parameter_macro","change":{"action":"rename","id":"space","name":"Moved"}});
    for op in ["transaction", "preview_transaction"] {
        for edits in [
            json!([{"op":"set_tempo","tempo":90},set(0.25)]),
            json!([set(0.5),{"op":"set_parameter","address":"plugin:a:level","value":2}]),
            json!([rename, set(0.5)]),
        ] {
            assert!(run(&mut s, json!({"op":op,"edits":edits})).is_err());
            assert_eq!(json!([s.doc, s.undo, s.redo, s.plugins.index]), before);
            assert_eq!(fs::read_to_string(&s.path).unwrap(), s.doc.source);
        }
    }
    let preview = run(&mut s, json!({"op":"preview_transaction","edits":[rename]})).unwrap();
    assert_eq!(json!([s.doc, s.undo, s.redo, s.plugins.index]), before);
    run(&mut s, json!({"op":"transaction","edits":[rename]})).unwrap();
    assert_eq!(s.doc.source, preview["source"]);
    let undo = run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(undo["history"]["edit"]["operation"], "edit_parameter_macro");
    assert_eq!(undo["history"]["edit"]["targets"][0], "macro:space");
}
