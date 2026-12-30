//! Identity across reads, edits, failed saves and changes of file.
use super::*;
use std::fs;

const LEGACY: &str = "// velto 1 id example\r\n \t\r\n  velto\t1// header\r\n\
title \"My // project\"\ntempo 120\r\nmeter 4/4\r\nbars 8\r\n\
track a \"A\"\r\n  clip c 1:1 riff repeat 2 uid origin:one\r\nend\r\n\
track b \"B\"\r\n  clip c 4:1 riff\r\nend\r\n\
pattern riff 1\r\n  note 1:1 C4 1 id lead // event\r\nend\r\nfinish";

fn fixture(source: &str) -> (tempfile::TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("song.velto");
    fs::write(&path, source).unwrap();
    let s = Session::open(path, dir.path().join("settings.json"));
    (dir, s)
}

fn context(s: &mut Session) -> Value {
    s.execute(Command::GetContext {
        fields: Some(vec!["project".into()]),
        window: None,
        selection: None,
    })
    .unwrap()["project"]
        .take()
}

fn pack_copy(revision: u64, preview_id: Option<String>) -> Command {
    Command::PackProject {
        revision,
        path: "copy.veltopack".into(),
        preview_id,
        media_mode: None,
    }
}

#[test]
fn legacy_reads_and_external_reloads_never_migrate_the_file() {
    let (dir, mut s) = fixture(LEGACY);
    let p = context(&mut s);
    assert_eq!(p["id_persisted"], false);
    assert_ne!(p["id"], s.doc.file);
    assert_eq!(
        s.execute(Command::Get {}).unwrap()["document"]["project"]["id"],
        p["id"]
    );
    assert_eq!(fs::read_to_string(&s.path).unwrap(), LEGACY);
    // Only the original project and the independent settings file exist.
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    assert!(s.undo.is_empty());

    let changed = LEGACY.replace("120", "135");
    fs::write(&s.path, &changed).unwrap();
    s.external(s.read());
    assert_eq!(context(&mut s)["id"], p["id"]);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), changed);
    let path = s.path.clone();
    drop(s);
    let mut reopened = Session::open(path, dir.path().join("settings.json"));
    assert_ne!(context(&mut reopened)["id"], p["id"]);
    assert_eq!(fs::read_to_string(&reopened.path).unwrap(), changed);
}

#[test]
fn persistence_is_one_local_edit_and_survives_a_move_and_restart() {
    let (dir, mut s) = fixture(LEGACY);
    let id = s.project().unwrap().id.clone();
    let tracks = json!(s.project().unwrap().tracks);
    let selection = (s.state.track.clone(), s.state.clip.clone());
    let revision = s.doc.revision;
    let expected = LEGACY.replace("1// header", &format!("1 id {id}// header"));
    let r = s.execute(Command::PersistProjectId { revision }).unwrap();
    assert_eq!(r["revision"], revision + 1);
    assert!(r["change_id"].is_number());
    assert_eq!(context(&mut s)["id_persisted"], true);
    assert_eq!(json!(s.project().unwrap().tracks), tracks);
    assert_eq!((s.state.track.clone(), s.state.clip.clone()), selection);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), expected);
    assert_eq!(
        s.execute(Command::PersistProjectId { revision })
            .unwrap_err()
            .0,
        "conflict"
    );
    let again = s
        .execute(Command::PersistProjectId {
            revision: revision + 1,
        })
        .unwrap();
    assert!(again.get("change_id").is_none());
    assert_eq!(s.undo.len(), 1);
    s.execute(Command::Undo {
        transaction_id: None,
        revision: revision + 1,
    })
    .unwrap();
    assert_eq!(fs::read_to_string(&s.path).unwrap(), LEGACY);
    assert_eq!(s.project().unwrap().id, id);
    assert!(!s.project().unwrap().id_persisted);
    s.execute(Command::Redo {
        transaction_id: None,
        revision: s.doc.revision,
    })
    .unwrap();
    let path = s.path.clone();
    drop(s);
    let moved = dir.path().join("renamed.velto");
    fs::rename(path, &moved).unwrap();
    let mut reopened = Session::open(moved, dir.path().join("settings.json"));
    assert_eq!(context(&mut reopened)["id"], id);
    assert_eq!(reopened.doc.source, expected);
}

#[test]
fn preview_and_commit_preserve_selection_and_distinguish_source_and_occurrences() {
    let (_dir, mut s) = fixture(LEGACY);
    let id = s.project().unwrap().id.clone();
    let revision = s.doc.revision;
    let first = &s.project().unwrap().tracks[0].clips[0];
    let note = first.notes[1].clone();
    let other = s.project().unwrap().tracks[1].clips[0].notes[0].clone();
    assert_eq!(other.source_id, note.source_id);
    assert_ne!(other.id, note.id);
    let persist = json!({"op":"persist_project_id"});
    let update = |key: &str| {
        json!({"op":"edit_note","action":"update","track":"a",
        "clip":"origin:one","note_id":key,"velocity":88})
    };
    for wrong in [&other.id, &note.source_id] {
        assert!(
            s.transaction(revision, vec![persist.clone(), update(wrong)], false)
                .is_err()
        );
    }
    let tempo = json!({"op":"set_tempo","tempo":118});
    let edits = vec![tempo, persist.clone(), update(&note.id), persist];
    let preview = s.transaction(revision, edits.clone(), true).unwrap();
    assert_eq!(preview["project"]["id"], id);
    assert_eq!(preview["project"]["id_persisted"], true);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), LEGACY);
    assert!(s.undo.is_empty());
    s.transaction(revision, edits, false).unwrap();
    assert_eq!(preview["source"], s.doc.source);
    let p = s.project().unwrap();
    assert_eq!(p.id, id);
    let changed = &p.tracks[0].clips[0].notes[1];
    assert_eq!(changed.id, note.id);
    assert_ne!(changed.source_id, note.source_id);
    assert_eq!(p.tracks[1].clips[0].notes[0], other);
    assert_eq!(s.state.clip.as_deref(), Some("c"));
    s.execute(Command::Undo {
        transaction_id: None,
        revision: s.doc.revision,
    })
    .unwrap();
    assert_eq!(s.doc.source, LEGACY);
    assert!(s.undo.is_empty());
}

#[test]
fn invalid_headers_and_external_races_reject_even_no_op_writes() {
    let original = LEGACY.replace("1// header", "1 id\tcustom-ID // header");
    let (dir, mut s) = fixture(&original);
    for option in [
        "id",
        "id 4bad",
        "id some/path",
        "id a id b",
        "uid x",
        &format!("id {}", "x".repeat(129)),
    ] {
        let invalid = LEGACY.replace("1// header", &format!("1 {option}// header"));
        assert!(format::parse(&invalid).unwrap_err().starts_with("Line 3:"));
    }
    s.execute(Command::SetTempo {
        revision: s.doc.revision,
        tempo: 133.,
    })
    .unwrap();
    s.execute(Command::Undo {
        transaction_id: None,
        revision: s.doc.revision,
    })
    .unwrap();
    let revision = s.doc.revision;
    let unchanged = s.execute(Command::PersistProjectId { revision }).unwrap();
    assert_eq!(unchanged["revision"], revision);
    assert_eq!(unchanged["status"]["can_redo"], true);
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    let plan = s.execute(pack_copy(revision, None)).unwrap();
    let token = plan["preview_id"].as_str().unwrap().to_owned();
    fs::write(&s.path, "broken").unwrap();
    for command in [
        Command::PersistProjectId { revision },
        pack_copy(revision, None),
        pack_copy(revision, Some(token)),
    ] {
        assert_eq!(s.execute(command).unwrap_err().0, "conflict");
    }
    assert!(!dir.path().join("copy.veltopack").exists());
    s.external(s.read());
    assert_eq!(context(&mut s)["id"], "custom-ID");
    let revision = s.doc.revision;
    assert_eq!(
        s.execute(Command::PersistProjectId { revision })
            .unwrap_err()
            .0,
        "invalid"
    );
    assert_eq!(
        s.execute(pack_copy(revision, None)).unwrap_err().0,
        "invalid"
    );
    assert!(!dir.path().join("copy.veltopack").exists());
    assert_eq!(fs::read_to_string(&s.path).unwrap(), "broken");
    assert!(s.undo.is_empty());
}

#[test]
fn copying_replaces_only_the_id_token_and_leaves_the_active_document_alone() {
    let original = LEGACY.replace("1// header", "1  id\tcustom-ID \t// custom-ID");
    let (dir, mut s) = fixture(&original);
    let revision = s.doc.revision;
    let path = dir.path().join("copy.veltopack");
    let plan = s.execute(pack_copy(revision, None)).unwrap();
    assert_eq!(plan["created"], false);
    assert!(!path.exists());
    let token = plan["preview_id"].as_str().unwrap().to_owned();
    let result = s.execute(pack_copy(revision, Some(token))).unwrap();
    assert_eq!(result["created"], true);
    let workspace = tempfile::tempdir().unwrap();
    crate::package::unpack(&path, workspace.path()).unwrap();
    let text = fs::read_to_string(workspace.path().join(collect::PROJECT)).unwrap();
    let copy = format::parse(&text).unwrap();
    assert_eq!(copy.id, result["project_id"]);
    assert!(copy.id_persisted);
    assert_ne!(copy.id, "custom-ID");
    assert_eq!(text, original.replacen("custom-ID", &copy.id, 1));
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.project().unwrap().id, "custom-ID");
    assert_eq!(fs::read_to_string(&s.path).unwrap(), original);
    assert!(s.undo.is_empty());
}
