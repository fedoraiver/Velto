//! All images are inert bytes. These tests exercise only manifest admission.
use super::{Runtime, load, load_approved};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const IMAGE: &[u8] = b"\0\xffunloaded";
const BINARY: &str = "bin/private.wasm";

#[test]
fn stop_sounds_accepts_only_an_omitted_or_explicit_track_id() {
    use crate::api::Command;

    let catalog = super::builtin();
    let action = &catalog["velto.stop_sounds"].info;
    assert_eq!(action["handler"], "stop_sounds");
    assert_eq!(action["permissions"], json!(["transport.write"]));
    assert_eq!(action["undo"], "session");
    assert_eq!(action["expose_to_mcp"], true);
    let schema = &action["inputSchema"];
    assert_eq!(schema["required"], json!([]));
    assert_eq!(schema["properties"].as_object().unwrap().len(), 1);
    assert_eq!(schema["properties"]["track"]["type"], "string");
    for (request, expected) in [
        (json!({"op":"stop_sounds"}), None),
        (json!({"op":"stop_sounds","track":"keys"}), Some("keys")),
    ] {
        let Command::StopSounds { track } = serde_json::from_value(request).unwrap() else {
            panic!("Expected stop_sounds");
        };
        assert_eq!(track.as_deref(), expected);
    }
    for request in [
        json!({"op":"stop_sounds","track":null}),
        json!({"op":"stop_sounds","track":2}),
        json!({"op":"stop_sounds","revision":1}),
        json!({"op":"stop_sounds","target":"keys"}),
    ] {
        assert!(serde_json::from_value::<Command>(request).is_err());
    }
}

#[test]
fn levels_action_exposes_project_and_optional_track_with_transport_permission() {
    let catalog = super::builtin();
    let action = &catalog["velto.reset_levels"].info;
    assert_eq!(action["permissions"], json!(["transport.write"]));
    assert_eq!(action["undo"], "session");
    assert_eq!(action["inputSchema"]["required"], json!(["project"]));
    assert!(action["inputSchema"]["properties"]["track"].is_object());
    assert!(
        action["description"]
            .as_str()
            .unwrap()
            .contains("status.levels")
    );
    for request in [
        json!({"op":"reset_levels"}),
        json!({"op":"reset_levels","project":"demo","revision":42}),
        json!({"op":"reset_levels","project":"demo","track":2}),
    ] {
        assert!(serde_json::from_value::<crate::api::Command>(request).is_err());
    }
}

fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn setup() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("actions.json");
    fs::create_dir(dir.path().join("bin")).unwrap();
    fs::write(dir.path().join(BINARY), IMAGE).unwrap();
    (dir, manifest)
}

fn entry() -> Value {
    json!({
        "id":"user.inspect", "name":"Inspect", "description":"Read the selection.",
        "path":BINARY, "sha256":digest(IMAGE), "permissions":["selection.read"],
        "rust":{"id":"org.velto.rust_demo","version":"1.0.0","abi":1,"runtime":"wasm"}
    })
}

fn write(path: &Path, actions: &[Value]) -> String {
    let raw = format!("\u{feff}{}\r\n", json!({"actions":actions}));
    fs::write(path, &raw).unwrap();
    digest(raw.as_bytes())
}

fn rejected(path: &Path, actions: &[Value]) -> String {
    let pin = write(path, actions);
    let error = load_approved(path, Some(&pin))
        .err()
        .expect("invalid manifest");
    assert!(!error.contains(BINARY) && !error.contains(&pin) && !error.contains(&digest(IMAGE)));
    error
}

fn native_fixture() -> (&'static str, Vec<u8>) {
    if cfg!(target_os = "macos") {
        // Only the Mach-O header and LC_BUILD_VERSION, without code.
        let header = [0xfeed_facfu32, 0x0100_000c, 0, 6, 1, 24, 0, 0];
        let build = [0x32, 24, 1, 0, 0, 0];
        let bytes = header
            .into_iter()
            .chain(build)
            .flat_map(u32::to_le_bytes)
            .collect();
        ("private.dylib", bytes)
    } else {
        ("private.dll", IMAGE.to_vec())
    }
}

#[test]
fn rust_manifest_requires_exact_raw_approval_and_keeps_pins_private() {
    let (dir, path) = setup();
    let mut actions = vec![entry()];
    let (library, bytes) = native_fixture();
    for (runtime, filename, data) in [
        ("native", library, bytes.as_slice()),
        ("process", "private.exe", IMAGE),
    ] {
        fs::write(dir.path().join(filename), data).unwrap();
        let mut action = entry();
        action["id"] = json!(format!("user.{runtime}"));
        action["path"] = json!(filename);
        action["sha256"] = json!(digest(data));
        action["rust"]["id"] = json!(format!("org.example.{runtime}"));
        action["rust"]["runtime"] = json!(runtime);
        actions.push(action);
    }
    let pin = write(&path, &actions);
    assert!(load(&path).is_err());
    let normalized = json!({"actions":actions}).to_string();
    for wrong in [
        digest(IMAGE),
        digest(normalized.as_bytes()),
        pin.to_uppercase(),
    ] {
        assert!(load_approved(&path, Some(&wrong)).is_err());
    }
    let (catalog, stamp) = load_approved(&path, Some(&pin)).unwrap();
    assert_eq!(stamp, pin);
    for action in actions {
        let item = &catalog[action["id"].as_str().unwrap()];
        let file = action["path"].as_str().unwrap();
        let image = item.extension.as_ref().unwrap();
        assert_eq!(image.path, dir.path().join(file).canonicalize().unwrap());
        assert_eq!(image.sha256, digest(&fs::read(&image.path).unwrap()));
        assert_eq!(item.info["kind"], "script");
        assert_eq!(item.info["handler"], format!("rust_{}", image.runtime));
        assert_eq!(item.info["rust"], action["rust"]);
        assert!(item.source.is_none() && item.edits.is_empty());
        let public = item.info.to_string();
        assert!(
            !public.contains(file) && !public.contains(&image.sha256) && !public.contains(&pin)
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn rust_manifest_macos_rejects_foreign_images_and_native_self_approval() {
    let (dir, path) = setup();
    let (library, bytes) = native_fixture();
    let binary = dir.path().join(library);
    let mut action = entry();
    action["rust"]["runtime"] = json!("native");
    action["path"] = json!("private.dll");
    action["sha256"] = json!(digest(&bytes));
    fs::write(dir.path().join("private.dll"), &bytes).unwrap();
    assert!(rejected(&path, &[action.clone()]).contains("relative binary path"));

    action["path"] = json!(library);
    action["sha256"] = json!(digest(b"MZ"));
    fs::write(&binary, b"MZ").unwrap();
    assert!(rejected(&path, &[action.clone()]).contains("Mach-O"));

    fs::write(&binary, &bytes).unwrap();
    assert!(rejected(&path, &[action.clone()]).contains("SHA-256"));
    action["sha256"] = json!(digest(&bytes));
    let pin = write(&path, std::slice::from_ref(&action));
    assert!(load(&path).is_err());
    load_approved(&path, Some(&pin)).unwrap();
    action["rust"]["allow_native"] = json!(true);
    rejected(&path, &[action]);
}

#[test]
fn rust_manifest_enforces_identity_version_abi_and_explicit_grants() {
    let (_dir, path) = setup();
    for (key, value) in [
        ("id", json!("")),
        ("id", json!(".bad")),
        ("id", json!("org/foo")),
        ("id", json!("a".repeat(97))),
        ("version", json!("1.0")),
        ("version", json!("1.00.0")),
        ("version", json!("1.+2.3")),
        ("version", json!("1.0.4294967296")),
        ("abi", json!(2)),
        ("runtime", json!("python")),
        ("runtime", json!("native")),
        ("unknown", json!(true)),
    ] {
        let mut action = entry();
        action["rust"][key] = value;
        rejected(&path, &[action]);
    }
    for (key, value) in [
        ("permissions", json!([])),
        ("permissions", json!(["project.read", "project.read"])),
        ("permissions", json!(["unknown"])),
        ("sha256", json!("a".repeat(64))),
        ("sha256", json!(digest(IMAGE).to_uppercase())),
        ("sha256", Value::Null),
        ("path", Value::Null),
        ("edits", json!([])),
        ("edits", Value::Null),
        ("rust", json!(["org.example", "1.0.0", 1, "wasm"])),
        ("rust", Value::Null),
    ] {
        let mut action = entry();
        action[key] = value;
        rejected(&path, &[action]);
    }
    let mut mixed = entry();
    mixed.as_object_mut().unwrap().remove("path");
    mixed["edits"] = json!([{"op":"set_tempo","bpm":120}]);
    rejected(&path, &[mixed]);
    let mut action = entry();
    action["rust"]["id"] = json!("3".repeat(96));
    action["rust"]["version"] = json!("4294967295.0.1");
    let pin = write(&path, &[action]);
    load_approved(&path, Some(&pin)).unwrap();
}

#[test]
fn rust_manifest_binds_each_package_to_one_file_and_version() {
    let (dir, path) = setup();
    fs::write(dir.path().join("other.wasm"), IMAGE).unwrap();
    let mut second = entry();
    second["id"] = json!("user.other");
    second["permissions"] = json!(["events.read"]);
    let pin = write(&path, &[entry(), second.clone()]);
    let (catalog, _) = load_approved(&path, Some(&pin)).unwrap();
    assert_eq!(
        catalog["user.other"].info["permissions"],
        json!(["events.read"])
    );
    assert_eq!(
        catalog["user.inspect"].info["permissions"],
        json!(["selection.read"])
    );
    for (key, value) in [("id", "org.other"), ("version", "2.0.0")] {
        let mut conflict = second.clone();
        conflict["rust"][key] = json!(value);
        rejected(&path, &[entry(), conflict]);
    }
    let mut changed = second.clone();
    changed["sha256"] = json!("0".repeat(64));
    rejected(&path, &[entry(), changed]);
    second["path"] = json!("other.wasm");
    rejected(&path, &[entry(), second]);
}

#[test]
fn rust_manifest_rejects_unsafe_paths_links_and_unbounded_files() {
    let (dir, path) = setup();
    for name in [
        "/private.wasm",
        "C:private.wasm",
        "bin\\private.wasm",
        "bin//private.wasm",
        "bin/./private.wasm",
        "bin/../bin/private.wasm",
        "bin/private:stream.wasm",
        "NUL.wasm",
    ] {
        let mut action = entry();
        action["path"] = json!(name);
        assert!(rejected(&path, &[action]).contains("relative binary path"));
    }
    let binary = dir.path().join(BINARY);
    let alias = dir.path().join("alias.wasm");
    fs::hard_link(&binary, &alias).unwrap();
    rejected(&path, &[entry()]);
    fs::remove_file(alias).unwrap();
    let mut empty = entry();
    empty["sha256"] = json!(digest(&[]));
    let file = fs::File::create(&binary).unwrap();
    rejected(&path, &[empty]);
    file.set_len(64 * 1024 * 1024 + 1).unwrap();
    drop(file);
    assert!(rejected(&path, &[entry()]).contains("64 MiB"));
    fs::remove_file(&binary).unwrap();
    fs::create_dir(&binary).unwrap();
    rejected(&path, &[entry()]);
}

#[cfg(unix)]
#[test]
fn rust_manifest_rejects_linked_parent_directories() {
    let (dir, path) = setup();
    std::os::unix::fs::symlink(dir.path().join("bin"), dir.path().join("linked")).unwrap();
    let mut action = entry();
    action["path"] = json!("linked/private.wasm");
    rejected(&path, &[action]);
}

fn reload(runtime: &mut Runtime) {
    runtime.reload_at = Instant::now() - Duration::from_secs(2);
    runtime.reload();
}

#[test]
fn rust_manifest_reload_cannot_grant_access_or_reuse_revoked_pins() {
    let (dir, path) = setup();
    let script = dir.path().join("task.py");
    let source = "# inert\n";
    fs::write(&script, source).unwrap();
    let python = json!({"id":"user.python","name":"Task","description":"Task",
        "path":"task.py","sha256":digest(source.as_bytes())});
    let mut runtime = Runtime::default();
    write(&path, std::slice::from_ref(&python));
    runtime.load_manifest(path.clone()).unwrap();
    assert_eq!(
        runtime.registry["user.python"].source.as_deref(),
        Some(source)
    );
    assert!(runtime.registry.values().all(|a| a.extension.is_none()));
    let pin = write(&path, &[python, entry()]);
    let raw = fs::read(&path).unwrap();
    reload(&mut runtime);
    assert!(runtime.registry_error.is_some());
    assert!(!runtime.registry.contains_key("user.inspect"));

    let mut runtime = Runtime {
        rust_approval: Some(pin.clone()),
        ..Runtime::default()
    };
    runtime.load_manifest(path.clone()).unwrap();
    let catalog = runtime.catalog;
    reload(&mut runtime);
    assert_eq!(runtime.catalog, catalog);
    fs::write(&script, "# changed\n").unwrap();
    reload(&mut runtime);
    assert!(!runtime.registry.contains_key("user.inspect"));
    fs::write(&script, source).unwrap();
    fs::write(dir.path().join(BINARY), b"changed").unwrap();
    reload(&mut runtime);
    assert!(runtime.registry_error.is_some());
    fs::write(dir.path().join(BINARY), IMAGE).unwrap();
    reload(&mut runtime);
    assert!(runtime.registry.contains_key("user.inspect"));
    fs::write(&path, [raw.as_slice(), b" "].concat()).unwrap();
    reload(&mut runtime);
    assert!(!runtime.registry.contains_key("user.inspect"));
    write(&path, &[]);
    reload(&mut runtime);
    assert!(runtime.registry_error.is_some());
    assert_eq!(runtime.rust_approval, Some(pin));
}
