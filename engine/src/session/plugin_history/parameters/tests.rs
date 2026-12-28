//! No native modules, devices or audio are involved in these control tests.
use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command as Process,
    time::{Duration, Instant},
};
use tempfile::TempDir;

#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "tests/hosted.rs"]
mod hosted;
#[path = "tests/structured.rs"]
mod structured;
#[cfg(all(windows, target_arch = "x86_64"))]
#[path = "tests/timeline.rs"]
mod timeline;

const CID: &str = "FEDCBA9876543210FEDCBA9876543210";
const MIX: &str = "plugin:fx:mix";
const LFO: &str = "plugin:fx:lfo.points";

struct Demo {
    dir: TempDir,
    store: PathBuf,
    session: Session,
}

impl Demo {
    fn tool(&self, args: &[&str]) -> Value {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let out = Process::new("python")
            .current_dir(root)
            .args(["-I", "-S", "-B", "tools/adapters.py", "--root"])
            .arg(&self.store)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("examples/adapters/offline");
        let path = dir.path().join("Offline.velto");
        fs::copy(root.join("Offline.velto"), &path).unwrap();
        let blobs = dir.path().join(".velto-resources");
        fs::create_dir(&blobs).unwrap();
        for item in fs::read_dir(root.join(".velto-resources")).unwrap() {
            let file = item.unwrap();
            fs::copy(file.path(), blobs.join(file.file_name())).unwrap();
        }
        Self::register(dir, path)
    }

    fn register(dir: TempDir, path: PathBuf) -> Self {
        let session = Session::open(path, dir.path().join("settings.json"));
        assert_eq!(session.doc.error, None);
        let store = dir.path().join("store");
        let demo = Self {
            dir,
            store,
            session,
        };
        let hash = format!(
            "{:x}",
            Sha256::digest(include_bytes!(
                "../../../../../examples/adapters/mock-state.json"
            ))
        );
        demo.tool(&[
            "register",
            "examples/adapters/mock-state.json",
            "--approve",
            &hash,
            "--allow",
            "plugins.load",
        ]);
        demo
    }

    fn resolve(&self, id: &str, version: &str) -> Value {
        self.tool(&[
            "match",
            "--instance-id",
            id,
            "--format",
            "vst3",
            "--class-id",
            CID,
            "--version",
            version,
        ])
    }

    fn bind(&mut self, result: Value) -> Result<(), String> {
        let path = self.dir.path().join("match.json");
        fs::write(&path, result.to_string()).unwrap();
        self.session.bind_adapter_fixture(self.store.clone(), &path)
    }

    fn bound() -> Self {
        let mut demo = Self::new();
        demo.bind(demo.resolve("fx", "3.1.0")).unwrap();
        demo
    }
}

fn request(s: &mut Session, mut request: Value) -> Value {
    if matches!(
        request["op"].as_str(),
        Some(
            "transaction"
                | "preview_transaction"
                | "set_parameter"
                | "edit_plugin_parameter"
                | "undo"
                | "redo"
                | "apply"
        )
    ) && request.get("revision").is_none()
    {
        request["revision"] = s.doc.revision.into();
    }
    let cmd = serde_json::from_value(request).unwrap();
    serde_json::from_str(&s.dispatch_from(1, cmd, "mcp")).unwrap()
}

fn ok(s: &mut Session, request_body: Value) -> Value {
    let reply = request(s, request_body);
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

fn get(s: &mut Session, address: &str) -> Value {
    ok(s, json!({"op":"get_parameter","address":address}))["value"].clone()
}

fn set(address: &str, value: Value) -> Value {
    json!({"op":"set_parameter","address":address,"value":value})
}

#[test]
fn descriptors_distinguish_sources_instances_and_effective_permissions() {
    let mut demo = Demo::bound();
    let s = &mut demo.session;
    let all = ok(s, json!({"op":"query","entity":"parameters"}));
    assert_eq!(all["total"], 12);
    for i in 0..4 {
        let row = &all["items"][i];
        assert_eq!(row["provider"], "track");
        assert_eq!(row["readable"], true);
        assert_eq!(row["undoable"], true);
        assert_eq!(row["realtime"], false);
        assert_eq!(row["version"], 1);
    }
    let page = ok(
        s,
        json!({"op":"query","entity":"parameters","filter":{"instance_id":"fx"}}),
    );
    assert_eq!(page["total"], 8);
    let mix = ok(s, json!({"op":"get_parameter","address":MIX}))["parameter"].clone();
    assert_eq!(mix["param_id"], 42);
    assert_eq!(mix["class_id"], CID);
    assert_eq!(mix["instance_id"], "fx");
    assert_eq!(mix["plugin_version"], "3.1.0");
    assert_eq!(mix["state_version"], 1);
    assert_eq!(mix["adapter_id"], "demo.state");
    assert_eq!(mix["adapter_version"], "1.2.0");
    assert_eq!(mix["module_id"], Value::Null);
    assert_eq!(mix["provider"], "vst3");
    assert_eq!(mix["realtime"], false);
    assert_eq!(mix["automatable"], false);
    assert_eq!(mix["declared_automatable"], true);
    assert!(mix["step"].is_null());
    for row in page["items"].as_array().unwrap() {
        let result = ok(s, json!({"op":"get_parameter","address":row["address"]}));
        assert_eq!(result["parameter"], *row);
        assert_eq!(result["value"], row["value"]);
        if row["key"] == "voices" {
            assert_eq!(row["step"], 1.);
            assert_eq!(row["unit"], "voices");
        }
    }
    let choice = ok(
        s,
        json!({"op":"query","entity":"parameters","filter":{"address":"plugin:fx:mode"},
        "fields":["choices","provider","source"]}),
    );
    assert_eq!(
        choice["items"],
        json!([{"choices":["free","sync"],"provider":"macro","source":"macro.1"}])
    );
    assert_eq!(
        request(
            s,
            json!({"op":"query","entity":"parameters","filter":{"instance_id":"fx2"}})
        )["code"],
        "denied"
    );
    assert_eq!(
        request(s, json!({"op":"get_parameter","address":"plugin:fx2:mix"}))["code"],
        "denied"
    );
    assert_eq!(
        request(s, set("plugin:fx2:mix", json!(1)))["code"],
        "denied"
    );
    assert!(s.undo.is_empty());
}

#[test]
fn adapter_steps_use_native_units_for_reads_and_writes() {
    let demo = Demo::bound();
    let (_, mut binding) = demo.session.parameter_binding("fx").unwrap();
    let mut field = binding.field("mix").unwrap().clone();
    field.min = Some(-0.25);
    field.max = Some(0.75);
    field.step = Some(0.1);
    assert!(field.accepts(&ParameterValue::Number(0.05)));
    assert!(!field.accepts(&ParameterValue::Number(0.)));
    assert!((field.snap(0.066) - 0.05).abs() < 1e-12);
    for step in [-0.2, 0., f64::INFINITY] {
        field.step = Some(step);
        binding.fields = vec![field.clone()];
        assert!(binding.resolve().is_err());
    }
}

#[test]
fn structured_edits_preserve_opaque_bytes_and_share_one_history_entry() {
    let mut demo = Demo::bound();
    demo.bind(demo.resolve("fx2", "3.1.0")).unwrap();
    let s = &mut demo.session;
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    let before_bytes = s.plugins.active["fx"].capture().unwrap();
    let points = json!([{"id":"start","x":0.0,"y":0.5},{"id":"peak","x":0.4,"y":1.0},{"id":"end","x":1.0,"y":0.0}]);
    let edits = vec![
        set(MIX, json!(0.75)),
        set("plugin:fx:voices", json!(7)),
        set("plugin:fx:mode", json!("sync")),
        set("plugin:fx:enabled", json!(false)),
        set("plugin:fx:label", json!("Line\nTwo")),
        set(LFO, points.clone()),
    ];
    let preview = ok(s, json!({"op":"preview_transaction","edits":edits}));
    assert_eq!(s.doc.source, before);
    assert_eq!(
        fs::read_dir(demo.dir.path().join(".velto-resources"))
            .unwrap()
            .count(),
        2
    );
    assert!(s.undo.is_empty());
    ok(s, json!({"op":"transaction","edits":edits}));
    assert_eq!(s.doc.source, preview["source"]);
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.undo.len(), 1);
    for edit in &edits {
        assert_eq!(get(s, edit["address"].as_str().unwrap()), edit["value"]);
    }
    let changed = s.plugins.active["fx"].capture().unwrap();
    assert_eq!(changed.controller, before_bytes.controller);
    assert!(
        String::from_utf8(changed.component.clone())
            .unwrap()
            .ends_with("moduleOrder\t[\"b\",\"a\"]\nfuture\t{\"unrecognized\":1.0000}\n")
    );
    assert_eq!(s.plugins.active["fx2"].capture().unwrap(), before_bytes);
    assert_eq!(get(s, "plugin:fx2:mix"), 0.5);
    ok(s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), before_bytes);
    assert!(s.undo.is_empty());
    let original = get(s, LFO);
    ok(s, set(LFO, original));
    assert_eq!(s.doc.revision, revision + 2);
    ok(s, json!({"op":"redo"}));
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), changed);
    ok(s, set("track:keys:gain", json!(-4)));
    ok(s, json!({"op":"undo"}));
    assert_eq!(get(s, LFO), points);
    ok(s, set(MIX, json!(1)));
    let revision = s.doc.revision;
    ok(s, set(MIX, json!(1.0)));
    assert_eq!(s.doc.revision, revision);
}

#[test]
fn invalid_or_mixed_writes_never_publish_partial_state() {
    let mut demo = Demo::bound();
    let s = &mut demo.session;
    let before = s.doc.source.clone();
    let revision = s.doc.revision;
    for bad in [
        set(MIX, json!(1.1)),
        set("plugin:fx:voices", json!(1.25)),
        set("plugin:fx:voices", json!(0)),
        set("plugin:fx:mode", json!("fast")),
        set("plugin:fx:enabled", json!(1)),
        set("plugin:fx:label", json!("a".repeat(1025))),
        set("plugin:fx:model", json!("override")),
        set("plugin:fx:modules.order", json!("opaque")),
        set("plugin:fx2:mix", json!(0.1)),
        set("track:keys:gain", json!(-3)),
        set(LFO, json!([])),
        set(LFO, json!([{"id":"a","x":0,"y":0},{"id":"a","x":1,"y":1}])),
        set(
            LFO,
            json!([{"id":"a","x":0,"y":0},{"id":"b","x":0,"y":1},{"id":"c","x":1,"y":1}]),
        ),
        set(LFO, json!([{"id":"a","x":0,"y":0},{"id":"b","x":1,"y":-1}])),
        json!({"op":"set_parameter","address":MIX,"value":0,"record_at":1}),
    ] {
        let reply = request(
            s,
            json!({"op":"transaction","edits":[set(MIX,json!(0.8)),bad]}),
        );
        assert_eq!(reply["ok"], false, "{bad}");
    }
    assert_eq!(
        request(s, json!({"op":"get_parameter","address":MIX,"beat":1}))["code"],
        "invalid"
    );
    assert_eq!(
        request(
            s,
            json!({"op":"set_parameter","address":MIX,"value":0,"revision":revision-1})
        )["code"],
        "conflict"
    );
    assert_eq!(get(s, MIX), 0.5);
    assert!(s.undo.is_empty());
    assert_eq!(s.doc.revision, revision);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
    assert_eq!(
        fs::read_dir(demo.dir.path().join(".velto-resources"))
            .unwrap()
            .count(),
        2
    );
}

#[test]
fn stale_grants_degrade_to_standard_readback_without_retargeting_writes() {
    let mut demo = Demo::new();
    assert!(demo.bind(demo.resolve("fx", "3.1.1")).is_err());
    let valid = demo.resolve("fx", "3.1.0");
    for key in [
        "permissions",
        "sha256",
        "class_id",
        "adapter_version",
        "plugin_version",
        "parameters",
        "registry_sha256",
    ] {
        let mut bad = valid.clone();
        bad[key] = Value::Null;
        assert!(demo.bind(bad).is_err(), "{key}");
    }
    demo.bind(valid.clone()).unwrap();
    ok(&mut demo.session, set(MIX, json!(0.7)));
    demo.tool(&["disable", "demo.state"]);
    assert!(demo.bind(valid).is_err());
    let s = &mut demo.session;
    let page = ok(
        s,
        json!({"op":"query","entity":"parameters","filter":{"instance_id":"fx"}}),
    );
    assert_eq!(page["total"], 1);
    assert_eq!(page["items"][0]["writable"], false);
    assert_eq!(
        page["items"][0]["fallback"],
        "registry_changed_or_unavailable"
    );
    assert_eq!(get(s, MIX), 0.7);
    assert_eq!(request(s, set(MIX, json!(1)))["code"], "denied");
    assert_eq!(
        request(s, json!({"op":"get_parameter","address":LFO}))["code"],
        "denied"
    );
    ok(s, json!({"op":"undo"}));
    assert_eq!(get(s, MIX), 0.5);
    assert_eq!(request(s, set(MIX, json!(0.1)))["code"], "denied");
    let mut reopened = Session::open(s.path.clone(), demo.dir.path().join("new.json"));
    assert_eq!(
        request(&mut reopened, json!({"op":"get_parameter","address":MIX}))["code"],
        "denied"
    );
}

#[test]
fn per_field_priority_does_not_route_around_read_only_or_missing_sources() {
    let demo = Demo::bound();
    let (_, mut binding) = demo.session.parameter_binding("fx").unwrap();
    let mut mix = binding.field("mix").unwrap().clone();
    mix.writable = false;
    let mut state = mix.clone();
    state.provider = Provider::PluginState;
    state.source = json!("other");
    state.writable = true;
    let mut gui = state.clone();
    gui.key = "editor".into();
    gui.provider = Provider::Window;
    let mut vendor = state.clone();
    vendor.key = "voices".into();
    vendor.provider = Provider::VendorApi;
    let mut cc = vendor.clone();
    cc.provider = Provider::MidiCc;
    cc.source = json!(11);
    let mut blind = cc.clone();
    blind.key = "expression".into();
    blind.readable = false;
    binding.fields = vec![state, cc, gui, mix, vendor, blind];
    binding.resolve().unwrap();
    assert_eq!(binding.field("mix").unwrap().provider, Provider::Vst3);
    assert!(!binding.field("mix").unwrap().writable);
    assert_eq!(
        binding.field("voices").unwrap().provider,
        Provider::VendorApi
    );
    assert!(binding.field("editor").is_err());
    assert!(binding.field("expression").is_err());
}

#[test]
fn script_snapshots_previews_and_nested_macros_check_both_permissions() {
    let mut demo = Demo::bound();
    let s = &mut demo.session;
    let source = r#"def run(ctx):
    if 'project.read' in ctx.capabilities:
        rows = [p for p in ctx.project.parameters if p.address == 'plugin:fx:mix']
        assert bool(rows) == ('plugins.read' in ctx.capabilities)
        if rows:
            assert rows[0].param_id == 42 and rows[0].value == 0.5
    if ctx.trigger.id == 'user.nested':
        ctx.actions.invoke('user.macro')
    elif ctx.trigger.id == 'user.order':
        row = next(p for p in ctx.project.parameters if p.address == 'plugin:fx:modules.order')
        with ctx.transaction() as tx:
            tx.edit_plugin_parameter(row.address, version=row.edit.version, binding_id=row.edit.binding_id,
                                     change=dict(action='move_item', id='a', position=0))
    else:
        with ctx.transaction() as tx:
            tx.set_parameter('plugin:fx:mix', 0.75)
            if 'project.read' in ctx.capabilities and rows:
                row = next(p for p in ctx.project.parameters if p.address == 'plugin:fx:modules.order')
                tx.edit_plugin_parameter(row.address, version=row.edit.version, binding_id=row.edit.binding_id,
                                         change=dict(action='move_item', id='a', position=0))
"#;
    fs::write(demo.dir.path().join("check.py"), source).unwrap();
    let script = |id: &str, permissions: &[&str]| {
        json!({"id":id,"name":id,"description":"Check permission",
        "path":"check.py","sha256":format!("{:x}",Sha256::digest(source)),"permissions":permissions})
    };
    let macro_entry = |id: &str, permissions: &[&str]| {
        json!({"id":id,"name":id,"description":"Set mix",
        "permissions":permissions,"edits":[set(MIX,json!(0.75))]})
    };
    let path = demo.dir.path().join("actions.json");
    fs::write(
        &path,
        json!({"actions":[
            script("user.missing",&["project.read","project.write"]),
            script("user.plugin",&["plugins.read","plugins.write"]),
            script("user.order",&["project.read","plugins.read","project.write"]),
            script("user.nested",&["project.write","actions.invoke"]),
            script("user.valid",&["project.read","plugins.read","project.write","plugins.write"]),
            macro_entry("user.macro",&["project.write","plugins.write"]),
            macro_entry("user.denied",&["project.write"])
        ]})
        .to_string(),
    )
    .unwrap();
    s.trust_actions(path).unwrap();
    let run = |s: &mut Session, id: &str, preview: bool| {
        let cmd = serde_json::from_value(json!({"op":"execute_action","id":id,"preview":preview}))
            .unwrap();
        let reply: Value = serde_json::from_str(&s.dispatch_from(2, cmd, "cli")).unwrap();
        if reply["ok"] == false {
            return reply;
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            s.poll_automation();
            let status = s
                .execute(
                    serde_json::from_value(
                        json!({"op":"get_actions_status","job":reply["result"]["job"]}),
                    )
                    .unwrap(),
                )
                .unwrap();
            let task = &status["tasks"][0];
            if task["state"] != "running" {
                return task.clone();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    for id in [
        "user.denied",
        "user.missing",
        "user.plugin",
        "user.nested",
        "user.order",
    ] {
        let task = run(s, id, false);
        assert_eq!(task["code"], "denied", "{task}");
    }
    assert_eq!(run(s, "user.missing", true)["code"], "denied");
    assert_eq!(run(s, "user.order", true)["code"], "denied");
    let preview = run(s, "user.valid", true);
    assert_eq!(preview["state"], "completed", "{preview}");
    assert!(s.undo.is_empty());
    assert_eq!(run(s, "user.valid", false)["state"], "completed");
    assert_eq!(get(s, MIX), 0.75);
    assert_eq!(get(s, "plugin:fx:modules.order"), json!(["a", "b"]));
    assert_eq!(s.undo.len(), 1);
}

#[test]
fn placed_fixture_presets_and_parameters_use_existing_adapter_and_history() {
    let mut demo = Demo::bound();
    let s = &mut demo.session;
    let edit = |e: Value| json!({"op":"transaction","edits":[e]});
    let place = |class: &str| {
        edit(
            json!({"op":"edit_plugin_device","action":"place","instance":"fx","track":"keys","class_id":class}),
        )
    };
    assert_eq!(
        request(s, place("00112233445566778899AABBCCDDEEFF"))["code"],
        "denied"
    );
    assert!(s.undo.is_empty());
    ok(s, place(CID));
    let before = s.plugins.active["fx"].capture().unwrap();
    let preset = ok(s, json!({"op":"list_plugin_devices"}))["devices"][0]["preset"].clone();
    ok(s, set(MIX, json!(0.75)));
    let after = s.plugins.active["fx"].capture().unwrap();
    assert_ne!(after, before);
    assert_eq!(after.controller, before.controller);
    ok(
        s,
        edit(json!({"op":"edit_plugin_device","action":"bypass","instance":"fx","bypassed":true})),
    );
    let recall =
        edit(json!({"op":"edit_plugin_device","action":"preset","instance":"fx","preset":preset}));
    ok(s, recall.clone());
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), before);
    assert_eq!(get(s, MIX), 0.5);
    assert_eq!(s.undo.len(), 4);
    ok(s, json!({"op":"undo"}));
    assert_eq!(get(s, MIX), 0.75);
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), after);
    ok(s, json!({"op":"undo"}));
    assert!(
        !s.project()
            .unwrap()
            .plugin_devices()
            .next()
            .unwrap()
            .3
            .bypassed
    );
    ok(s, json!({"op":"undo"}));
    assert_eq!(get(s, MIX), 0.5);
    for _ in 0..3 {
        ok(s, json!({"op":"redo"}));
    }
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), before);
    ok(s, json!({"op":"undo"}));
    let history = (
        s.doc.revision,
        s.doc.source.clone(),
        s.undo.clone(),
        s.redo.clone(),
    );
    fs::write(demo.store.join("adapters.json"), "{}").unwrap();
    assert_eq!(request(s, recall)["code"], "denied");
    assert_eq!(
        history,
        (
            s.doc.revision,
            s.doc.source.clone(),
            s.undo.clone(),
            s.redo.clone()
        )
    );
    assert_eq!(s.plugins.active["fx"].capture().unwrap(), after);
}
