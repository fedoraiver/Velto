use super::*;
use crate::{plugin_state::Snapshot, session::plugin_history::Target};

const TARGET: Target<'static> = Target {
    instance: "opaque",
    plugin: "unknown",
    version: 73,
};

fn fixture() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("original.velto");
    let text = crate::package::sketch_source()
        .lines()
        .collect::<Vec<_>>()
        .join("\r\n");
    fs::write(&path, format!("// keep this comment\r\n{text}\r\n")).unwrap();
    let s = Session::open(
        path.canonicalize().unwrap(),
        dir.path().join("prefs/test.json"),
    );
    (dir, s)
}

fn open_recovered(package: &Path) -> Session {
    let root = package.with_extension("unpacked");
    fs::create_dir(&root).unwrap();
    assert_eq!(crate::package::unpack(package, &root).unwrap(), "copy");
    Session::open(root.join("project.velto"), root.join("settings.json"))
}

fn configure(s: &mut Session, enabled: bool, keep: u16) -> Outcome<Value> {
    s.execute(Command::SetSettings {
        settings_version: None,
        language: None,
        desktop: None,
        backups: Some(BackupSettings {
            enabled,
            keep,
            interval_seconds: 5,
        }),
    })
}

fn tick(s: &mut Session, now: Instant) -> Vec<Backup> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        s.poll_backups(now);
        if s.backups.worker.is_none() {
            return catalog(&s.backup_root()).unwrap();
        }
        assert!(Instant::now() < deadline, "Backup timed out");
        thread::sleep(Duration::from_millis(5));
    }
}

fn tempo(s: &mut Session, tempo: f64) {
    s.execute(Command::SetTempo {
        revision: s.doc.revision,
        tempo,
    })
    .unwrap();
}

fn history(
    s: &Session,
) -> (
    u64,
    PathBuf,
    String,
    Vec<crate::session::history::Step>,
    Vec<crate::session::history::Step>,
) {
    (
        s.doc.revision,
        s.path.clone(),
        s.doc.source.clone(),
        s.undo.clone(),
        s.redo.clone(),
    )
}

#[test]
fn background_pressure_defers_the_backup_interval_and_rechecks_eligibility() {
    let (_dir, mut s) = fixture();
    configure(&mut s, true, 5).unwrap();
    let _export = s.background.try_start(Work::Export, &mut None).unwrap();
    let _discovery = s.background.try_start(Work::Discovery, &mut None).unwrap();
    let now = Instant::now();
    for _ in 0..32 {
        s.poll_backups(now);
        assert!(s.backups.busy() && s.backups.worker.is_none());
        assert!(s.backups.last.is_none());
    }
    configure(&mut s, false, 5).unwrap();
    s.poll_backups(now);
    assert!(!s.backups.busy());
    assert!(s.backups.last.is_none() && s.backups.error.is_none());
    assert!(!s.backup_root().exists());
}

#[test]
fn recovery_rejects_live_and_retained_media_without_snapshot_bytes() {
    let (dir, mut s) = fixture();
    let original = dir.path().join("take.dat");
    fs::write(&original, b"external data").unwrap();
    let source = s
        .doc
        .source
        .replace("finish", "media take \"take.dat\" 4\r\nfinish");
    s.execute(Command::Apply {
        revision: s.doc.revision,
        source,
    })
    .unwrap();
    configure(&mut s, true, 5).unwrap();
    let now = Instant::now();
    let live = tick(&mut s, now).pop().unwrap();
    s.execute(Command::Undo {
        transaction_id: None,
        revision: s.doc.revision,
    })
    .unwrap();
    assert!(s.project().unwrap().media.is_empty());
    let copies = tick(&mut s, now + Duration::from_secs(6));
    let retained = copies.iter().find(|b| b.info.id != live.info.id).unwrap();
    let before = history(&s);
    for entry in [&live, retained] {
        let error = s
            .recover_backup(s.doc.revision, &entry.info.id, "copy.veltopack")
            .unwrap_err();
        assert_eq!(error.0, "invalid");
        assert!(error.1.contains("media"));
        assert!(!dir.path().join("copy.veltopack").exists());
    }
    assert_eq!(history(&s), before);
    assert_eq!(fs::read(&original).unwrap(), b"external data");
}

#[test]
fn backups_distinguish_undone_curves_and_verify_retained_shapes() {
    let (dir, mut s) = fixture();
    configure(&mut s, true, 5).unwrap();
    let now = Instant::now();
    let before = s.doc.source.clone();
    let empty = tick(&mut s, now).pop().unwrap();
    let run = |s: &mut Session, mut request: Value| {
        request["revision"] = json!(s.doc.revision);
        s.execute(serde_json::from_value(request).unwrap()).unwrap()
    };
    run(
        &mut s,
        json!({"op":"transaction","edits":[
            {"op":"edit_curves","changes":[{"action":"add_source","source":{
                "id":"shape","length":1,"points":[{"id":"p","beat":0,"value":0.3}]}}]}
        ]}),
    );
    run(&mut s, json!({"op":"undo"}));
    assert_eq!(s.doc.source, before);
    let copies = tick(&mut s, now + Duration::from_secs(6));
    assert_eq!(copies.len(), 2, "{:?}", s.backups.error);
    let retained = copies.iter().find(|b| b.info.id != empty.info.id).unwrap();
    assert_eq!(retained.sha256, empty.sha256);
    assert_ne!(retained.pool_sha256, empty.pool_sha256);
    assert_eq!(tick(&mut s, now + Duration::from_secs(12)).len(), 2);
    let folder = dir.path().join("other");
    fs::create_dir(&folder).unwrap();
    s.recover_backup(
        s.doc.revision,
        &retained.info.id,
        "other/restored.veltopack",
    )
    .unwrap();
    let mut copy = open_recovered(&folder.join("restored.veltopack"));
    run(
        &mut copy,
        json!({"op":"reuse_resource","id":"curve_source:shape"}),
    );
    let project = copy.project().unwrap();
    assert_eq!(project.curves.source("shape").unwrap().points[0].value, 0.3);
    let blob = fs::read_dir(s.backup_root().join(".velto-resources"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|ext| ext == "blob"))
        .unwrap();
    fs::write(blob, b"damaged shape").unwrap();
    assert!(
        s.recover_backup(
            s.doc.revision,
            &retained.info.id,
            "other/rejected.veltopack"
        )
        .is_err()
    );
    assert!(!folder.join("rejected.veltopack").exists());
    assert_eq!(s.doc.source, before);
}

#[test]
fn purge_rechecks_backup_manifests_and_preserves_independent_recovery() {
    let (dir, mut s) = fixture();
    configure(&mut s, true, 5).unwrap();
    let initial = s.doc.source.clone();
    tempo(&mut s, 132.);
    let added = s
        .doc
        .source
        .replace("finish", "pattern unused 1\r\nend\r\nfinish");
    s.execute(Command::Apply {
        revision: s.doc.revision,
        source: added,
    })
    .unwrap();
    let id = "pattern:unused";
    let now = Instant::now();
    let plan = s.preview_purge(s.doc.revision, false, false).unwrap();
    let first = tick(&mut s, now).pop().unwrap();
    assert_eq!(
        s.purge(s.doc.revision, plan["preview_id"].as_str().unwrap(), false)
            .unwrap_err()
            .0,
        "conflict"
    );
    let plan = s.preview_purge(s.doc.revision, false, false).unwrap();
    let row = plan["resources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap();
    assert_eq!(row["backups"], json!([first.info.id]));
    assert_eq!(row["candidate"], true);
    let root = s.backup_root();
    let path = fs::read_dir(root.join(".velto-resources"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().unwrap() == "json")
        .unwrap();
    let saved = fs::read(&path).unwrap();
    fs::write(&path, b"unknown").unwrap();
    assert_eq!(
        s.purge(s.doc.revision, plan["preview_id"].as_str().unwrap(), false)
            .unwrap_err()
            .0,
        "conflict"
    );
    fs::write(&path, &saved).unwrap();
    let plan = s.preview_purge(s.doc.revision, false, false).unwrap();
    s.purge(s.doc.revision, plan["preview_id"].as_str().unwrap(), false)
        .unwrap();
    // Only the tempo edit remains. Undoing the added definition would be a no-op.
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.undo[0].source, initial);
    assert_eq!(fs::read(&path).unwrap(), saved);
    s.recover_backup(s.doc.revision, &first.info.id, "restored.veltopack")
        .unwrap();
    let copy = open_recovered(&dir.path().join("restored.veltopack"));
    assert_eq!(
        copy.list_resources(Some(json!({"id":id})), None, None)
            .unwrap()["total"],
        1
    );
}

#[test]
fn backups_distinguish_protection_changes_without_text_edits() {
    let (dir, mut s) = fixture();
    configure(&mut s, true, 5).unwrap();
    let now = Instant::now();
    let before = s.doc.source.clone();
    let id = "pattern:ripple";
    s.protect_resource(s.doc.revision, id, true).unwrap();
    let first = tick(&mut s, now).pop().unwrap();
    s.protect_resource(s.doc.revision, id, false).unwrap();
    let copies = tick(&mut s, now + Duration::from_secs(6));
    assert_eq!(copies.len(), 2);
    assert_eq!(tick(&mut s, now + Duration::from_secs(12)).len(), 2);
    assert_eq!(before, s.doc.source);
    let second = copies.iter().find(|b| b.info.id != first.info.id).unwrap();
    for (entry, name, expected) in [
        (&first, "pinned.veltopack", true),
        (second, "free.veltopack", false),
    ] {
        s.recover_backup(s.doc.revision, &entry.info.id, name)
            .unwrap();
        let copy = open_recovered(&dir.path().join(name));
        let page = copy
            .list_resources(Some(json!({"id":id})), None, None)
            .unwrap();
        assert_eq!(page["resources"][0]["protected"], expected);
    }
}

#[test]
fn automatic_backups_use_the_published_package_while_the_desktop_is_editing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Saved.veltopack");
    let original = crate::package::sketch_source();
    files::write_package(&path, original, None, || Ok(())).unwrap();
    let lease = crate::project_lock::ProjectLock::acquire(&path).unwrap();
    let workspace = crate::package_workspace::Workspace::open(&path).unwrap();
    let mut s = Session::open(
        workspace.project().to_owned(),
        path.with_extension("settings.json"),
    );
    configure(&mut s, true, 2).unwrap();
    s.attach_project(
        path,
        lease,
        Some(workspace),
        Some(("session".into(), "token".into())),
        0,
    );
    let saved = s.shared_document().clone();
    tempo(&mut s, 151.);
    assert_ne!(saved.source, s.doc.source);
    let copy = tick(&mut s, Instant::now()).pop().unwrap();
    assert_eq!(copy.info.revision, saved.revision);
    assert_eq!(copy.source(&s.backup_root()).unwrap(), saved.source);
}

#[test]
fn automatic_backups_coalesce_retain_and_resume_without_duplicate_copies() {
    let (_dir, mut s) = fixture();
    let now = Instant::now();
    let before = history(&s);
    assert!(configure(&mut s, true, 0).is_err());
    configure(&mut s, false, 2).unwrap();
    assert!(tick(&mut s, now).is_empty());
    assert!(!s.backup_root().exists());
    configure(&mut s, true, 2).unwrap();
    let first = tick(&mut s, now).pop().unwrap();
    assert_eq!(first.info.project_id, s.project().unwrap().id);
    assert!(!first.info.id_persisted);
    assert_eq!(history(&s), before);
    tempo(&mut s, 123.);
    tempo(&mut s, 124.);
    assert_eq!(tick(&mut s, now + Duration::from_secs(4)).len(), 1);
    let two = tick(&mut s, now + Duration::from_secs(5));
    assert_eq!(two.len(), 2);
    assert_eq!(two[0].source(&s.backup_root()).unwrap(), s.doc.source);
    tempo(&mut s, 125.);
    let kept = tick(&mut s, now + Duration::from_secs(10));
    assert_eq!(kept.len(), 2);
    assert!(!source_path(&s.backup_root(), &first.info.id).exists());
    let mut reopened = Session::open(s.path.clone(), s.settings.path().to_owned());
    assert_eq!(tick(&mut reopened, now), kept);
    assert_eq!(reopened.settings.backups().unwrap().keep, 2);
    reopened.external(Ok("invalid".into()));
    assert_eq!(tick(&mut reopened, now + Duration::from_secs(30)), kept);
    assert!(reopened.doc.error.is_some());
}

#[test]
fn recovery_preserves_unknown_state_when_original_and_resources_are_gone() {
    let (dir, mut s) = fixture();
    s.execute(Command::PersistProjectId {
        revision: s.doc.revision,
    })
    .unwrap();
    let opaque = Snapshot {
        component: vec![0, 255, 128, 0, 1],
        controller: Some(vec![9, 0, 253]),
    };
    s.insert_plugin_state(s.doc.revision, TARGET, opaque.clone())
        .unwrap();
    let original = s.doc.source.clone();
    let packages = s.path.with_file_name("packages");
    fs::create_dir(&packages).unwrap();
    let outer = packages.join("original.veltopack");
    s.package_path = Some(outer.clone());
    let entry = tick(&mut s, Instant::now()).pop().unwrap();
    assert_eq!(entry.info.file, outer);
    assert!(entry.info.id_persisted);
    let path = s.path.clone();
    let config = s.settings.path().to_owned();
    drop(s);
    fs::rename(&path, dir.path().join("lost.velto")).unwrap();
    fs::rename(
        dir.path().join(".velto-resources"),
        dir.path().join("lost-resources"),
    )
    .unwrap();
    let other = dir.path().join("other.velto");
    fs::write(&other, crate::package::sketch_source()).unwrap();
    let mut s = Session::open(other.canonicalize().unwrap(), config);
    tempo(&mut s, 151.);
    tempo(&mut s, 153.);
    s.execute(Command::Undo {
        transaction_id: None,
        revision: s.doc.revision,
    })
    .unwrap();
    s.package_path = Some(packages.join("other.veltopack"));
    let before = history(&s);
    let list = s.execute(Command::ListBackups {}).unwrap();
    assert_eq!(list["backups"][0]["id"], entry.info.id);
    assert_eq!(list["backups"][0]["file"], json!(outer));
    assert!(
        s.recover_backup(before.0, &entry.info.id, "original.veltopack")
            .is_err()
    );
    assert!(
        s.recover_backup(before.0, &entry.info.id, "other.veltopack")
            .is_err()
    );
    assert!(!path.exists());
    assert!(!outer.exists());
    assert!(!s.output_base().exists());
    let result = s
        .execute(Command::RecoverBackup {
            revision: before.0,
            id: entry.info.id,
            path: "recovered.veltopack".into(),
        })
        .unwrap();
    let recovered = packages.join("recovered.veltopack");
    assert_eq!(result, json!({"revision":before.0, "path":recovered}));
    assert_eq!(before, history(&s));
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before.2);
    let mut copy = open_recovered(&recovered);
    let id = copy.project().unwrap().id.clone();
    assert_ne!(id, entry.info.project_id);
    assert_eq!(
        copy.doc.source,
        original.replacen(&entry.info.project_id, &id, 1)
    );
    assert_eq!(
        copy.plugin_snapshot(copy.doc.revision, TARGET).unwrap(),
        opaque
    );
    assert_eq!(
        copy.edit_plugin_state(copy.doc.revision, TARGET, |_| Ok(()))
            .unwrap_err()
            .0,
        "denied"
    );
    assert!(
        copy.execute(Command::ListBackups {}).unwrap()["backups"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn corrupt_inputs_and_unsafe_destinations_never_publish_or_change_history() {
    let (dir, mut s) = fixture();
    let now = Instant::now();
    configure(&mut s, true, 1).unwrap();
    let first = tick(&mut s, now).pop().unwrap();
    s.insert_plugin_state(
        s.doc.revision,
        TARGET,
        Snapshot {
            component: vec![1, 2],
            controller: None,
        },
    )
    .unwrap();
    let key = plugin_state::resources::Resource::of(&[1, 2]).unwrap();
    let blob = format!("{}.blob", key.to_string().rsplit(':').next().unwrap());
    let original = dir.path().join(".velto-resources").join(&blob);
    fs::write(&original, [1, 3]).unwrap();
    let before = history(&s);
    assert_eq!(tick(&mut s, now + Duration::from_secs(5)), [first]);
    assert!(s.execute(Command::Get {}).unwrap()["backup_error"].is_string());
    assert_eq!(history(&s), before);
    fs::write(&original, [1, 2]).unwrap();
    let backup = tick(&mut s, now + Duration::from_secs(10)).pop().unwrap();
    assert!(s.backups.error.is_none());
    let id = &backup.info.id;
    let root = s.backup_root();
    let orphan = source_path(&root, "00000000000000000000000000000000");
    fs::write(&orphan, &s.doc.source).unwrap();
    fs::write(record_path(&root, "11111111111111111111111111111111"), "{}").unwrap();
    assert_eq!(catalog(&root).unwrap().len(), 1);
    let r = s.doc.revision;
    assert_eq!(
        s.recover_backup(r - 1, id, "bad.veltopack").unwrap_err().0,
        "conflict"
    );
    for bad in ["", "..", "../invalid", "C:stream", "not-an-id"] {
        assert!(s.recover_backup(r, bad, "bad.veltopack").is_err());
    }
    fs::hard_link(&s.path, dir.path().join("alias.veltopack")).unwrap();
    for path in [
        "new.velto",
        "original.velto",
        "./alias.veltopack",
        "bad.txt",
        "../bad.veltopack",
        "prefs/../bad.veltopack",
        "original.velto:bad.veltopack",
        "prefs/test.backups/bad.veltopack",
    ] {
        assert!(s.recover_backup(r, id, path).is_err(), "{path}");
    }
    fs::write(root.join(".velto-resources").join(blob), [9, 9]).unwrap();
    assert_eq!(
        s.recover_backup(r, id, "bad.veltopack").unwrap_err().0,
        "io"
    );
    fs::write(source_path(&root, id), s.doc.source.replace("108", "109")).unwrap();
    assert_eq!(
        s.recover_backup(r, id, "bad.veltopack").unwrap_err().0,
        "invalid"
    );
    assert!(!dir.path().join("bad.veltopack").exists());
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before.2);
    assert_eq!(history(&s), before);
}

#[test]
fn retention_preserves_blobs_and_exposes_history_and_interrupted_copies() {
    let (_dir, mut s) = fixture();
    let now = Instant::now();
    configure(&mut s, true, 1).unwrap();
    let snapshot = Snapshot {
        component: vec![42],
        controller: Some(Vec::new()),
    };
    s.insert_plugin_state(s.doc.revision, TARGET, snapshot.clone())
        .unwrap();
    let state = s.plugins.index[TARGET.instance].clone();
    let protected = s.doc.source.clone();
    tick(&mut s, now);
    let root = s.backup_root();
    s.execute(Command::Undo {
        transaction_id: None,
        revision: s.doc.revision,
    })
    .unwrap();
    let external = root.join("interrupted.velto-backup");
    fs::write(&external, &protected).unwrap();
    assert_eq!(tick(&mut s, now + Duration::from_secs(5)).len(), 1);
    // Each backup can also leave its own manifest in the shared store.
    assert_eq!(state.load(&Store::beside(&external)).unwrap(), snapshot);
    let mut visited = Vec::new();
    s.visit_recovery_sources(|path, source| {
        if source == protected {
            visited.push(path.to_path_buf());
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(visited, [s.path.clone(), external]);
}

#[test]
fn an_unreadable_project_can_recover_an_external_save_without_switching() {
    let (dir, mut s) = fixture();
    let now = Instant::now();
    let first = tick(&mut s, now).pop().unwrap();
    let external = first
        .source(&s.backup_root())
        .unwrap()
        .replace("tempo 108", "tempo 133");
    fs::write(&s.path, &external).unwrap();
    s.external(Ok(external.clone()));
    assert_eq!(tick(&mut s, now + Duration::from_secs(299)), [first]);
    let entries = tick(&mut s, now + Duration::from_secs(300));
    assert_eq!(entries.len(), 2);
    let id = &entries[0].info.id;
    fs::rename(&s.path, dir.path().join("moved.velto")).unwrap();
    s.external(s.read());
    assert!(s.read_error.is_some());
    let before = history(&s);
    #[cfg(windows)]
    for bad in [
        "CON.veltopack",
        "coM1.veltopack",
        "original.velto:stream.veltopack",
        r"C:other.veltopack",
    ] {
        assert_eq!(
            s.recover_backup(before.0, id, bad).unwrap_err().0,
            "invalid"
        );
    }
    assert!(s.recover_backup(before.0, id, "original.velto").is_err());
    s.recover_backup(before.0, id, "restored.veltopack")
        .unwrap();
    let saved = fs::read(dir.path().join("restored.veltopack")).unwrap();
    assert!(
        s.recover_backup(before.0, id, "restored.veltopack")
            .is_err()
    );
    assert_eq!(
        fs::read(dir.path().join("restored.veltopack")).unwrap(),
        saved
    );
    assert_eq!(history(&s), before);
    assert!(!s.path.exists());
    let restored = open_recovered(&dir.path().join("restored.veltopack"));
    assert_eq!(restored.project().unwrap().tempo, 133.);
}

#[test]
fn only_explicit_script_permissions_allow_standalone_recovery() {
    let (dir, mut s) = fixture();
    let backup = tick(&mut s, Instant::now()).pop().unwrap();
    let before = history(&s);
    let source = r#"def run(ctx, id):
    if ctx.trigger.id == "user.blind":
        assert "backups" not in ctx
    else:
        assert ctx.backups[0].id == id
    ctx.actions.invoke("velto.recover_backup", id=id, path="script.veltopack")
"#;
    let entry = |name: &str, permissions: Value| {
        json!({"id":format!("user.{name}"), "name":name, "description":"Request recovery",
            "path":"recover.py","sha256":digest(source),"timeout_ms":30000,
            "inputSchema":{"type":"object","properties":{"id":{"type":"string"}}},
            "permissions":permissions})
    };
    let manifest = dir.path().join("approved.json");
    fs::write(dir.path().join("recover.py"), source).unwrap();
    fs::write(
        &manifest,
        json!({"actions":[
            entry("blind", json!(["files.write","actions.invoke","project.read"])),
            entry("read", json!(["backups.read","actions.invoke"])),
            entry("noinvoke", json!(["backups.read","files.write"])),
            entry("approved", json!(["backups.read","files.write","actions.invoke"]))
        ]})
        .to_string(),
    )
    .unwrap();
    s.trust_actions(manifest).unwrap();
    for (name, preview, code) in [
        ("blind", false, "denied"),
        ("read", false, "denied"),
        ("noinvoke", false, "denied"),
        ("approved", true, "invalid"),
        ("approved", false, ""),
    ] {
        let job = s
            .execute(
                serde_json::from_value(json!({
                    "op":"execute_action","id":format!("user.{name}"),"preview":preview,
                    "arguments":{"id":backup.info.id}
                }))
                .unwrap(),
            )
            .unwrap()["job"]
            .as_u64()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(35);
        loop {
            s.poll_automation();
            let result = s
                .execute(Command::GetActionsStatus {
                    job: Some(job),
                    origin: None,
                })
                .unwrap();
            let task = &result["tasks"][0];
            if task["state"] != "running" {
                if code.is_empty() {
                    assert_eq!(task["state"], "completed", "{task}");
                } else {
                    assert_eq!(task["code"], code, "{task}");
                }
                break;
            }
            assert!(Instant::now() < deadline, "{task}");
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            dir.path().join("script.veltopack").exists(),
            code.is_empty()
        );
        assert_eq!(history(&s), before);
    }
}

#[cfg(unix)]
#[test]
fn links_cannot_redirect_the_store_or_recovery() {
    use std::os::unix::fs::symlink;
    let (dir, mut s) = fixture();
    let now = Instant::now();
    let root = s.backup_root();
    symlink(dir.path(), &root).unwrap();
    assert!(s.list_backups().is_err());
    fs::remove_file(&root).unwrap();
    let entry = tick(&mut s, now).pop().unwrap();
    let link = dir.path().join("link");
    symlink(dir.path(), link).unwrap();
    assert!(
        s.recover_backup(s.doc.revision, &entry.info.id, "link/bad.veltopack")
            .is_err()
    );
    let path = source_path(&root, &entry.info.id);
    fs::remove_file(&path).unwrap();
    symlink(&s.path, &path).unwrap();
    assert!(
        s.recover_backup(s.doc.revision, &entry.info.id, "bad.veltopack")
            .is_err()
    );
    assert!(!dir.path().join("bad.veltopack").exists());
}

#[test]
fn recovered_device_and_unused_preset_keep_versions_and_protection() {
    let (dir, mut s) = fixture();
    let bytes = Snapshot {
        component: vec![0, 1, 255],
        controller: Some(vec![0x81, 0]),
    };
    s.insert_plugin_state(s.doc.revision, TARGET, bytes.clone())
        .unwrap();
    let edit = |s: &mut Session, mut body: Value| {
        body["revision"] = s.doc.revision.into();
        body["op"] = json!("edit_plugin_device");
        s.execute(serde_json::from_value(body).unwrap()).unwrap()
    };
    edit(
        &mut s,
        json!({"action":"place","track":"keys","instance":"opaque","class_id":"00112233445566778899AABBCCDDEEFF"}),
    );
    let id = s.list_plugin_devices().unwrap()["devices"][0]["preset"]
        .as_str()
        .unwrap()
        .to_owned();
    s.protect_resource(s.doc.revision, &id, true).unwrap();
    edit(
        &mut s,
        json!({"action":"replace","instance":"opaque","new_instance":"new_device","class_id":"00112233445566778899AABBCCDDEEF0"}),
    );
    let page = s.list_plugin_devices().unwrap();
    assert_eq!(page["presets"][0]["protected"], true);
    assert_eq!(page["presets"][0]["state_version"], TARGET.version);
    assert_eq!(
        s.list_resources(Some(json!({"id":id})), None, None)
            .unwrap()["resources"][0]["unused"],
        true
    );
    let saved = tick(&mut s, Instant::now()).pop().unwrap();
    let path = dir.path().join("recover");
    fs::create_dir(&path).unwrap();
    s.recover_backup(s.doc.revision, &saved.info.id, "recover/copy.veltopack")
        .unwrap();
    let mut copy = open_recovered(&path.join("copy.veltopack"));
    let next = copy.list_plugin_devices().unwrap();
    assert_eq!(next["devices"], page["devices"]);
    assert_eq!(next["presets"], page["presets"]);
    assert_ne!(next["project_id"], page["project_id"]);
    copy.reuse_resource(
        copy.doc.revision,
        &id,
        None,
        None,
        None,
        Some(crate::api::ResourceInstance::Plugin(TARGET.instance.into())),
    )
    .unwrap();
    assert_eq!(
        copy.plugin_snapshot(copy.doc.revision, TARGET).unwrap(),
        bytes
    );
    assert_eq!(
        copy.edit_plugin_state(copy.doc.revision, TARGET, |_| panic!())
            .unwrap_err()
            .0,
        "denied"
    );
}
