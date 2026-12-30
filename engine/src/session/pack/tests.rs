//! Exercise the actual collection preview and permissions with opaque bytes.
use super::*;
use std::fs;
use tempfile::{TempDir, tempdir};

const SOURCE: &str = concat!(
    "velto 1 id original\ntitle \"Package\"\ntempo 120\nmeter 4/4\nbars 8\n",
    "media a \"take.wav\" 1\nmedia b \"./take.wav\" 2\n",
    "track t \"T\"\nend\nfinish\n"
);
const PACKAGE: &str = "Portable.veltopack";

fn fixture() -> (TempDir, Session) {
    let dir = tempdir().unwrap();
    let project = dir.path().join("original.velto");
    fs::write(&project, SOURCE).unwrap();
    fs::write(dir.path().join("take.wav"), b"opaque").unwrap();
    let session = Session::open(
        project.canonicalize().unwrap(),
        dir.path().join("prefs.json"),
    );
    (dir, session)
}

#[test]
fn preview_and_confirmation_use_the_same_grants_and_stable_destination() {
    let (dir, mut session) = fixture();
    let revision = session.doc.revision;
    assert_eq!(
        session
            .pack_project(revision, PACKAGE, None, "copy")
            .unwrap_err()
            .0,
        "denied"
    );
    session
        .allow_media_dirs(vec![dir.path().to_owned()])
        .unwrap();
    let before = fs::read_dir(dir.path()).unwrap().count();
    let plan = session
        .pack_project(revision, PACKAGE, None, "copy")
        .unwrap();
    assert_eq!(plan["created"], false);
    assert_eq!(plan["files"].as_array().unwrap().len(), 1);
    assert_eq!(plan["media_bytes"], 6);
    assert_eq!(
        plan["preview_id"],
        session
            .pack_project(revision, PACKAGE, None, "copy")
            .unwrap()["preview_id"]
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), before);
    let token = plan["preview_id"].as_str();
    assert_eq!(
        session
            .pack_project(revision, "Other.veltopack", token, "copy")
            .unwrap_err()
            .0,
        "conflict"
    );
    let result = session
        .pack_project(revision, PACKAGE, token, "copy")
        .unwrap();
    assert_eq!(result["created"], true);
    assert_eq!(result["project"], plan["project"]);
    assert_eq!(result["preview_id"], plan["preview_id"]);
    assert_ne!(result["project_id"], "original");
    assert_eq!(session.doc.revision, revision);
    assert_eq!(session.doc.source, SOURCE);
    assert!(session.undo.is_empty() && session.redo.is_empty());
    let file = dir.path().join(PACKAGE);
    assert_eq!(Path::new(result["project"].as_str().unwrap()), file);
    let moved = tempdir().unwrap();
    assert_eq!(package::unpack(&file, moved.path()).unwrap(), "copy");
    let text = fs::read_to_string(moved.path().join(collect::PROJECT)).unwrap();
    let project = format::parse(&text).unwrap();
    assert_eq!(project.id, result["project_id"]);
    assert_eq!(project.media[0].path, project.media[1].path);
    assert_eq!(
        fs::read(moved.path().join(&project.media[0].path)).unwrap(),
        b"opaque"
    );
    assert!(
        session
            .pack_project(revision, PACKAGE, token, "copy")
            .is_err()
    );
}

#[test]
fn stale_and_competing_writes_never_publish_or_replace_a_target() {
    let (dir, mut session) = fixture();
    session
        .allow_media_dirs(vec![dir.path().to_owned()])
        .unwrap();
    let revision = session.doc.revision;
    for bad in [
        "../bad.veltopack",
        "existing.velto",
        ".velto-resources/bad.veltopack",
    ] {
        assert!(session.pack_project(revision, bad, None, "copy").is_err());
    }
    assert!(
        session
            .pack_project(revision, PACKAGE, None, "link")
            .is_err()
    );
    let plan = session
        .pack_project(revision, PACKAGE, None, "copy")
        .unwrap();
    let token = plan["preview_id"].as_str();
    let package = dir.path().join(PACKAGE);
    fs::write(dir.path().join("take.wav"), b"change").unwrap();
    assert_eq!(
        session
            .pack_project(revision, PACKAGE, token, "copy")
            .unwrap_err()
            .0,
        "conflict"
    );
    assert!(!package.exists());
    fs::write(dir.path().join("take.wav"), b"opaque").unwrap();
    fs::write(&package, b"reserved").unwrap();
    assert!(
        session
            .pack_project(revision, PACKAGE, token, "copy")
            .is_err()
    );
    assert_eq!(fs::read(package).unwrap(), b"reserved");
}

#[test]
fn symlink_mode_round_trips_without_materializing_links() {
    let dir = tempdir().unwrap();
    let project = dir.path().join("empty.velto");
    let text = SOURCE
        .lines()
        .filter(|row| !row.starts_with("media "))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&project, text).unwrap();
    let session = Session::open(project, dir.path().join("prefs.json"));
    let revision = session.doc.revision;
    let plan = session
        .pack_project(revision, PACKAGE, None, "symlink")
        .unwrap();
    let token = plan["preview_id"].as_str();
    assert_eq!(
        session
            .pack_project(revision, PACKAGE, token, "copy")
            .unwrap_err()
            .0,
        "conflict"
    );
    session
        .pack_project(revision, PACKAGE, token, "symlink")
        .unwrap();
    let moved = tempdir().unwrap();
    assert_eq!(
        package::unpack(&dir.path().join(PACKAGE), moved.path()).unwrap(),
        "symlink"
    );
    assert!(moved.path().join(".velto-links.json").is_file());
    assert_eq!(fs::read_dir(moved.path().join("Media")).unwrap().count(), 0);
}

#[test]
fn repacking_preserves_live_and_historical_freezes_without_granting_a_directory() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let live = "Media/freeze_11111111111111111111111111111111.wav";
    let old = "Media/freeze_22222222222222222222222222222222.wav";
    let media = root.join("Media");
    fs::create_dir(&media).unwrap();
    fs::write(root.join(live), b"current").unwrap();
    fs::write(root.join(old), b"history").unwrap();
    let source = SOURCE
        .replace(
            "media a \"take.wav\" 1",
            &format!("media frozen_11111111111111111111111111111111 \"{live}\" 1"),
        )
        .replace("media b \"./take.wav\" 2\n", "");
    fs::write(root.join(collect::PROJECT), source).unwrap();
    let owner = format!("{:x}", Sha256::digest(b"project:original"));
    let manifest = json!({"format":2,"owner":owner,"entries":{
        "media:frozen_22222222222222222222222222222222":{"protected":true,"versions":[
            {"kind":"media","path":old,"attributes":"2"}
        ]}
    }});
    let resources = root.join(".velto-resources");
    fs::create_dir(&resources).unwrap();
    fs::write(
        resources.join(format!("pool-{owner}.json")),
        manifest.to_string(),
    )
    .unwrap();
    fs::write(root.join(package::LINKS), br#"{"version":1,"files":[]}"#).unwrap();
    let package = root.join(PACKAGE);
    package::write(
        root,
        &mut fs::File::create_new(&package).unwrap(),
        "symlink",
    )
    .unwrap();
    let workspace = crate::package_workspace::Workspace::open(&package).unwrap();
    let mut session = Session::open(workspace.project().to_owned(), root.join("prefs.json"));
    assert!(session.read_project_media(live, None).is_err());
    session.workspace = Some(workspace);
    session.package_path = Some(package);
    assert_eq!(
        session.read_project_media(live, None).unwrap().0,
        b"current"
    );
    assert!(session.link_targets().unwrap().is_empty());
    assert_eq!(session.restore_media_links().unwrap()["restored"], 0);
    let revision = session.doc.revision;
    assert!(
        session
            .relink_media_link(revision, live, "external.wav")
            .is_err()
    );
    for mode in ["copy", "symlink"] {
        let name = format!("new-{mode}.veltopack");
        let plan = session.pack_project(revision, &name, None, mode).unwrap();
        assert_eq!(plan["media_bytes"], 14);
        assert_eq!(plan["files"].as_array().unwrap().len(), 2);
        session
            .pack_project(revision, &name, plan["preview_id"].as_str(), mode)
            .unwrap();
        let moved = tempdir().unwrap();
        assert_eq!(
            package::unpack(&root.join(name), moved.path()).unwrap(),
            mode
        );
        for (path, data) in [(live, b"current"), (old, b"history")] {
            let file = moved.path().join(path);
            assert!(file.symlink_metadata().unwrap().is_file());
            assert_eq!(fs::read(file).unwrap(), data);
        }
        if mode == "symlink" {
            let descriptor: Value =
                serde_json::from_slice(&fs::read(moved.path().join(package::LINKS)).unwrap())
                    .unwrap();
            assert_eq!(descriptor, json!({"version":1,"files":[]}));
        }
    }
    let extra = "Media/freeze_33333333333333333333333333333333.wav";
    let outside_index = session.path.with_file_name(extra);
    fs::write(&outside_index, b"unlisted").unwrap();
    assert!(session.read_project_media(extra, None).is_err());
    fs::remove_file(outside_index).unwrap();
    fs::write(session.path.with_file_name(old), b"altered").unwrap();
    assert!(
        session
            .pack_project(revision, "changed.veltopack", None, "symlink")
            .is_err()
    );
}

#[test]
fn package_session_guards_private_files_and_reopens_without_external_media() {
    let (dir, mut session) = fixture();
    session
        .allow_media_dirs(vec![dir.path().to_owned()])
        .unwrap();
    let rev = session.doc.revision;
    let preview = session.pack_project(rev, PACKAGE, None, "copy").unwrap();
    session
        .pack_project(rev, PACKAGE, preview["preview_id"].as_str(), "copy")
        .unwrap();
    let package = dir.path().join(PACKAGE).canonicalize().unwrap();
    let open = || {
        let lease = crate::project_lock::ProjectLock::acquire(&package).unwrap();
        let w = crate::package_workspace::Workspace::open(&package).unwrap();
        let mut s = Session::open(w.project().to_owned(), dir.path().join("package.json"));
        s.allow_media_dirs(vec![w.project().with_file_name("Media")])
            .unwrap();
        s.attach_project(package.clone(), lease, Some(w), None, 0);
        s
    };
    {
        let mut s = open();
        assert_eq!(s.output_base(), package);
        let internal = s.path.with_file_name("side.velto");
        assert!(Session::create_managed(&internal).is_err());
        assert!(!internal.exists());
        let rev = s.doc.revision;
        let media = s.project().unwrap().media[0].path.clone();
        let original = s.resource_pool().unwrap().manifest_stamp();
        let text = s.doc.source.replace(&media, "elsewhere.wav");
        assert!(s.save(text, super::super::Change::Edit).is_err());
        assert_eq!(s.resource_pool().unwrap().manifest_stamp(), original);
        assert_eq!(s.doc.revision, rev);
        assert!(
            s.pack_project(rev, "bad.veltopack", None, "symlink")
                .is_err()
        );
        s.save(
            s.doc.source.replace("Package", "Saved"),
            super::super::Change::Edit,
        )
        .unwrap();
        assert!(s.package_dirty);
        s.save_package(s.doc.revision).unwrap();
        assert!(!s.package_dirty && !s.workspace.as_ref().unwrap().dirty());
        let saved = fs::read(&package).unwrap();
        let repeated = s.save_package(s.doc.revision).unwrap();
        assert!(repeated["commit"].is_null());
        assert_eq!(fs::read(&package).unwrap(), saved);
    }
    let s = open();
    assert!(s.doc.source.contains("Saved"));
    assert_eq!(fs::read(dir.path().join("take.wav")).unwrap(), b"opaque");
}

const LIVE: &str = "Media/0001-live.wav";
const EARLIER: &str = "Media/0002-earlier.wav";

fn managed(path: &Path) -> Session {
    let lease = crate::project_lock::ProjectLock::acquire(path).unwrap();
    let workspace = crate::package_workspace::Workspace::open(path).unwrap();
    let mut session = Session::open(
        workspace.project().to_owned(),
        path.with_extension("settings.json"),
    );
    // Like engine startup, grant the shared directory before the desktop
    // switches to its own checkout. Never grant the new draft directory.
    session
        .allow_media_dirs(vec![workspace.project().with_file_name("Media")])
        .unwrap();
    session.attach_project(
        path.to_owned(),
        lease,
        Some(workspace),
        Some(("test".into(), "private".into())),
        0,
    );
    assert!(session.private_view());
    session
}

fn managed_fixture() -> (TempDir, Session) {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("Working.veltopack");
    let source = SOURCE
        .replace(" id original", " // keep")
        .replace("./take.wav", EARLIER)
        .replace("take.wav", LIVE);
    fs::write(root.join(collect::PROJECT), source).unwrap();
    fs::create_dir(root.join("Media")).unwrap();
    fs::write(root.join(LIVE), b"live").unwrap();
    fs::write(root.join(EARLIER), b"earlier").unwrap();
    package::encode(
        &root,
        &mut fs::File::create_new(&path).unwrap(),
        "copy",
        Some(b"private workspace history"),
        &|name| root.join(name),
    )
    .unwrap();
    let mut session = managed(&path);
    let draft = session
        .doc
        .source
        .replace("Package", "Draft")
        .replace(&format!("media b \"{EARLIER}\" 2\n"), "");
    session.save(draft, Change::Edit).unwrap();
    session
        .protect_resource(session.doc.revision, "media:b", true)
        .unwrap();
    (dir, session)
}

#[test]
fn managed_copy_forks_the_draft_and_its_checkpoints_without_workspace_history() {
    use crate::{plugin_state::Snapshot, session::plugin_history::Target};
    let (dir, mut s) = managed_fixture();
    let target = Target {
        instance: "rack",
        plugin: "offline",
        version: 1,
    };
    let state = Snapshot {
        component: b"component".to_vec(),
        controller: Some(b"controller".to_vec()),
    };
    s.insert_plugin_state(s.doc.revision, target, state.clone())
        .unwrap();
    s.save(s.doc.source.replace("Draft", "Redo only"), Change::Edit)
        .unwrap();
    s.restore_step(false).unwrap();
    assert!(s.package_dirty && !s.undo.is_empty() && !s.redo.is_empty());
    assert!(!s.project().unwrap().id_persisted);
    assert!(s.shared_document().source.contains("Package"));
    assert!(s.media_dirs.read(&s.path, LIVE, None).is_err());
    assert_eq!(s.read_project_media(LIVE, None).unwrap().0, b"live");
    let original = fs::read(s.output_base()).unwrap();
    assert!(package::verified_history(&original).unwrap().is_some());
    let before = (s.undo.clone(), s.redo.clone(), s.doc.source.clone());
    let id = s.project().unwrap().id.clone();
    let revision = s.doc.revision;
    let stamp = s.resource_pool().unwrap().manifest_stamp();
    let plan = s.pack_project(revision, PACKAGE, None, "copy").unwrap();
    assert_eq!(plan["created"], false);
    assert!(plan.get("project_id").is_none());
    assert_eq!(plan["media_bytes"], 11);
    let files = plan["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    for member in [LIVE, EARLIER] {
        assert!(
            files
                .iter()
                .any(|f| f["source"] == member && f["path"] == member)
        );
    }
    let path = dir.path().join(PACKAGE);
    assert!(!path.exists());
    let digest = Sha256::digest(&state.component);
    let checkpoint = s
        .path
        .with_file_name(".velto-resources")
        .join(format!("{digest:x}.blob"));
    assert_eq!(fs::read(&checkpoint).unwrap(), state.component);
    fs::write(&checkpoint, b"corrupted").unwrap();
    assert!(
        s.pack_project(revision, PACKAGE, plan["preview_id"].as_str(), "copy")
            .is_err()
    );
    assert!(!path.exists());
    fs::write(&checkpoint, &state.component).unwrap();
    let plan = s.pack_project(revision, PACKAGE, None, "copy").unwrap();
    let result = s
        .pack_project(revision, PACKAGE, plan["preview_id"].as_str(), "copy")
        .unwrap();
    assert_eq!(result["created"], true);
    for field in ["revision", "project", "path", "preview_id", "media_mode"] {
        assert_eq!(result[field], plan[field]);
    }
    let bytes = fs::read(&path).unwrap();
    assert!(package::verified_history(&bytes).unwrap().is_none());
    let copy = managed(&path.canonicalize().unwrap());
    let project = copy.project().unwrap();
    assert_eq!(project.id, result["project_id"]);
    assert!(project.id_persisted && project.id != id);
    assert!(copy.undo.is_empty() && copy.redo.is_empty() && !copy.package_dirty);
    let mut expected = before.2.clone();
    identity::set(&mut expected, &project.id);
    assert_eq!(copy.doc.source, expected);
    assert_eq!(
        copy.plugin_snapshot(copy.doc.revision, target).unwrap(),
        state
    );
    assert_eq!(copy.read_project_media(LIVE, None).unwrap().0, b"live");
    assert_eq!(
        copy.read_project_media(EARLIER, None).unwrap().0,
        b"earlier"
    );
    let rows = |session: &Session| session.resource_pool().unwrap().rows().collect::<Vec<_>>();
    let copied = rows(&copy);
    assert_eq!(copied, rows(&s));
    let retained = copied.iter().find(|r| r["id"] == "media:b").unwrap();
    assert_eq!(retained["protected"], true);
    assert_eq!(retained["in_source"], false);
    assert_eq!(fs::read(s.output_base()).unwrap(), original);
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.project().unwrap().id, id);
    assert!(!s.project().unwrap().id_persisted && s.package_dirty);
    assert_eq!(s.resource_pool().unwrap().manifest_stamp(), stamp);
    assert!(s.media_dirs.read(&s.path, LIVE, None).is_err());
    assert_eq!(s.undo, before.0);
    assert_eq!(s.redo, before.1);
    assert_eq!(s.doc.source, before.2);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), before.2);
}

#[test]
fn managed_copy_rejects_unlisted_and_replaced_members_and_a_vacated_original_path() {
    let (dir, s) = managed_fixture();
    let revision = s.doc.revision;
    let original = fs::read(s.output_base()).unwrap();
    let before = (s.undo.clone(), s.redo.clone(), s.doc.source.clone());
    let extra = "Media/unlisted.wav";
    fs::write(s.path.with_file_name(extra), b"unlisted").unwrap();
    assert!(s.read_project_media(extra, None).is_err());
    fs::remove_file(s.path.with_file_name(extra)).unwrap();
    let plan = s.pack_project(revision, PACKAGE, None, "copy").unwrap();
    let token = plan["preview_id"].as_str();
    fs::write(s.path.with_file_name(EARLIER), b"changed").unwrap();
    assert!(s.read_project_media(EARLIER, None).is_err());
    assert!(s.pack_project(revision, PACKAGE, token, "copy").is_err());
    assert!(!dir.path().join(PACKAGE).exists());
    fs::write(s.path.with_file_name(EARLIER), b"earlier").unwrap();
    let moved = dir.path().join("Moved.veltopack");
    fs::rename(s.output_base(), &moved).unwrap();
    assert!(
        s.pack_project(revision, "Working.veltopack", None, "copy")
            .is_err()
    );
    assert!(!s.output_base().exists());
    let plan = s.pack_project(revision, PACKAGE, None, "copy").unwrap();
    s.pack_project(revision, PACKAGE, plan["preview_id"].as_str(), "copy")
        .unwrap();
    assert!(!s.output_base().exists());
    assert_eq!(fs::read(moved).unwrap(), original);
    assert!(s.package_dirty);
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.undo, before.0);
    assert_eq!(s.redo, before.1);
    assert_eq!(s.doc.source, before.2);
}
