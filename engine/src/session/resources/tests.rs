use crate::session::{Command, Outcome, Session, plugin_history::Target};
use crate::{plugin_state::Snapshot, resource_pool::copy_resources};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

#[path = "tests/bindings.rs"]
mod bindings;
#[path = "tests/collect_project.rs"]
mod collect_project;
#[path = "sources.rs"]
mod sources;

const SOURCE: &str = "velto 1 // keep\n\
title \"Pool\"\ntempo 120\nmeter 4/4\nbars 12\n\
track a \"A\"\n  clip x 1:1 riff repeat 2 uid original:x\nend\n\
track b \"B\"\n  clip y 4:1 riff\nend\n\
pattern riff 1 // keep spacing\n  note 1:1 C4 1 id lead // one\nend\nfinish";
const RIFF: &str = "pattern:riff";

#[path = "tests/purge.rs"]
mod purge;

fn open(path: &Path) -> Session {
    Session::open(path.to_owned(), path.with_file_name("settings.json"))
}

fn open_package(path: &Path) -> Session {
    let workspace = crate::package_workspace::Workspace::open(path).unwrap();
    let mut session = Session::open(
        workspace.project().to_owned(),
        path.with_file_name("settings.json"),
    );
    assert_eq!(session.doc.error, None);
    session.workspace = Some(workspace);
    session.package_path = Some(path.to_owned());
    session
}

fn pack(s: &mut Session, path: &str) -> PathBuf {
    let original = (s.path.clone(), s.doc.revision);
    let mut request = json!({"op":"pack_project","path":path});
    let plan = run(s, request.clone()).unwrap();
    assert_eq!(plan["created"], false);
    request["preview_id"] = plan["preview_id"].clone();
    let result = run(s, request).unwrap();
    assert_eq!(result["created"], true);
    assert_ne!(result["project_id"], s.project().unwrap().id);
    assert_eq!((s.path.clone(), s.doc.revision), original);
    let output = PathBuf::from(result["project"].as_str().unwrap());
    assert!(output.is_absolute() && output.is_file());
    output
}

fn fixture() -> (TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    fs::write(&path, SOURCE.replace('\n', "\r\n")).unwrap();
    let session = open(&path);
    (dir, session)
}

fn run(s: &mut Session, mut request: Value) -> Outcome<Value> {
    request["revision"] = json!(s.doc.revision);
    s.execute(serde_json::from_value(request).unwrap())
}

fn edit(s: &mut Session, request: Value) {
    let reply = run(s, request.clone()).unwrap_or_else(|e| panic!("{request}: {e:?}"));
    assert_eq!(reply["revision"], s.doc.revision);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), s.doc.source);
    assert!(s.audio.is_none());
}

fn item(s: &Session, id: &str) -> Value {
    let result = s
        .list_resources(Some(json!({"id":id})), None, None)
        .unwrap();
    assert_eq!(result["total"], 1, "{result}");
    result["resources"][0].clone()
}

#[test]
fn placements_versions_and_protection_survive_removal_branching_and_reopen() {
    let (_dir, mut s) = fixture();
    let text = s.doc.source.clone();
    let original = item(&s, RIFF);
    assert_eq!(original["users"], 2);
    assert_eq!(original["references"][0]["instance"], "original:x");
    assert_eq!(original["references"][1]["track"], "b");
    assert_eq!(original["references"][0]["line"], 7);
    assert_eq!(
        original["size_bytes"],
        text.find("finish").unwrap() - text.find("pattern riff").unwrap()
    );
    let query = s
        .execute(
            serde_json::from_value(
                json!({"op":"query","entity":"resources","fields":["name","users"]}),
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(query["items"], json!([{"name":"riff","users":2}]));

    edit(&mut s, json!({"op":"replace","from":"C4","to":"E4"}));
    let changed = item(&s, RIFF);
    assert_ne!(original["version"], changed["version"]);
    edit(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, text);
    assert_eq!(item(&s, RIFF)["version"], original["version"]);
    let revision = s.doc.revision;
    let pin = json!({"op":"protect_resource","id":RIFF,"protected":true});
    edit(&mut s, pin.clone());
    edit(&mut s, pin);
    assert_eq!(s.doc.revision, revision + 1);
    assert_eq!(s.doc.source, text);
    assert!(s.undo.is_empty() && s.redo.len() == 1);
    edit(&mut s, json!({"op":"redo"}));
    assert_eq!(item(&s, RIFF)["version"], changed["version"]);
    edit(
        &mut s,
        json!({"op":"edit_clip","action":"delete","track":"a","clip":"original:x"}),
    );
    assert_eq!(item(&s, RIFF)["users"], 1);
    edit(
        &mut s,
        json!({"op":"edit_track","action":"delete","track":"b"}),
    );
    assert_eq!(item(&s, RIFF)["unused"], true);
    let removed = s
        .doc
        .source
        .split("pattern riff")
        .next()
        .unwrap()
        .to_owned()
        + "finish";
    edit(&mut s, json!({"op":"apply","source":removed}));
    assert_eq!(item(&s, RIFF)["in_source"], false);
    for tempo in 121..=143 {
        edit(&mut s, json!({"op":"set_tempo","tempo":tempo}));
    }
    assert_eq!(s.undo.len(), 20);
    let old_id = s.project().unwrap().id.clone();
    let path = s.path.clone();
    drop(s);
    let mut s = open(&path);
    assert_ne!(old_id, s.project().unwrap().id);
    let retained = item(&s, RIFF);
    assert_eq!(retained["protected"], true);
    assert_eq!(retained["users"], 0);
    assert_eq!(retained["version"], changed["version"]);
    assert_eq!(retained["versions"].as_array().unwrap().len(), 2);
    edit(
        &mut s,
        json!({"op":"reuse_resource","id":RIFF,"track":"a","start":4}),
    );
    assert!(
        s.doc
            .source
            .contains("  note 1:1 E4 1 id lead // one\r\nend\r\nfinish")
    );
    assert_eq!(item(&s, RIFF)["users"], 1);
    edit(&mut s, json!({"op":"undo"}));
    edit(
        &mut s,
        json!({"op":"reuse_resource","id":RIFF,"track":"a","version":original["version"]}),
    );
    assert_eq!(item(&s, RIFF)["version"], original["version"]);
    assert!(s.redo.is_empty());
}

#[test]
fn undo_creation_import_and_identity_migration_reserve_ids_and_preserve_originals() {
    let (dir, mut s) = fixture();
    let add = json!({"op":"edit_clip","action":"add","track":"a","start":8});
    edit(&mut s, add.clone());
    let first = item(&s, "pattern:pattern1");
    edit(&mut s, json!({"op":"undo"}));
    edit(&mut s, json!({"op":"redo"}));
    assert_eq!(item(&s, "pattern:pattern1")["version"], first["version"]);
    edit(&mut s, json!({"op":"undo"}));
    edit(&mut s, add);
    assert_eq!(item(&s, "pattern:pattern2")["users"], 1);
    assert_eq!(item(&s, "pattern:pattern1")["users"], 0);
    s.execute(Command::ExportMidi {
        path: "original.mid".into(),
    })
    .unwrap();
    let file = dir.path().join("original.mid");
    let bytes = fs::read(&file).unwrap();
    let import = json!({"op":"import_midi","path":"original.mid"});
    edit(&mut s, import.clone());
    assert_eq!(item(&s, "pattern:p0")["users"], 1);
    edit(&mut s, json!({"op":"undo"}));
    assert_eq!(item(&s, "pattern:p0")["unused"], true);
    edit(&mut s, json!({"op":"persist_project_id"}));
    edit(&mut s, json!({"op":"undo"}));
    edit(&mut s, json!({"op":"redo"}));
    let id = s.project().unwrap().id.clone();
    edit(&mut s, import);
    assert_eq!(item(&s, "pattern:p0")["users"], 0);
    edit(&mut s, json!({"op":"undo"}));
    assert_eq!(fs::read(&file).unwrap(), bytes);
    let moved = dir.path().join("renamed.velto");
    fs::rename(&s.path, &moved).unwrap();
    drop(s);
    let mut s = open(&moved);
    assert_eq!(s.project().unwrap().id, id);
    edit(
        &mut s,
        json!({"op":"reuse_resource","id":"pattern:p0","track":"b"}),
    );
    assert_eq!(item(&s, "pattern:p0")["users"], 1);
}

#[test]
fn shared_offline_state_is_reusable_after_undo_without_adapter_authority() {
    let (dir, mut s) = fixture();
    let target = Target {
        instance: "one",
        plugin: "unavailable",
        version: 7,
    };
    let bytes = Snapshot {
        component: vec![0xff, 0, 1, 0x80],
        controller: Some(Vec::new()),
    };
    s.insert_plugin_state(s.doc.revision, target, bytes.clone())
        .unwrap();
    let row = s
        .list_resources(Some(json!({"kind":"plugin_state"})), None, None)
        .unwrap()["resources"][0]
        .clone();
    assert_eq!(row["size_bytes"], 4);
    let id = row["id"].as_str().unwrap();
    let reuse = json!({"op":"reuse_resource","id":id,"instance":"two"});
    edit(&mut s, reuse.clone());
    assert_eq!(item(&s, id)["users"], 2);
    edit(&mut s, json!({"op":"undo"}));
    edit(&mut s, json!({"op":"undo"}));
    assert_eq!(item(&s, id)["unused"], true);
    edit(&mut s, json!({"op":"redo"}));
    edit(&mut s, json!({"op":"undo"}));
    let sub = dir.path().join("sub");
    fs::create_dir(&sub).unwrap();
    let outside = dir.path().join(".velto-resources/foreign.blob");
    fs::write(&outside, b"unrelated").unwrap();
    let package = pack(&mut s, "sub/copy.veltopack");
    let mut copy = open_package(&package);
    assert_eq!(item(&copy, id)["users"], 0);
    assert!(
        !copy
            .path
            .with_file_name(".velto-resources/foreign.blob")
            .exists()
    );
    edit(&mut copy, reuse.clone());
    assert!(run(&mut copy, reuse).is_err());
    let second = Target {
        instance: "two",
        ..target
    };
    assert_eq!(
        copy.plugin_snapshot(copy.doc.revision, second).unwrap(),
        bytes
    );
    assert_eq!(
        copy.edit_plugin_state(copy.doc.revision, second, |_| panic!())
            .unwrap_err()
            .0,
        "denied"
    );
    assert_eq!(item(&s, id)["users"], 0);
    assert_eq!(fs::read(&outside).unwrap(), b"unrelated");
}

#[test]
fn external_changes_clear_history_without_dropping_assets_and_snapshots_are_independent() {
    use std::time::{Duration, Instant};

    fn snapshot(s: &mut Session, now: Instant) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        s.poll_backups(now);
        while s.backups.busy() {
            assert!(Instant::now() < deadline, "Backup timed out");
            std::thread::sleep(Duration::from_millis(5));
            s.poll_backups(now);
        }
        let catalog = s.list_backups().unwrap();
        assert_eq!(catalog["backup_error"], Value::Null);
        catalog["backups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["revision"] == s.doc.revision)
            .unwrap()["id"]
            .clone()
    }

    let (dir, mut s) = fixture();
    edit(&mut s, json!({"op":"persist_project_id"}));
    let path = s.path.clone();
    let replacement = s.doc.source.replace("riff", "next");
    fs::write(&path, &replacement).unwrap();
    s.external(s.read());
    assert!(s.undo.is_empty() && s.redo.is_empty());
    assert_eq!(item(&s, RIFF)["unused"], true);
    s.execute(Command::SetSettings {
        settings_version: None,
        language: None,
        desktop: None,
        backups: Some(crate::model::BackupSettings {
            enabled: true,
            keep: 2,
            interval_seconds: 5,
        }),
    })
    .unwrap();
    let now = Instant::now();
    let a = snapshot(&mut s, now);
    edit(
        &mut s,
        json!({"op":"protect_resource","id":RIFF,"protected":true}),
    );
    let b = snapshot(&mut s, now + Duration::from_secs(6));
    assert_ne!(a, b);
    let revision = s.doc.revision;
    for (id, name, protected) in [(a, "a.veltopack", false), (b, "b.veltopack", true)] {
        let request = json!({"op":"recover_backup","id":id,"path":name});
        let result = run(&mut s, request.clone()).unwrap();
        assert_eq!(result["revision"], revision);
        let recovered = Path::new(result["path"].as_str().unwrap());
        assert_eq!(
            recovered.canonicalize().unwrap(),
            dir.path().join(name).canonicalize().unwrap()
        );
        let bytes = fs::read(recovered).unwrap();
        assert!(run(&mut s, request).is_err());
        assert_eq!(fs::read(recovered).unwrap(), bytes);
        let copy = open_package(recovered);
        assert_ne!(copy.project().unwrap().id, s.project().unwrap().id);
        assert_eq!(item(&copy, RIFF)["protected"], protected);
        assert_eq!(s.path, path);
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty() && s.redo.is_empty());
    }
    fs::write(&path, "invalid").unwrap();
    s.external(s.read());
    assert!(s.doc.error.is_some());
    edit(&mut s, json!({"op":"apply","source":replacement}));
    assert_eq!(item(&s, RIFF)["protected"], true);
}

#[test]
fn damaged_index_and_external_writes_fail_closed_without_advancing_history() {
    let (dir, mut s) = fixture();
    edit(
        &mut s,
        json!({"op":"protect_resource","id":RIFF,"protected":true}),
    );
    let index = fs::read_dir(dir.path().join(".velto-resources"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().unwrap() == "json")
        .unwrap();
    let valid = fs::read(&index).unwrap();
    let revision = s.doc.revision;
    fs::write(&index, b"unknown").unwrap();
    assert!(run(&mut s, json!({"op":"set_tempo","tempo":135})).is_err());
    assert_eq!(fs::read(&index).unwrap(), b"unknown");
    assert_eq!(s.doc.revision, revision);
    assert!(s.undo.is_empty());
    fs::write(&index, &valid).unwrap();
    fs::write(&s.path, "external").unwrap();
    assert_eq!(
        run(
            &mut s,
            json!({"op":"protect_resource","id":RIFF,"protected":false})
        )
        .unwrap_err()
        .0,
        "conflict"
    );
    assert_eq!(fs::read(&index).unwrap(), valid);
    fs::write(&s.path, &s.doc.source).unwrap();
    edit(&mut s, json!({"op":"set_tempo","tempo":135}));
    assert_eq!(s.undo.len(), 1);
}

#[test]
fn closed_engine_rollback_keeps_new_resources_and_converts_local_bars_on_reuse() {
    let (_dir, mut s) = fixture();
    let original = s.doc.source.clone();
    let changed = original.replace("meter 4/4", "meter 3/4").replace(
        "finish",
        "pattern extra 2 // new\r\n  note 2:1.5 E4+G4 1 id pair // chord\r\nend\r\nfinish",
    );
    edit(&mut s, json!({"op":"apply","source":changed}));
    let added = item(&s, "pattern:extra");
    assert_eq!(added["users"], 0);
    let path = s.path.clone();
    drop(s);
    fs::write(&path, &original).unwrap();
    let mut s = open(&path);
    assert_eq!(item(&s, "pattern:extra")["version"], added["version"]);
    edit(
        &mut s,
        json!({"op":"reuse_resource","track":"a","id":"pattern:extra"}),
    );
    let clip = s.project().unwrap().tracks[0].clips.last().unwrap();
    assert_eq!(clip.length, 6.);
    assert_eq!(clip.notes[0].start, 3.5);
    assert!(
        s.doc
            .source
            .contains("note 1:4.5 E4+G4 1 id pair // chord\r\n")
    );
    edit(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, original);
    assert_eq!(
        item(&s, "pattern:extra")["versions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn corrupt_archived_pattern_blocks_removal_and_does_not_overwrite_the_collision() {
    let (dir, mut s) = fixture();
    edit(
        &mut s,
        json!({"op":"protect_resource","id":RIFF,"protected":true}),
    );
    let original = s.doc.source.clone();
    let blob = fs::read_dir(dir.path().join(".velto-resources"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().unwrap() == "blob")
        .unwrap();
    let valid = fs::read(&blob).unwrap();
    fs::write(&blob, b"foreign").unwrap();
    let changed = original.replace("riff", "different");
    let revision = s.doc.revision;
    assert_eq!(
        run(&mut s, json!({"op":"apply","source":changed}))
            .unwrap_err()
            .0,
        "io"
    );
    assert_eq!(s.doc.revision, revision);
    assert_eq!(fs::read(&blob).unwrap(), b"foreign");
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    fs::write(&blob, valid).unwrap();
    edit(&mut s, json!({"op":"apply","source":changed}));
    assert_eq!(item(&s, RIFF)["users"], 0);
    assert!(
        crate::format::validate_pattern_block(
            "pattern riff 1\nend\ntrack x \"X\"\nend\n",
            "riff",
            4
        )
        .is_err()
    );
}

#[test]
fn script_and_mcp_access_stays_within_the_project_permissions() {
    use sha2::{Digest, Sha256};
    use std::time::{Duration, Instant};
    let (dir, mut s) = fixture();
    let script = r#"def run(ctx, mode):
    if mode == "raw":
        from velto_sdk import _read
        return _read("resources/list", {})
    if mode == "list":
        return ctx.list_resources(filter={"name":"riff"}).resources[0].users
    if mode == "slots":
        return ctx.list_resources(filter={"state_version":7}).total
    if mode == "place":
        ctx.actions.invoke("velto.reuse_resource", id="pattern:riff", track="b", start=8)
    if mode == "protect":
        ctx.actions.invoke("velto.protect_resource", id="pattern:riff", protected=True)
    if mode == "preview":
        ctx.actions.invoke("velto.preview_purge_unused_data", include_history=True)
    if mode.startswith("purge:"):
        ctx.actions.invoke("velto.purge_unused_data", preview_id=mode.split(":")[1], confirm_history=True)
    if mode.startswith("mixed:"):
        ctx.actions.invoke("velto.purge_unused_data", preview_id=mode.split(":")[1], confirm_history=True)
        ctx.actions.invoke("velto.protect_resource", id="pattern:riff", protected=True)
"#;
    fs::write(dir.path().join("resource.py"), script).unwrap();
    let action = |id: &str, permissions: &[&str]| {
        json!({"id":id,"name":id,"description":"Check project resource permissions",
            "permissions":permissions,"path":"resource.py","sha256":format!("{:x}",Sha256::digest(script)),
            "timeout_ms":30000,"inputSchema":{"type":"object","properties":{"mode":{"type":"string"}}}})
    };
    let manifest = dir.path().join("actions.json");
    fs::write(
        &manifest,
        json!({"actions":[
            action("user.none",&[]),
            action("user.events",&["events.read"]),
            action("user.read",&["project.read","actions.invoke"]),
            action("user.write",&["project.write","actions.invoke"]),
            action("user.both",&["project.read","project.write","actions.invoke"]),
            action("user.preview",&["project.read","project.write","actions.invoke","backups.read"]),
            action("user.slots",&["project.read","plugins.read","actions.invoke","backups.read"]),
            action("user.purge",&["project.read","project.write","actions.invoke","backups.read","resources.purge"])
        ]})
        .to_string(),
    )
    .unwrap();
    s.trust_actions(manifest).unwrap();
    let invoke = |s: &mut Session, id: &str, mode: &str, preview: bool| {
        let job = s
            .execute(
                serde_json::from_value(json!({"op":"execute_action","id":id,
            "preview":preview,"arguments":{"mode":mode}}))
                .unwrap(),
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(35);
        loop {
            s.poll_automation();
            let task = s.automation.tasks(job["job"].as_u64(), false).unwrap()["tasks"][0].clone();
            if task["state"] != "running" {
                break task;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let unavailable = invoke(&mut s, "user.none", "list", false);
    assert!(
        unavailable["error"]
            .as_str()
            .unwrap()
            .contains("requires project.read"),
        "{unavailable}"
    );
    // Event readers have an open request pipe but cannot read project data.
    let denied = invoke(&mut s, "user.events", "raw", false);
    assert!(
        denied["error"]
            .as_str()
            .unwrap()
            .contains("permission denied"),
        "{denied}"
    );
    let read = invoke(&mut s, "user.read", "list", false);
    assert_eq!(read["result"], 2, "{read}");
    for (user, preview) in [
        ("user.read", false),
        ("user.write", false),
        ("user.both", true),
    ] {
        let denied = invoke(&mut s, user, "place", preview);
        assert_eq!(denied["code"], "denied", "{denied}");
    }
    assert_eq!(item(&s, RIFF)["users"], 2);
    for mode in ["place", "protect"] {
        let write = invoke(&mut s, "user.both", mode, false);
        assert_eq!(write["state"], "completed", "{write}");
    }
    let reply: Value = serde_json::from_str(&s.dispatch_from(
        1,
        serde_json::from_value(json!({"op":"list_resources","filter":{"protected":true}})).unwrap(),
        "mcp",
    ))
    .unwrap();
    assert_eq!(reply["result"]["resources"][0]["users"], 3, "{reply}");
    assert_eq!(s.undo.len(), 1);
    assert!(
        serde_json::from_value::<Command>(json!({"op":"reuse_resource","revision":s.doc.revision,
        "id":RIFF,"track":"a","path":"outside"}))
        .is_err()
    );
    edit(
        &mut s,
        json!({"op":"protect_resource","id":RIFF,"protected":false}),
    );
    edit(
        &mut s,
        json!({"op":"edit_track","action":"delete","track":"b"}),
    );
    edit(
        &mut s,
        json!({"op":"edit_clip","action":"delete","track":"a","clip":"original:x"}),
    );
    let denied = invoke(&mut s, "user.both", "preview", false);
    assert_eq!(denied["code"], "denied", "{denied}");
    let plan = invoke(&mut s, "user.preview", "preview", false);
    assert_eq!(plan["purge"]["candidates"], json!([RIFF]), "{plan}");
    let token = plan["purge"]["preview_id"].as_str().unwrap();
    let purge = format!("purge:{token}");
    let denied = invoke(&mut s, "user.preview", &purge, false);
    assert_eq!(denied["code"], "denied", "{denied}");
    let denied = invoke(&mut s, "user.purge", &purge, true);
    assert_eq!(denied["code"], "denied", "{denied}");
    let mixed = invoke(&mut s, "user.purge", &format!("mixed:{token}"), false);
    assert_eq!(mixed["code"], "invalid", "{mixed}");
    assert_eq!(item(&s, RIFF)["protected"], false);
    let done = invoke(&mut s, "user.purge", &purge, false);
    assert_eq!(done["purge"]["purged"], json!([RIFF]), "{done}");
    assert_eq!(s.list_resources(None, None, None).unwrap()["total"], 0);

    s.insert_plugin_state(
        s.doc.revision,
        Target {
            instance: "fx",
            plugin: "mock",
            version: 7,
        },
        Snapshot {
            component: vec![8],
            controller: Some(vec![]),
        },
    )
    .unwrap();
    edit(
        &mut s,
        json!({"op":"edit_plugin_device","action":"place","track":"a","instance":"fx",
        "class_id":"0123456789ABCDEF0123456789ABCDEF"}),
    );
    for (id, visible) in [("user.preview", false), ("user.slots", true)] {
        let query = invoke(&mut s, id, "slots", false);
        assert_eq!(query["result"], usize::from(visible), "{query}");
        let preview = invoke(&mut s, id, "preview", false);
        let row = &preview["purge"]["resources"][0];
        assert_eq!(row["users"], 1, "{preview}");
        assert_eq!(row.get("state_version").is_some(), visible);
        assert_eq!(row["references"][0].get("slot").is_some(), visible);
    }
}
