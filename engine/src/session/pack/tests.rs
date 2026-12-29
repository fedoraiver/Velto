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
