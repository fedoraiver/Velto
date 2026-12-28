//! The only child is the local mapping tool running a synthetic adapter.
use super::*;
use sha2::{Digest, Sha256};
use std::{fs, process::Command};
use tempfile::TempDir;

#[path = "tests/editor.rs"]
pub(super) mod editor;

const CID: &str = "ABCDEF1234567890ABCDEF1234567890";

fn hash(path: &Path) -> String {
    format!("{:x}", Sha256::digest(fs::read(path).unwrap()))
}

struct Demo {
    session: Session,
    store: PathBuf,
    path: PathBuf,
    pin: String,
    _temp: TempDir,
}

fn tool(store: &Path, args: &[&str]) -> Value {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let out = Command::new("python")
        .current_dir(root)
        .args(["-I", "-S", "-B", "tools/adapters.py", "--root"])
        .arg(store)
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

impl Demo {
    fn copy_example(temp: &TempDir, name: &str, file: &str) -> (PathBuf, PathBuf) {
        let example = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("examples/adapters")
            .join(name);
        let project = temp.path().join(file);
        fs::copy(example.join(file), &project).unwrap();
        let blobs = temp.path().join(".velto-resources");
        fs::create_dir(&blobs).unwrap();
        for item in fs::read_dir(example.join(".velto-resources")).unwrap() {
            let item = item.unwrap();
            fs::copy(item.path(), blobs.join(item.file_name())).unwrap();
        }
        (example, project)
    }

    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let (example, project) = Self::copy_example(&temp, "controls", "Controls.velto");
        let store = temp.path().join("store");
        let path = temp.path().join("plan.json");
        let manifest = example.join("adapter.json");
        let preset = example.join("preset.json");
        let sha = hash(&manifest);
        let grants = [
            "--approve",
            &sha,
            "--allow",
            "code.run",
            "--allow",
            "plugins.load",
            "--allow",
            "files.read",
        ];
        tool(
            &store,
            &[&["register", manifest.to_str().unwrap()][..], &grants].concat(),
        );
        let reply = tool(
            &store,
            &[
                &[
                    "run",
                    "--format",
                    "vst3",
                    "--class-id",
                    CID,
                    "--version",
                    "2.0.0",
                    "--instance-id",
                    "synth",
                    "--vendor",
                    "voiceCount",
                    "--preset",
                    preset.to_str().unwrap(),
                    "--preset-sha256",
                    &hash(&preset),
                    "--output",
                    path.to_str().unwrap(),
                    "--timeout-ms",
                    "10000",
                ][..],
                &grants,
            ]
            .concat(),
        );
        let pin = reply["sha256"].as_str().unwrap().to_owned();
        let session = Session::open(project, temp.path().join("settings.json"));
        assert_eq!(session.doc.error, None);
        Self {
            session,
            store,
            path,
            pin,
            _temp: temp,
        }
    }

    fn bind(&mut self) -> Result<(), String> {
        self.session
            .bind_adapter_runtime(self.store.clone(), &self.path, &self.pin, None)
    }

    fn call(&mut self, mut body: Value) -> Value {
        if body["op"] != "query" && body["op"] != "get_parameter" {
            body["revision"] = json!(self.session.doc.revision);
        }
        let cmd = serde_json::from_value(body).unwrap();
        serde_json::from_str(&self.session.dispatch_from(1, cmd, "mcp")).unwrap()
    }

    fn get(&mut self, key: &str) -> Value {
        let reply =
            self.call(json!({"op":"get_parameter","address":format!("plugin:synth:{key}")}));
        assert_eq!(reply["ok"], true, "{reply}");
        reply["result"]["parameter"].clone()
    }
}

fn set(key: &str, value: Value) -> Value {
    json!({"op":"set_parameter","address":format!("plugin:synth:{key}"),"value":value})
}

#[test]
fn verified_routes_share_parameter_operations_and_detached_readback() {
    let mut demo = Demo::new();
    assert_eq!(demo.call(set("level", json!(0.3)))["code"], "denied");
    demo.bind().unwrap();
    assert!(demo.bind().is_err());
    let row = demo.get("level");
    assert_eq!(row["instance_id"], "synth");
    assert_eq!(row["plugin_id"], PLUGIN);
    assert_eq!(row["class_id"], CID);
    assert_eq!(row["adapter_id"], "demo.controls");
    assert_eq!(row["adapter_version"], "1.0.0");
    assert_eq!(row["plugin_version"], "2.0.0");
    assert_eq!(row["param_id"], 42);
    assert_eq!(
        row["write_source"],
        json!({"provider":"macro","source":"macro.level","id":"level_macro"})
    );
    assert_eq!(row["realtime"], false);
    assert_eq!(demo.get("expression")["value"], 110);
    assert_eq!(demo.get("program")["value"], 12);
    let before = demo.session.doc.source.clone();
    let edits = json!([
        set("expression", json!(12)),
        set("level", json!(0.75)),
        set("brightness", json!(0.55)),
        set("voices", json!(9))
    ]);
    let preview = demo.call(json!({"op":"preview_transaction","edits":edits}));
    assert_eq!(preview["ok"], true, "{preview}");
    assert_eq!(demo.session.doc.source, before);
    let reply = demo.call(json!({"op":"transaction","edits":edits}));
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(demo.get("level")["value"], 0.75);
    assert_eq!(demo.get("expression")["value"], 12);
    let state = demo.session.plugins.active["synth"].capture().unwrap();
    assert!(state.component.ends_with(b"\n0.75\n0.55\n115\n9\n"));
    assert_eq!(demo.session.undo.len(), 1);
    assert_eq!(demo.call(json!({"op":"undo"}))["ok"], true);
    assert_eq!(demo.session.doc.source, before);
    assert_eq!(demo.get("expression")["value"], 110);
    assert_eq!(demo.call(json!({"op":"redo"}))["ok"], true);
    assert_eq!(
        demo.session.plugins.active["synth"].capture().unwrap(),
        state
    );
}

#[test]
fn invalid_and_revoked_controls_never_overwrite_stored_state() {
    let mut demo = Demo::new();
    demo.bind().unwrap();
    let before = demo.session.doc.source.clone();
    let revision = demo.session.doc.revision;
    for bad in [
        set("expression", json!(128)),
        set("expression", json!(1.5)),
        set("program", json!(1)),
        set("level_macro", json!(0.25)),
        set("voices", json!(-1)),
    ] {
        let reply = demo.call(json!({"op":"transaction","edits":[set("level",json!(0.8)),bad]}));
        assert_eq!(reply["ok"], false, "{reply}");
    }
    tool(&demo.store, &["disable", "demo.controls"]);
    let page =
        demo.call(json!({"op":"query","entity":"parameters","filter":{"instance_id":"synth"}}));
    assert_eq!(page["result"]["total"], 1, "{page}");
    let row = demo.get("level");
    assert_eq!(row["value"], 0.5);
    assert_eq!(row["writable"], false);
    assert_eq!(row["fallback"], "registry_changed_or_unavailable");
    assert!(row.get("write_source").is_none());
    for key in ["level", "voices", "brightness", "expression", "program"] {
        assert_eq!(demo.call(set(key, json!(1)))["code"], "denied");
    }
    assert_eq!(demo.session.doc.revision, revision);
    assert_eq!(fs::read_to_string(&demo.session.path).unwrap(), before);
    assert!(demo.session.undo.is_empty());
}

#[test]
fn identity_and_capability_checks_are_independent_of_the_plan_pin() {
    let mut demo = Demo::new();
    let original: Value = serde_json::from_slice(&fs::read(&demo.path).unwrap()).unwrap();
    let route = |key: &str| {
        original["routes"]
            .as_array()
            .unwrap()
            .iter()
            .position(|row| row["key"] == key)
            .unwrap()
    };
    let level = format!("/routes/{}/write", route("level"));
    let cc = format!("/routes/{}/cc/0", route("expression"));
    demo.pin = "0".repeat(64);
    assert!(demo.bind().is_err());
    for (pointer, value) in [
        ("/version", json!(2)),
        ("/binding/instance_id", json!("other")),
        ("/binding/plugin_version", json!("2.0.1")),
        ("/binding/class_id", json!("1".repeat(32))),
        ("/binding/adapter_version", json!("9.0.0")),
        ("/binding/sha256", json!("f".repeat(64))),
        ("/handler_sha256", json!("a".repeat(64))),
        ("/binding/permissions", json!(["plugins.load"])),
        ("/binding/parameters/0/writable", json!(true)),
        (level.as_str(), json!("level")),
        (level.as_str(), json!("brightness")),
        (cc.as_str(), json!(0)),
        ("/vendors", json!([])),
        ("/preset/values/programNumber", json!(128)),
    ] {
        let mut plan = original.clone();
        assert_ne!(plan.pointer(pointer), Some(&value), "{pointer}");
        *plan.pointer_mut(pointer).unwrap() = value;
        fs::write(&demo.path, plan.to_string()).unwrap();
        demo.pin = hash(&demo.path);
        assert!(demo.bind().is_err(), "{pointer}");
        assert!(demo.session.plugins.active.is_empty());
    }
}
