//! All files contain opaque markers. No decoder, device or plug-in is involved.
use super::*;

fn source() -> (TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("original.velto");
    for (child, text) in [("left", "first"), ("right", "second")] {
        fs::create_dir(dir.path().join(child)).unwrap();
        fs::write(dir.path().join(child).join("same.wav"), text).unwrap();
    }
    fs::write(
        &path,
        SOURCE
            .replace(
                "track a",
                concat!(
                    "media solo  \"left/same.wav\" frames 48000 48000 // keep this\n",
                    "media alias \"left/./same.wav\" 2\n",
                    "media old \"right/same.wav\" 3\ntrack a"
                ),
            )
            .replace(
                "  clip x",
                "  media_clip keep 8:1 solo 0 1 uid original:keep\n  clip x",
            )
            .replace('\n', "\r\n"),
    )
    .unwrap();
    let s = open(&path.canonicalize().unwrap());
    assert_eq!(s.doc.error, None);
    (dir, s)
}

fn grant(s: &mut Session, dir: &TempDir) {
    s.allow_media_dirs(vec![dir.path().join("left"), dir.path().join("right")])
        .unwrap();
}

fn index(directory: &Path) -> std::path::PathBuf {
    fs::read_dir(directory.join(".velto-resources"))
        .unwrap()
        .map(|item| item.unwrap().path())
        .find(|path| path.extension().unwrap() == "json")
        .unwrap()
}

fn preview(s: &mut Session) -> Value {
    run(s, json!({"op":"collect_project","path":"Package"})).unwrap()
}

fn save(s: &mut Session, plan: &Value) -> Outcome<Value> {
    run(
        s,
        json!({"op":"collect_project","path":plan["path"],"preview_id":plan["preview_id"]}),
    )
}

// Inspect the archived source and pool without opening the export as a session.
fn archived_item(root: &Path, id: &str) -> Value {
    let path = root.join("project.velto");
    let text = fs::read_to_string(&path).unwrap();
    let (project, states) = crate::format::parse_with_states(&text).unwrap();
    let pool = crate::resource_pool::Pool::open(&path, &project, &text, &states).unwrap();
    pool.verify_dependencies().unwrap();
    pool.rows().find(|row| row["id"] == id).unwrap()
}

#[test]
fn marker_follows_the_original_version_when_relinked_and_moved() {
    let (dir, mut s) = source();
    grant(&mut s, &dir);
    edit(
        &mut s,
        json!({"op":"protect_resource","id":"media:solo","protected":true}),
    );
    // Supply only a persisted marker on an inert frame-bounded resource.
    let path = index(dir.path());
    let mut metadata: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    metadata["entries"]["media:solo"]["recording_version"] =
        item(&s, "media:solo")["version"].clone();
    fs::write(&path, metadata.to_string()).unwrap();
    edit(
        &mut s,
        json!({"op":"edit_media","action":"relink","id":"solo","path":"right/same.wav"}),
    );
    let plan = preview(&mut s);
    save(&mut s, &plan).unwrap();
    let package = dir.path().join("Package");
    let moved = dir.path().join("Elsewhere");
    fs::rename(package, &moved).unwrap();
    let row = archived_item(&moved, "media:solo");
    assert_eq!(row["versions"].as_array().unwrap().len(), 2);
    assert_eq!(row["recording_version"], row["versions"][0]);
    assert_eq!(row["recording"], false);
    assert_eq!(row["media_versions"][0]["frames"], 48000);
    let path = pack(&mut s, "Recorded.veltopack");
    let copy = open_package(&path);
    assert_eq!(item(&copy, "media:solo"), row);
}

#[test]
fn move_and_reopen_retains_paths_versions_protection_and_both_opaque_streams() {
    let (dir, mut s) = source();
    grant(&mut s, &dir);
    edit(
        &mut s,
        json!({"op":"edit_media","action":"relink","id":"old","path":"left/same.wav","duration_seconds":4}),
    );
    edit(
        &mut s,
        json!({"op":"edit_media","action":"delete","id":"old"}),
    );
    edit(
        &mut s,
        json!({"op":"protect_resource","id":"media:old","protected":true}),
    );
    edit(
        &mut s,
        json!({"op":"protect_resource","id":RIFF,"protected":true}),
    );
    let fx = Target {
        instance: "hidden",
        plugin: "unknown",
        version: 1,
    };
    let state = Snapshot {
        component: b"component".to_vec(),
        controller: Some(b"controller".to_vec()),
    };
    s.insert_plugin_state(s.doc.revision, fx, state.clone())
        .unwrap();
    let preset = s
        .list_resources(Some(json!({"kind":"plugin_state"})), None, None)
        .unwrap()["resources"][0]["id"]
        .clone();
    edit(&mut s, json!({"op":"undo"}));
    let archive = index(dir.path());
    let original_index = fs::read(&archive).unwrap();
    let source = fs::read(&s.path).unwrap();
    let history = (s.doc.revision, s.undo.clone(), s.redo.clone());
    let original_id = s.project().unwrap().id.clone();
    let original_pattern = item(&s, RIFF);
    fs::write(archive.with_file_name("unrelated.blob"), b"leave behind").unwrap();

    let plan = preview(&mut s);
    assert_eq!(plan["created"], false);
    assert_eq!(plan["files"].as_array().unwrap().len(), 2);
    assert_eq!(plan["media_bytes"], 11);
    assert_eq!(plan["preview_id"], preview(&mut s)["preview_id"]);
    let package = dir.path().join("Package");
    assert!(!package.exists());
    let result = save(&mut s, &plan).unwrap();
    assert_eq!(result["created"], true);
    assert_ne!(result["project_id"], original_id);
    assert_eq!(s.project().unwrap().id, original_id);
    assert_eq!(fs::read(&s.path).unwrap(), source);
    assert_eq!(fs::read(&archive).unwrap(), original_index);
    assert_eq!((s.doc.revision, s.undo.clone(), s.redo.clone()), history);
    assert_eq!(
        fs::read(dir.path().join("left/same.wav")).unwrap(),
        b"first"
    );
    assert_eq!(
        fs::read(dir.path().join("right/same.wav")).unwrap(),
        b"second"
    );
    assert!(!package.join(".velto-resources/unrelated.blob").exists());
    assert_eq!(fs::read_dir(package.join("Media")).unwrap().count(), 2);
    assert!(crate::package_workspace::Workspace::open(&package).is_err());
    assert!(crate::package_workspace::Workspace::open(&package.join("project.velto")).is_err());
    let before = archived_item(&package, "media:old");
    assert!(save(&mut s, &plan).is_err());
    let packed = pack(&mut s, "Copy.veltopack");
    drop(s);

    let elsewhere = tempfile::tempdir().unwrap();
    let moved = elsewhere.path().join("Moved");
    fs::rename(package, &moved).unwrap();
    let path = elsewhere.path().join("Moved.veltopack");
    fs::rename(packed, &path).unwrap();
    drop(dir);
    let archived = fs::read_to_string(moved.join("project.velto")).unwrap();
    assert_eq!(
        crate::format::parse(&archived).unwrap().id,
        result["project_id"]
    );
    assert_eq!(archived_item(&moved, "media:old"), before);
    let mut copy = open_package(&path);
    assert_ne!(copy.project().unwrap().id, result["project_id"]);
    assert!(copy.undo.is_empty() && copy.redo.is_empty());
    assert!(
        copy.doc
            .source
            .contains("frames 48000 48000 // keep this\r\n")
    );
    assert!(copy.doc.source.contains("uid original:keep\r\n"));
    assert_eq!(item(&copy, RIFF), original_pattern);
    let sources = &copy.project().unwrap().media;
    assert_eq!(sources[0].path, sources[1].path);
    assert!(sources[0].path.starts_with("Media/"));
    assert_eq!(fs::read(moved.join(&sources[0].path)).unwrap(), b"first");
    assert_eq!(
        fs::read(copy.path.with_file_name(&sources[0].path)).unwrap(),
        b"first"
    );
    let row = item(&copy, "media:old");
    assert_eq!(row, before);
    assert_eq!(row["in_source"], false);
    assert_eq!(row["protected"], true);
    assert_eq!(row["versions"].as_array().unwrap().len(), 2);
    edit(
        &mut copy,
        json!({"op":"reuse_resource","id":"media:old","version":row["versions"][0]}),
    );
    let restored = copy
        .project()
        .unwrap()
        .media
        .iter()
        .find(|m| m.id == "old")
        .unwrap();
    assert!(restored.path.starts_with("Media/"));
    assert_eq!(fs::read(moved.join(&restored.path)).unwrap(), b"second");
    assert_eq!(
        fs::read(copy.path.with_file_name(&restored.path)).unwrap(),
        b"second"
    );
    assert_eq!(restored.duration_seconds, Some(3.));
    edit(
        &mut copy,
        json!({"op":"reuse_resource","id":preset,"instance":"hidden"}),
    );
    assert_eq!(copy.plugin_snapshot(copy.doc.revision, fx).unwrap(), state);
    edit(&mut copy, json!({"op":"save_package"}));
    drop(copy);
    let reopened = open_package(&path);
    assert_eq!(item(&reopened, "media:old")["version"], row["versions"][0]);
    assert_eq!(
        reopened.plugin_snapshot(reopened.doc.revision, fx).unwrap(),
        state
    );
    assert_eq!(
        item(&reopened, "media:old")["versions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(
        reopened
            .project()
            .unwrap()
            .media
            .iter()
            .all(|m| m.path.starts_with("Media/"))
    );
}

#[test]
fn unauthorized_retained_files_links_and_traversal_fail_before_publication() {
    let (dir, mut s) = source();
    edit(
        &mut s,
        json!({"op":"edit_media","action":"delete","id":"old"}),
    );
    s.allow_media_dirs(vec![dir.path().join("left")]).unwrap();
    let request = json!({"op":"collect_project","path":"Package"});
    assert_eq!(run(&mut s, request.clone()).unwrap_err().0, "denied");
    assert_eq!(
        run(&mut s, json!({"op":"pack_project","path":"Copy.veltopack"}))
            .unwrap_err()
            .0,
        "denied"
    );
    assert!(!dir.path().join("Copy.veltopack").exists());
    grant(&mut s, &dir);
    let hard = dir.path().join("link");
    fs::hard_link(dir.path().join("right/same.wav"), &hard).unwrap();
    assert_eq!(run(&mut s, request.clone()).unwrap_err().0, "denied");
    fs::remove_file(hard).unwrap();
    for path in [
        "",
        "../escape",
        "left/../escape",
        ".velto-resources/copy",
        "left",
        "original.velto",
    ] {
        assert!(run(&mut s, json!({"op":"collect_project","path":path})).is_err());
    }
    edit(
        &mut s,
        json!({"op":"edit_media","action":"relink","id":"alias","path":"left/../left/same.wav"}),
    );
    assert_eq!(run(&mut s, request).unwrap_err().0, "denied");
    assert!(!dir.path().join("Package").exists());
}

#[test]
fn preview_binds_revision_folder_source_manifest_and_file_bytes() {
    let (dir, mut s) = source();
    grant(&mut s, &dir);
    edit(
        &mut s,
        json!({"op":"protect_resource","id":"media:old","protected":true}),
    );
    let plan = preview(&mut s);
    let mut changed = plan.clone();
    changed["path"] = json!("Other");
    assert_eq!(save(&mut s, &changed).unwrap_err().0, "conflict");
    assert!(!dir.path().join("Other").exists());
    let media = dir.path().join("left/same.wav");
    fs::write(&media, b"equal").unwrap();
    assert_eq!(save(&mut s, &plan).unwrap_err().0, "conflict");
    fs::write(media, b"first").unwrap();
    let archive = index(dir.path());
    let original = fs::read(&archive).unwrap();
    let mut entries: Value = serde_json::from_slice(&original).unwrap();
    entries["entries"]["media:old"]["protected"] = json!(false);
    fs::write(&archive, entries.to_string()).unwrap();
    assert_eq!(save(&mut s, &plan).unwrap_err().0, "conflict");
    fs::write(&archive, original).unwrap();
    let revision = s.doc.revision;
    edit(&mut s, json!({"op":"set_tempo","tempo":133}));
    assert_eq!(
        s.collect_project(revision, "Package", None).unwrap_err().0,
        "conflict"
    );
    assert_eq!(save(&mut s, &plan).unwrap_err().0, "conflict");
    let plan = preview(&mut s);
    fs::write(&s.path, b"external change").unwrap();
    assert_eq!(save(&mut s, &plan).unwrap_err().0, "conflict");
    assert_eq!(fs::read(&s.path).unwrap(), b"external change");
    assert!(!dir.path().join("Package").exists());
}

#[test]
fn corrupt_controller_cleans_up_staged_files_without_changing_the_source() {
    let (dir, mut s) = source();
    grant(&mut s, &dir);
    let target = Target {
        instance: "opaque",
        plugin: "missing",
        version: 2,
    };
    s.insert_plugin_state(
        s.doc.revision,
        target,
        Snapshot {
            component: b"one".to_vec(),
            controller: Some(b"two".to_vec()),
        },
    )
    .unwrap();
    let plan = preview(&mut s);
    let controller = fs::read_dir(dir.path().join(".velto-resources"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|p| fs::read(p).unwrap() == b"two")
        .unwrap();
    fs::write(&controller, b"bad").unwrap();
    let count = fs::read_dir(dir.path()).unwrap().count();
    let original = fs::read(&s.path).unwrap();
    assert!(save(&mut s, &plan).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), count);
    assert_eq!(fs::read(controller).unwrap(), b"bad");
    assert_eq!(fs::read(&s.path).unwrap(), original);
    assert!(!dir.path().join("Package").exists());
}
