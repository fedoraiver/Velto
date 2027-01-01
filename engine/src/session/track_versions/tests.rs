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

fn passive(path: std::path::PathBuf) -> Session {
    let settings = crate::settings::SettingsStore::passive(path.with_file_name("unused.json"));
    let mut session = Session::empty(path, settings, crate::reload::Watcher::passive());
    session.external(session.read());
    assert_eq!(session.doc.error, None);
    session
}

fn session() -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project.velto");
    fs::write(&path, SONG).unwrap();
    let session = passive(path);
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
    let mut reopened = passive(dir.path().join("project.velto"));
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
    let mut s = passive(workspace.project().to_owned());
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

#[test]
fn track_versions_each_action_is_one_reversible_edit_and_preview_is_inert() {
    let (_dir, mut s) = session();
    let create = json!({"op":"edit_track_version","track":"a","action":"create","name":"Blank"});
    let before = s.doc.revision;
    let preview = run(&mut s, json!({"op":"preview_transaction","edits":[create]})).unwrap();
    assert_eq!(preview["changed"], true);
    assert!(s.undo.is_empty());
    assert_eq!(s.doc.revision, before);
    for edit in [
        create,
        json!({"op":"edit_track_version","track":"a","action":"rename","version":"main","name":"Keys"}),
        json!({"op":"edit_track_version","track":"a","action":"activate","version":"main"}),
        json!({"op":"edit_track_version","track":"a","action":"duplicate","name":"Copy"}),
        json!({"op":"edit_track_version","track":"a","action":"delete","version":"main"}),
    ] {
        let old = s.doc.source.clone();
        let count = s.undo.len();
        run(&mut s, edit).unwrap();
        let new = s.doc.source.clone();
        assert_ne!(new, old);
        assert_eq!(s.undo.len(), count + 1);
        let receipt = run(&mut s, json!({"op":"undo"})).unwrap();
        assert_eq!(
            receipt["history"]["edit"]["operation"],
            "edit_track_version"
        );
        assert_eq!(s.doc.source, old);
        run(&mut s, json!({"op":"redo"})).unwrap();
        assert_eq!(s.doc.source, new);
        assert_eq!(s.undo.len(), count + 1);
    }
}

#[test]
fn track_versions_linked_package_preserves_inert_archive_notes_and_curves() {
    use crate::{ara_archive, model::media::AraBinding, package};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project.velto");
    let archive = b"inert version archive";
    let digest = ara_archive::store(&path, archive).unwrap();
    let binding = AraBinding {
        module_id: "a".repeat(64),
        class_id: "B".repeat(32),
        fingerprint: "c".repeat(64),
        source_id: AraBinding::source_id("take", &"d".repeat(64)),
        source_fingerprint: "d".repeat(64),
        sample_rate: 48000,
        source_frames: 96000,
        channels: 1,
        modification_id: "original".into(),
        archive_digest: Some(digest.clone()),
        bypassed: true,
    };
    let target = "Media/0001-Original.wav";
    let links = json!({"version":1,"files":[{"source":dir.path().join("absent.wav"),
        "path":target,"bytes":32,"fingerprint":binding.source_fingerprint}]})
    .to_string();
    fs::write(dir.path().join(package::LINKS), &links).unwrap();
    let source = SONG
        .replace(
            "  clip lead",
            &format!("  media_clip region 4:1 take 0 1 ara {binding}\n  clip lead"),
        )
        .replace(
            "finish",
            &format!(
                r#"media take "{target}" frames 96000 48000
curve_source shape 1
curve_point shape left 0 0 linear
curve_point shape right 1 1 linear
curve_instance note1 shape note origin:last:n track:a:velocity t1 1 127 link value level
curve_instance level shape 12 1 clip:a:region:gain_db t2 -12 0
finish"#
            ),
        );
    fs::write(&path, source).unwrap();
    let mut s = passive(path);
    run(
        &mut s,
        json!({"op":"edit_track_version","track":"a","action":"create","name":"Empty"}),
    )
    .unwrap();
    assert!(s.project().unwrap().tracks[0].clips.is_empty());
    assert!(
        run(
            &mut s,
            json!({"op":"edit_media","action":"delete","id":"take"})
        )
        .is_err()
    );
    let packed = dir.path().join("versions.veltopack");
    package::write(
        dir.path(),
        &mut fs::File::create_new(&packed).unwrap(),
        "symlink",
    )
    .unwrap();
    drop(s);
    let unpacked = tempfile::tempdir().unwrap();
    assert_eq!(
        package::unpack(&packed, unpacked.path()).unwrap(),
        "symlink"
    );
    let mut s = passive(unpacked.path().join("project.velto"));
    assert_eq!(
        fs::read_to_string(unpacked.path().join(package::LINKS)).unwrap(),
        links
    );
    assert!(!unpacked.path().join(target).exists());
    assert_eq!(ara_archive::load(&s.path, &digest).unwrap(), archive);
    for id in [
        "pattern:p",
        "media:take",
        "curve_source:shape",
        &format!("ara_archive:{digest}"),
    ] {
        let result = s
            .list_resources(Some(json!({"id":id})), None, None)
            .unwrap();
        assert_eq!(result["resources"][0]["unused"], false, "{result}");
    }
    let project = s.project().unwrap();
    assert_eq!(project.tracks[0].inactive_clips().count(), 3);
    assert_eq!(
        project.curves.instances[0].link.as_ref().unwrap().driver,
        "level"
    );
    assert!(
        s.execute(
            serde_json::from_value(json!({"op":"select","track":"a","clip":"origin:last"}))
                .unwrap()
        )
        .is_err()
    );
    for change in [
        json!({"action":"delete_instance","id":"note1"}),
        json!({"action":"update_instance","id":"level","from":-20}),
        json!({"action":"bind_note","id":"note1","note_id":null}),
    ] {
        let error = run(&mut s, json!({"op":"edit_curves","changes":[change]})).unwrap_err();
        assert!(error.1.contains("Activate"), "{error:?}");
    }
    run(
        &mut s,
        json!({"op":"edit_track_version","track":"a","action":"activate","version":"main"}),
    )
    .unwrap();
    run(&mut s,json!({"op":"transaction","edits":[{"op":"edit_track_version","track":"a","action":"duplicate","name":"Copy"}]})).unwrap();
    let project = s.project().unwrap();
    let copies: Vec<_> = ara_archive::bindings(project).collect();
    assert_eq!(copies.len(), 2);
    assert_ne!(copies[0].modification_id, copies[1].modification_id);
    assert_eq!(copies[0].archive_digest, copies[1].archive_digest);
    assert_eq!(project.curves.instances.len(), 4);
    assert_eq!(
        project.curves.instances[2].link.as_ref().unwrap().driver,
        project.curves.instances[3].id
    );
    run(
        &mut s,
        json!({"op":"edit_track_version","track":"a","action":"delete","version":"main"}),
    )
    .unwrap();
    assert_eq!(ara_archive::bindings(s.project().unwrap()).count(), 1);
    assert_eq!(s.project().unwrap().curves.instances.len(), 2);
    assert_eq!(ara_archive::load(&s.path, &digest).unwrap(), archive);
    assert_eq!(
        fs::read_to_string(unpacked.path().join(package::LINKS)).unwrap(),
        links
    );
    assert!(!dir.path().join("absent.wav").exists());
}

#[test]
fn track_versions_only_frozen_placements_have_frozen_resource_references() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("project.velto");
    let text = SONG
        .replace(
            "  clip lead 1:1 p",
            r#"  track_version main active "Main"
  track_version b inactive "B"
  media_clip print 1:1 wave 0 1
  frozen_clip lead 1:1 p"#,
        )
        .replace("uid origin:last", "uid origin:last version b")
        .replace("finish", "media wave \"absent.wav\" 1\nfinish");
    fs::write(&path, text).unwrap();
    let s = passive(path);
    let references = |id: &str| {
        let result = s
            .list_resources(Some(json!({"id": id})), None, None)
            .unwrap();
        let row = &result["resources"][0];
        assert_eq!(row["unused"], false);
        row["references"].as_array().unwrap().clone()
    };
    let media = references("media:wave");
    assert_eq!(media.len(), 1);
    assert_eq!(media[0]["instance"], "a:print");
    assert!(media[0].get("frozen").is_none());
    let notes = references("pattern:p");
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0]["instance"], "a:lead");
    assert_eq!(notes[0]["frozen"], true);
    assert_eq!(notes[1]["instance"], "origin:last");
    assert!(notes[1].get("frozen").is_none());
}
