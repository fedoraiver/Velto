//! Silent public operations against the registered Velto fixture.
use super::*;

const ORDER: &str = "plugin:fx:modules.order";

fn descriptor(s: &mut Session, address: &str) -> Value {
    ok(s, json!({"op":"get_parameter","address":address}))["parameter"].clone()
}

fn change(row: &Value, change: Value) -> Value {
    json!({"op":"edit_plugin_parameter","address":row["address"],
        "version":row["edit"]["version"],"binding_id":row["edit"]["binding_id"],"change":change})
}

fn point(action: &str, id: &str, x: f64, y: f64) -> Value {
    json!({"action":action,"point":{"id":id,"x":x,"y":y}})
}

fn move_item(id: &str, position: usize) -> Value {
    json!({"action":"move_item","id":id,"position":position})
}

#[test]
fn point_gesture_previews_once_per_sample_and_commits_once_on_release() {
    let mut demo = Demo::bound();
    let s = &mut demo.session;
    let row = descriptor(s, LFO);
    assert_eq!(row["edit"]["version"], 1);
    assert_eq!(
        row["edit"]["actions"],
        json!(["insert_point", "move_point", "remove_point"])
    );
    assert_eq!(row["unit"], "normalized");
    let start = s.plugins.active["fx"].capture().unwrap();
    let revision = s.doc.revision;
    let original = s.doc.source.clone();
    let mut last = Value::Null;
    let mut preview = Value::Null;
    for i in 1..=8 {
        last = change(&row, point("move_point", "start", 0., i as f64 / 8.));
        preview = ok(
            s,
            json!({"op":"preview_transaction","revision":revision,"edits":[last]}),
        );
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty());
        assert_eq!(s.plugins.active["fx"].capture().unwrap(), start);
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    assert_eq!(
        fs::read_dir(demo.dir.path().join(".velto-resources"))
            .unwrap()
            .count(),
        2
    );
    ok(s, last.clone());
    assert_eq!(s.doc.source, preview["source"]);
    assert_eq!(get(s, LFO)[0]["y"], 1.0);
    assert_eq!(s.undo.len(), 1);
    let changed = s.plugins.active["fx"].capture().unwrap();
    assert_eq!(changed.controller, start.controller);
    ok(s, json!({"op":"undo"}));
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), start);
    // Returning to the same value must not canonicalize the original JSON.
    let reset = change(&row, point("move_point", "start", 0., 0.5));
    let unchanged = ok(s, json!({"op":"transaction","edits":[last,reset]}));
    assert_eq!(unchanged["changed"], false);
    assert_eq!(s.doc.revision, revision + 2);
    assert!(s.undo.is_empty());
    assert_eq!(s.redo.len(), 1);
    ok(s, json!({"op":"redo"}));
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), changed);
    last["revision"] = json!(revision);
    assert_eq!(request(s, last)["code"], "conflict");
}

#[test]
fn lfo_and_module_moves_share_one_snapshot_with_standard_values_and_opaque_data() {
    let mut demo = Demo::bound();
    let s = &mut demo.session;
    let order = descriptor(s, ORDER);
    assert_eq!(order["edit"]["actions"], json!(["move_item"]));
    assert_eq!(order["value"], json!(["b", "a"]));
    assert_eq!(order["source"], "moduleOrder");
    assert_eq!(order["unit"], "module_id");
    assert_eq!(order["provider"], "plugin_state");
    assert_eq!(order["param_id"], Value::Null);
    for key in ["readable", "writable", "undoable"] {
        assert_eq!(order[key], true);
    }
    for key in ["automatable", "realtime"] {
        assert_eq!(order[key], false);
    }
    assert_eq!(descriptor(s, MIX)["edit"], Value::Null);
    let lfo = descriptor(s, LFO);
    let before = s.plugins.active["fx"].capture().unwrap();
    let edits = json!([
        change(&lfo, point("insert_point", "peak", 0.5, 0.75)),
        change(&order, move_item("a", 0)),
        set(MIX, json!(0.25)),
        change(&lfo, point("move_point", "peak", 0.375, 1.0))
    ]);
    let preview = ok(s, json!({"op":"preview_transaction","edits":edits}));
    let result = ok(s, json!({"op":"transaction","edits":edits}));
    assert_eq!(result["count"], 4);
    assert_eq!(s.doc.source, preview["source"]);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(get(s, ORDER), json!(["a", "b"]));
    assert_eq!(get(s, LFO)[1], json!({"id":"peak","x":0.375,"y":1.0}));
    assert_eq!(get(s, MIX), 0.25);
    let after = s.plugins.active["fx"].capture().unwrap();
    assert_eq!(before.controller, after.controller);
    assert!(
        after
            .component
            .ends_with(b"moduleOrder\t[\"a\",\"b\"]\nfuture\t{\"unrecognized\":1.0000}\n")
    );
    ok(s, json!({"op":"undo"}));
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), before);
    assert!(s.undo.is_empty());
    ok(s, json!({"op":"redo"}));
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), after);
    ok(
        s,
        json!({"op":"transaction","edits":[
            set(ORDER,json!(["b","a"])),change(&lfo,json!({"action":"remove_point","id":"peak"}))
        ]}),
    );
    assert_eq!(get(s, ORDER), order["value"]);
    assert_eq!(get(s, LFO), lfo["value"]);
    ok(s, json!({"op":"undo"}));
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), after);
}

#[test]
fn six_module_chain_preserves_binary_extensions_and_controller_byte_for_byte() {
    let mut demo = Demo::bound();
    let s = &mut demo.session;
    let target = Target {
        instance: "fx",
        plugin: "mock_state",
        version: 1,
    };
    let mut initial = s.plugins.active["fx"].capture().unwrap();
    let index = initial
        .component
        .windows(b"moduleOrder\t".len())
        .position(|w| w == b"moduleOrder\t")
        .unwrap();
    initial.component.truncate(index);
    initial
        .component
        .extend_from_slice(b"futureA\t\xff\x00\x80\nmoduleOrder\t");
    let start = initial.component.len();
    initial
        .component
        .extend_from_slice(br#"["a","b","c","d","e","f"]"#);
    let end = initial.component.len();
    initial
        .component
        .extend_from_slice(b"\nfutureB\t{ \"decimal\": 1.0000 }\n");
    initial.controller = Some(vec![0xff, 0, 1, 2, 0x80, 0x0a, 0]);
    s.edit_plugin_state(s.doc.revision, target, |state| {
        *state = initial.clone();
        Ok(())
    })
    .unwrap();
    let row = descriptor(s, ORDER);
    let count = s.undo.len();
    let edits = json!([
        change(&row, move_item("b", 4)),
        change(&row, move_item("f", 2))
    ]);
    ok(s, json!({"op":"transaction","edits":edits}));
    let mut expected = initial.clone();
    expected.component[start..end].copy_from_slice(br#"["a","c","f","d","e","b"]"#);
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), expected);
    assert_eq!(s.undo.len(), count + 1);
    ok(s, json!({"op":"undo"}));
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), initial);
    ok(s, json!({"op":"redo"}));
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), expected);
}

#[test]
fn bad_versions_grants_and_permutations_cannot_partially_publish_or_retarget() {
    let mut demo = Demo::bound();
    demo.bind(demo.resolve("fx2", "3.1.0")).unwrap();
    let s = &mut demo.session;
    let row = descriptor(s, ORDER);
    let lfo = descriptor(s, LFO);
    let valid = change(&row, move_item("a", 0));
    let mut version = valid.clone();
    version["version"] = json!(2);
    let mut instance = valid.clone();
    instance["address"] = json!("plugin:fx2:modules.order");
    assert_eq!(request(s, instance)["code"], "denied");
    let mut field = valid.clone();
    field["binding_id"] = lfo["edit"]["binding_id"].clone();
    assert_eq!(request(s, field)["code"], "denied");
    let mut standard = valid.clone();
    standard["address"] = json!(MIX);
    assert_eq!(request(s, standard)["code"], "denied");
    let mut stale = valid.clone();
    stale["binding_id"] = json!("0".repeat(64));
    assert_eq!(request(s, stale)["code"], "denied");
    let before = s.plugins.active["fx"].capture().unwrap();
    let revision = s.doc.revision;
    for bad in [
        version,
        set(ORDER, json!(["a", "a"])),
        set(ORDER, json!(["a"])),
        set(ORDER, json!(["a", "other"])),
        set(ORDER, json!(["a", "b", "c"])),
        change(&row, move_item("missing", 0)),
        change(&row, move_item("a", 2)),
        change(&row, point("insert_point", "peak", 0.4, 0.8)),
        change(&lfo, point("insert_point", "start", 0.4, 0.8)),
        change(&lfo, point("move_point", "start", 0.2, 0.8)),
        change(&lfo, point("move_point", "missing", 0.1, 0.8)),
        change(&lfo, json!({"action":"remove_point","id":"end"})),
        change(&lfo, json!({"action":"remove_point","id":"missing"})),
        change(
            &lfo,
            json!({"action":"remove_point","id":"start","force":true}),
        ),
    ] {
        assert_eq!(
            request(
                s,
                json!({"op":"transaction","edits":[set(MIX,json!(0.75)),bad]})
            )["code"],
            "invalid",
            "{bad}"
        );
    }
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), before);
    assert!(s.undo.is_empty());
    demo.tool(&["disable", "demo.state"]);
    let s = &mut demo.session;
    assert_eq!(request(s, valid)["code"], "denied");
    assert_eq!(descriptor(s, MIX)["param_id"], 42);
    assert_eq!(descriptor(s, MIX)["writable"], false);
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), before);
}

#[derive(Clone, Copy)]
enum Fault {
    Readback,
    Fingerprint,
    Capability,
    Version,
    Controller,
}

// The proposed bytes pass scratch validation. The detached adapter then
// changes identity, capabilities, field interpretation or captured bytes.
struct Divergent {
    inner: Box<dyn Adapter>,
    fault: Fault,
    staged: bool,
}

impl Adapter for Divergent {
    fn stage(&self, state: &Snapshot) -> Result<Box<dyn Adapter>, String> {
        Ok(Box::new(Self {
            inner: self.inner.stage(state)?,
            fault: self.fault,
            staged: true,
        }))
    }
    fn capture(&self) -> Result<Snapshot, String> {
        let mut state = self.inner.capture()?;
        if self.staged && matches!(self.fault, Fault::Controller) {
            state.controller = None;
        }
        Ok(state)
    }
    fn parameters(&self) -> Option<&dyn Access> {
        Some(self)
    }
}

impl Access for Divergent {
    fn binding(&self) -> Result<Binding, String> {
        let mut b = self.inner.parameters().unwrap().binding()?;
        if self.staged {
            match self.fault {
                Fault::Fingerprint => {
                    b.module = Some(Module {
                        id: "changed".into(),
                        fingerprint: "f".repeat(64),
                    })
                }
                Fault::Version => b.plugin_version = "3.1.1".into(),
                Fault::Capability => {
                    for field in &mut b.fields {
                        field.writable = false;
                    }
                }
                _ => {}
            }
        }
        Ok(b)
    }
    fn read(&self, state: &Snapshot, field: &Definition) -> Result<ParameterValue, String> {
        if self.staged && matches!(self.fault, Fault::Readback) && field.key == "modules.order" {
            return Ok(ParameterValue::Order(vec!["b".into(), "a".into()]));
        }
        self.inner.parameters().unwrap().read(state, field)
    }
    fn write(
        &self,
        state: &mut Snapshot,
        field: &Definition,
        value: &ParameterValue,
    ) -> Result<(), String> {
        self.inner.parameters().unwrap().write(state, field, value)
    }
}

#[test]
fn changed_staged_adapter_or_failed_readback_preserves_active_streams_and_redo() {
    for (fault, code) in [
        (Fault::Fingerprint, "denied"),
        (Fault::Version, "denied"),
        (Fault::Capability, "denied"),
        (Fault::Readback, "invalid"),
        (Fault::Controller, "invalid"),
    ] {
        let mut demo = Demo::bound();
        let s = &mut demo.session;
        ok(s, set("track:keys:gain", json!(-3)));
        ok(s, json!({"op":"undo"}));
        let before = s.plugins.active["fx"].capture().unwrap();
        let history = (s.doc.revision, s.undo.clone(), s.redo.clone());
        let edit = change(&descriptor(s, ORDER), move_item("a", 0));
        let inner = s.plugins.active.remove("fx").unwrap();
        s.plugins.active.insert(
            "fx".into(),
            Box::new(Divergent {
                inner,
                fault,
                staged: false,
            }),
        );
        for op in ["preview_transaction", "transaction"] {
            assert_eq!(request(s, json!({"op":op,"edits":[edit]}))["code"], code);
            assert_eq!((s.doc.revision, s.undo.clone(), s.redo.clone()), history);
            assert_eq!(s.plugins.active["fx"].capture().unwrap(), before);
            assert_eq!(fs::read_to_string(&s.path).unwrap(), s.doc.source);
            assert_eq!(
                fs::read_dir(demo.dir.path().join(".velto-resources"))
                    .unwrap()
                    .count(),
                2
            );
        }
    }
}
