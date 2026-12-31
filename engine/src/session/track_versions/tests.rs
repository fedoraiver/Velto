//! Closed synthetic documents with no audio device or host.
use super::*;
use serde_json::{Value, json};
use std::fs;

const SONG: &str = r#"velto 1 id versions
title "Alternatives"
tempo 120
meter 4/4
bars 8
track a "Keys"
  clip lead 1:1 p
  clip last 2:1 p uid origin:last
end
pattern p 1
  note 1:1 C4 1 id n
end
finish"#;

fn session() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project.velto");
    fs::write(&path, SONG).unwrap();
    let session = Session::open(path, dir.path().join("settings.json"));
    assert_eq!(session.doc.error, None);
    (dir, session)
}

fn run(session: &mut Session, mut cmd: Value) -> Outcome<Value> {
    cmd["revision"] = json!(session.doc.revision);
    session.execute(serde_json::from_value(cmd).unwrap())
}

#[test]
fn track_versions_history_reopen_and_selection_use_the_public_command() {
    let (dir, mut s) = session();
    let select = json!({"op":"select","track":"a","clip":"origin:last"});
    s.execute(serde_json::from_value(select).unwrap()).unwrap();
    let revision = s.doc.revision;
    let duplicate = json!({"op":"edit_track_version","track":"a","action":"duplicate","name":"B"});
    run(&mut s, duplicate).unwrap();
    let copy = s.state.clip.clone().unwrap();
    assert_ne!(copy, "last");
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.doc.revision, revision + 1);
    let candidate = s.doc.source.clone();
    let undo = run(&mut s, json!({"op":"undo"})).unwrap();
    assert_eq!(undo["status"]["clip"], "last");
    assert_eq!(s.doc.source, SONG);
    let redo = run(&mut s, json!({"op":"redo"})).unwrap();
    assert_eq!(redo["status"]["clip"], copy);
    assert_eq!(s.doc.source, candidate);
    drop(s);
    let mut reopened = Session::open(
        dir.path().join("project.velto"),
        dir.path().join("settings.json"),
    );
    let activate = json!({
        "op":"edit_track_version","track":"a","action":"activate","version":"main"
    });
    run(&mut reopened, activate.clone()).unwrap();
    assert_eq!(reopened.state.clip.as_deref(), Some("last"));
    let revision = reopened.doc.revision;
    run(&mut reopened, activate).unwrap();
    assert_eq!(reopened.doc.revision, revision);
    assert_eq!(reopened.undo.len(), 1);
    assert!(reopened.audio.is_none());
}

#[test]
fn track_versions_stale_or_externally_modified_source_never_commits() {
    let (_dir, mut s) = session();
    let mut cmd = json!({
        "op":"edit_track_version","track":"a","action":"create","name":"B",
        "revision":s.doc.revision + 1
    });
    let before = s.state.clip.clone();
    let error = s
        .execute(serde_json::from_value(cmd.clone()).unwrap())
        .unwrap_err();
    assert_eq!(error.0, "conflict");
    cmd["revision"] = json!(s.doc.revision);
    let external = format!("{SONG}\n// external draft");
    fs::write(&s.path, &external).unwrap();
    let error = s.execute(serde_json::from_value(cmd).unwrap()).unwrap_err();
    assert_eq!(error.0, "conflict");
    assert_eq!(fs::read_to_string(&s.path).unwrap(), external);
    assert_eq!(s.state.clip, before);
    assert!(s.undo.is_empty() && s.redo.is_empty());
}

#[test]
fn track_versions_prepares_referenced_embedded_media_after_reopen_only() {
    use crate::{audio::media::Loaded, package, package_workspace::Workspace};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("Media")).unwrap();
    let asset = "Media/import_11111111111111111111111111111111.aif";
    let unused = "Media/import_22222222222222222222222222222222.aif";
    for path in [asset, unused] {
        fs::write(root.join(path), b"marker").unwrap();
    }
    let text = SONG
        .replace(
            "  clip lead",
            "  track_version main active \"Main\"\n  track_version b inactive \"B\"\n  \
             media_clip hidden 3:1 take 0 1 version b\n  clip lead",
        )
        .replace(
            "finish",
            &format!("media take \"{asset}\" 1\nmedia spare \"{unused}\" 1\nfinish"),
        );
    fs::write(root.join("project.velto"), text).unwrap();
    let packed = root.join("test.veltopack");
    package::write(root, &mut fs::File::create_new(&packed).unwrap(), "copy").unwrap();
    let workspace = Workspace::open(&packed).unwrap();
    let mut s = Session::open(workspace.project().to_owned(), root.join("settings.json"));
    assert_eq!(s.doc.error, None);
    s.workspace = Some(workspace);
    s.media.mock_decode = Some(|source, bytes, _| {
        assert_eq!(bytes, b"marker");
        Ok(Loaded::metadata(source, true))
    });
    s.restore_package_freezes();
    assert!(s.media.prepared("take"));
    assert!(!s.media.prepared("spare"));
    assert!(
        s.project().unwrap().tracks[0]
            .clips
            .iter()
            .all(|c| c.media.is_none())
    );
    assert!(s.undo.is_empty() && s.audio.is_none());
}
