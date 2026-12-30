//! Exercise identity changes with a file-owned resource pool already in the package.
use super::*;
use crate::{format, package, resource_pool::Pool};
use sha2::{Digest, Sha256};

const LEAD: &str = "pattern:lead";

fn package_with_history() -> (TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap().join("Duet.veltopack");
    let stage = tempfile::Builder::new()
        .suffix(".veltopack.workspace")
        .tempdir_in(root.path())
        .unwrap();
    let file = stage.path().join("project.velto");
    // Saving through Session here would already pin the ID under test. Archive
    // both versions before packing so the old manifest is a baseline member.
    let previous = SOURCE.replace("C4 1 80", "C4 1 48");
    let (old, states) = format::parse_document(&previous, "seed").unwrap();
    let (current, next) = format::parse_document(SOURCE, "seed").unwrap();
    fs::write(&file, &previous).unwrap();
    Pool::open(&file, &old, &previous, &states)
        .unwrap()
        .preserve(
            &file,
            &old,
            Some((&current, SOURCE, &next)),
            None,
            || Ok(()),
        )
        .unwrap();
    fs::write(&file, SOURCE).unwrap();
    Pool::open(&file, &current, SOURCE, &next)
        .unwrap()
        .protect(LEAD, true, || Ok(()))
        .unwrap();
    let mut output = fs::File::create_new(&path).unwrap();
    package::write(stage.path(), &mut output, "copy").unwrap();
    (root, path)
}

#[track_caller]
fn desktop(s: &mut Session, body: Value) -> Value {
    let mut reply = s.socket_reply(0, "gui", Some(42), body);
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].take()
}

fn open_shared(path: &Path) -> Session {
    let mut s = open(path, "session");
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
    s.poll_editor_bindings();
    let actor = bind_in(&mut s, OWNER, "Producer", None, Some("shared"));
    desktop(
        &mut s,
        json!({"op":"set_participant","actor_id":actor["actor_id"],"role":"owner"}),
    );
    let snapshot = ok(&mut s, OWNER, json!({"op":"get"}));
    assert_eq!(snapshot["draft"]["workspace"], "shared");
    s
}

#[track_caller]
fn lead_versions(s: &Session) -> Vec<Value> {
    let pool = s.resource_pool().unwrap();
    pool.verify_dependencies().unwrap();
    let lead = pool.rows().find(|row| row["id"] == LEAD).unwrap();
    assert_eq!(lead["protected"], true);
    let versions = lead["versions"].as_array().unwrap();
    assert!(versions.len() >= 2);
    versions.clone()
}

#[track_caller]
fn assert_pinned(snapshot: &Value, id: &str) {
    let doc = &snapshot["document"];
    assert_eq!(doc["project"]["id"], id);
    assert_eq!(doc["project"]["id_persisted"], true);
    assert_eq!(
        doc["source"].as_str().unwrap().lines().next().unwrap(),
        format!("velto 1 id {id}")
    );
}

fn persist(s: &mut Session) {
    ok(s, OWNER, json!({"op":"persist_project_id","revision":null}));
    assert!(s.project().unwrap().id_persisted);
}

fn soften_lead(s: &mut Session) {
    ok(
        s,
        OWNER,
        json!({"op":"replace","revision":null,"from":"C4 1 80","to":"C4 1 65"}),
    );
}

fn undo_id(s: &mut Session) -> u64 {
    view(s, OWNER, true)["status"]["undo_id"].as_u64().unwrap()
}

#[track_caller]
fn assert_pending_unchanged(s: &mut Session, before: &Value) {
    let after = view(s, OWNER, true);
    assert_eq!(after["revision"], before["revision"]);
    assert_eq!(after["document"], before["document"]);
    for key in ["undo_id", "redo_id"] {
        assert_eq!(after["status"][key], before["status"][key]);
    }
}

#[test]
fn keeping_a_manual_identity_before_or_after_undo_preserves_the_pool_across_reopen() {
    for undo in [false, true] {
        let (_root, path) = package_with_history();
        let bytes = fs::read(&path).unwrap();
        let mut s = open_shared(&path);
        let original = s.project().unwrap().id.clone();
        assert!(!s.project().unwrap().id_persisted);
        let versions = lead_versions(&s);
        gain(&mut s, OWNER, "keys", -12);
        let mix = undo_id(&mut s);
        persist(&mut s);
        if undo {
            history_step(&mut s, OWNER, "undo");
        }
        // A missing baseline member used to block keep after persist. Undo
        // instead left an unexpected project-owned manifest in the tree.
        ok(&mut s, OWNER, json!({"op":"keep_draft","revision":null}));
        assert_eq!(s.package_error, None);
        drop(s);
        assert_eq!(fs::read(&path).unwrap(), bytes);

        let mut s = open_shared(&path);
        let restored = view(&mut s, OWNER, true);
        let id = s.project().unwrap().id.clone();
        assert_ne!(id, original);
        assert_eq!(restored["document"]["project"]["id_persisted"], !undo);
        assert_mix(&restored, -12., -9.);
        assert_eq!(lead_versions(&s), versions);
        let saved = save(&mut s, OWNER);
        assert_pinned(&saved, &id);
        assert_eq!(saved["status"]["undo_id"], mix);
        assert!(saved["status"]["redo_id"].is_null());
        assert_eq!(history_step(&mut s, OWNER, "undo"), mix);
        let reverted = view(&mut s, OWNER, true);
        assert_pinned(&reverted, &id);
        assert_mix(&reverted, -8., -9.);
        assert_eq!(history_step(&mut s, OWNER, "redo"), mix);
        assert_eq!(lead_versions(&s), versions);
    }
}

#[test]
fn saving_a_new_pattern_version_after_manual_persist_retains_the_earlier_edits() {
    let (_root, path) = package_with_history();
    let mut s = open_shared(&path);
    let id = s.project().unwrap().id.clone();
    let original = lead_versions(&s);
    gain(&mut s, OWNER, "keys", -12);
    let mix = undo_id(&mut s);
    persist(&mut s);
    soften_lead(&mut s);
    let note = undo_id(&mut s);
    let versions = lead_versions(&s);
    assert_eq!(versions.len(), 3);
    assert_eq!(&versions[..2], original.as_slice());
    assert_pinned(&save(&mut s, OWNER), &id);
    assert_eq!(lead_versions(&s), versions);
    assert_eq!(history_step(&mut s, OWNER, "undo"), note);
    assert_eq!(history_step(&mut s, OWNER, "undo"), mix);
    let reverted = save(&mut s, OWNER);
    assert_pinned(&reverted, &id);
    assert_mix(&reverted, -8., -9.);
    drop(s);

    let mut s = open_shared(&path);
    assert_eq!(history_step(&mut s, OWNER, "redo"), mix);
    assert_eq!(history_step(&mut s, OWNER, "redo"), note);
    assert_pinned(&view(&mut s, OWNER, true), &id);
    assert!(s.doc.source.contains("C4 1 65"));
    assert_eq!(lead_versions(&s), versions);
}

#[test]
fn saving_a_clean_shared_package_pins_once_without_creating_an_undo_step() {
    let (_root, path) = package_with_history();
    let mut s = open_shared(&path);
    let before = view(&mut s, OWNER, false);
    let id = s.project().unwrap().id.clone();
    let versions = lead_versions(&s);
    let saved = save(&mut s, OWNER);
    assert_ne!(saved["revision"], before["revision"]);
    assert_pinned(&saved, &id);
    assert!(saved["status"]["undo_id"].is_null());
    assert!(saved["status"]["redo_id"].is_null());
    assert_eq!(lead_versions(&s), versions);
    let bytes = fs::read(&path).unwrap();
    let repeated = save(&mut s, OWNER);
    assert_eq!(repeated["revision"], saved["revision"]);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn first_shared_save_checks_the_grant_and_keeps_both_sides_of_history() {
    let (_root, path) = package_with_history();
    let bytes = fs::read(&path).unwrap();
    let mut s = open_shared(&path);
    let id = s.project().unwrap().id.clone();
    let editor = bind_in(&mut s, EDITOR, "Arranger", None, Some("shared"));
    grant(&mut s, &editor, "editor", &[]);
    gain(&mut s, OWNER, "keys", -12);
    gain(&mut s, EDITOR, "bass", -4);
    let bass = undo_id(&mut s);
    gain(&mut s, OWNER, "keys", -3);
    let keys = history_step(&mut s, OWNER, "undo");
    let pending = view(&mut s, EDITOR, true);
    assert_eq!(pending["draft"]["can_save"], false);
    let publish = json!({"op":"save_package","revision":pending["revision"]});
    fails(&mut s, EDITOR, publish.clone(), "denied");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(!s.project().unwrap().id_persisted);

    grant_editor_save(&mut s, &editor, &[]);
    assert_eq!(ok(&mut s, EDITOR, publish)["saved"], true);
    let saved = view(&mut s, OWNER, false);
    assert_pinned(&saved, &id);
    assert_mix(&saved, -12., -4.);
    assert_published(&path, &saved);
    assert_ne!(saved["revision"], pending["revision"]);
    assert_eq!(saved["status"]["undo_id"], bass);
    assert_eq!(saved["status"]["redo_id"], keys);
    drop(s);

    let mut s = open_shared(&path);
    let disk = fs::read(&path).unwrap();
    assert_eq!(history_step(&mut s, OWNER, "redo"), keys);
    let redone = view(&mut s, OWNER, true);
    assert_pinned(&redone, &id);
    assert_mix(&redone, -3., -4.);
    assert_eq!(history_step(&mut s, OWNER, "undo"), keys);
    assert_eq!(history_step(&mut s, OWNER, "undo"), bass);
    let changed = view(&mut s, OWNER, true);
    assert_pinned(&changed, &id);
    assert_mix(&changed, -12., -9.);
    assert_eq!(fs::read(&path).unwrap(), disk);
    assert_pinned(&save(&mut s, OWNER), &id);
    assert_eq!(history_step(&mut s, OWNER, "redo"), bass);
    assert_eq!(history_step(&mut s, OWNER, "redo"), keys);
    assert_mix(&view(&mut s, OWNER, true), -3., -4.);
}

#[test]
fn first_independent_save_leaves_the_shared_draft_mergeable_after_reopen() {
    let (_root, path) = package_with_history();
    let mut s = open_shared(&path);
    let id = s.project().unwrap().id.clone();
    let versions = lead_versions(&s);
    let editor = bind(&mut s, EDITOR, "Arranger", None);
    grant_editor_save(&mut s, &editor, &["bass"]);
    gain(&mut s, OWNER, "keys", -12);
    let step = undo_id(&mut s);
    ok(&mut s, OWNER, json!({"op":"keep_draft","revision":null}));

    // Pinning the header is part of saving, even for a track-scoped editor
    // without file access. The other workspace still owns its pending edit.
    gain(&mut s, EDITOR, "bass", -4);
    let first = save(&mut s, EDITOR);
    assert_pinned(&first, &id);
    assert_mix(&first, -8., -4.);
    drop(s);

    let mut s = open_shared(&path);
    let pending = view(&mut s, OWNER, true);
    assert_eq!(pending["draft"]["behind"], true);
    assert_eq!(pending["draft"]["can_save"], true);
    assert_mix(&pending, -12., -9.);
    let merged = save(&mut s, OWNER);
    assert_pinned(&merged, &id);
    assert_mix(&merged, -12., -4.);
    assert_eq!(lead_versions(&s), versions);
    assert_eq!(history_step(&mut s, OWNER, "undo"), step);
    let reverted = view(&mut s, OWNER, true);
    assert_pinned(&reverted, &id);
    assert_mix(&reverted, -8., -4.);
}

#[test]
fn direct_first_save_rechecks_the_original_before_pinning_even_a_clean_package() {
    for edited in [false, true] {
        let (_root, path) = package_with_history();
        let lease = ProjectLock::acquire(&path).unwrap();
        let workspace = Workspace::open(&path).unwrap();
        let mut s = Session::open(workspace.project().to_owned(), path.with_extension("json"));
        s.attach_project(path.clone(), lease, Some(workspace), None, 0);
        let id = s.project().unwrap().id.clone();
        let versions = lead_versions(&s);
        if edited {
            gain(&mut s, OWNER, "keys", -12);
            gain(&mut s, OWNER, "bass", -4);
            history_step(&mut s, OWNER, "undo");
        }
        let revision = s.doc.revision;
        let before = s.doc.source.clone();
        let undo = s.undo.clone();
        let redo = s.redo.clone();
        let bytes = fs::read(&path).unwrap();
        let original = path.with_file_name("Original.veltopack");
        fs::rename(&path, &original).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert_eq!(s.save_package(revision).unwrap_err().0, "conflict");
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(s.doc.revision, revision);
        assert_eq!(s.doc.source, before);
        assert_eq!(fs::read_to_string(&s.path).unwrap(), before);
        assert_eq!(s.undo, undo);
        assert_eq!(s.redo, redo);
        assert!(!s.project().unwrap().id_persisted);
        assert_eq!(lead_versions(&s), versions);

        fs::rename(&path, path.with_file_name("Replacement.veltopack")).unwrap();
        fs::rename(original, &path).unwrap();
        let saved = s.save_package(revision).unwrap();
        assert_eq!(saved["revision"], revision + 1);
        let current = ok(&mut s, OWNER, json!({"op":"get"}));
        assert_pinned(&current, &id);
        assert_published(&path, &current);
        assert_eq!(lead_versions(&s), versions);
        assert!(!s.shared_workspace().unwrap().dirty());
        let saved_bytes = fs::read(&path).unwrap();
        let repeated = s.save_package(s.doc.revision).unwrap();
        assert_eq!(repeated["revision"], saved["revision"]);
        assert!(repeated["commit"].is_null());
        let current_revision = s.doc.revision;
        let unpin = s
            .execute(
                serde_json::from_value(
                    json!({"op":"apply","revision":current_revision,"source":before}),
                )
                .unwrap(),
            )
            .unwrap_err();
        assert_eq!(unpin.0, "invalid");
        assert!(unpin.1.contains("saved project ID"), "{unpin:?}");
        assert_eq!(s.doc.revision, current_revision);
        assert_eq!(fs::read(&path).unwrap(), saved_bytes);
        if edited {
            assert_eq!(history_step(&mut s, OWNER, "undo"), undo[0].id);
            assert_eq!(history_step(&mut s, OWNER, "redo"), undo[0].id);
            assert_eq!(history_step(&mut s, OWNER, "redo"), redo[0].id);
            assert_pinned(&ok(&mut s, OWNER, json!({"op":"get"})), &id);
        }
    }
}

#[test]
fn an_unknown_pool_or_corrupt_retained_blob_blocks_keep_and_save_until_repaired() {
    let (_root, path) = package_with_history();
    let bytes = fs::read(&path).unwrap();
    let mut s = open_shared(&path);
    let id = s.project().unwrap().id.clone();
    let versions = lead_versions(&s);
    gain(&mut s, OWNER, "keys", -12);
    persist(&mut s);
    history_step(&mut s, OWNER, "undo");
    let pending = view(&mut s, OWNER, true);
    let directory = s.path.with_file_name(".velto-resources");
    let owner = format!("{:x}", Sha256::digest("file:project.velto"));
    let manifest = directory.join(format!("pool-{owner}.json"));
    let mut other: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    // Even an internally consistent manifest with identical entries cannot
    // participate in the handoff if its owner is a different project.
    let foreign = format!("{:x}", Sha256::digest("project:unrelated"));
    other["owner"] = json!(foreign);
    let extra = directory.join(format!("pool-{foreign}.json"));
    let blob = fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|p| {
            p.extension().is_some_and(|ext| ext == "blob")
                && fs::read_to_string(p).unwrap().contains("C4 1 48")
        })
        .unwrap();
    let original = fs::read(&blob).unwrap();
    let mut corrupt = original.clone();
    corrupt[0] ^= 1;
    for (member, data) in [
        (&extra, serde_json::to_vec(&other).unwrap()),
        (&blob, corrupt),
    ] {
        fs::write(member, &data).unwrap();
        for op in ["keep_draft", "save_package"] {
            fails(
                &mut s,
                OWNER,
                json!({"op":op,"revision":pending["revision"]}),
                "conflict",
            );
            assert_eq!(fs::read(member).unwrap(), data);
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert_pending_unchanged(&mut s, &pending);
        }
        if member == &extra {
            fs::rename(member, path.with_file_name("Foreign.json")).unwrap();
        } else {
            fs::write(member, &original).unwrap();
        }
    }
    ok(&mut s, OWNER, json!({"op":"keep_draft","revision":null}));
    assert_pinned(&save(&mut s, OWNER), &id);
    assert_eq!(lead_versions(&s), versions);
}

#[test]
fn a_copy_after_identity_undo_opens_with_the_pending_pattern_and_empty_history() {
    let (_root, path) = package_with_history();
    let bytes = fs::read(&path).unwrap();
    let mut s = open_shared(&path);
    soften_lead(&mut s);
    persist(&mut s);
    history_step(&mut s, OWNER, "undo");
    let before = view(&mut s, OWNER, true);
    let versions = lead_versions(&s);
    assert_eq!(versions.len(), 3);
    let target = path.with_file_name("Copy.veltopack");
    let mut copy =
        json!({"op":"pack_project","revision":before["revision"],"path":"Copy.veltopack"});
    fails(&mut s, OWNER, copy.clone(), "denied");
    let preview = desktop(&mut s, copy.clone());
    assert_eq!(preview["created"], false);
    assert!(!target.exists());
    copy["preview_id"] = preview["preview_id"].clone();
    let packed = desktop(&mut s, copy);
    assert_eq!(packed["created"], true);
    let id = packed["project_id"].as_str().unwrap();
    assert_ne!(before["document"]["project"]["id"], id);
    let mut b = open_shared(&target);
    let fresh = view(&mut b, OWNER, false);
    assert_pinned(&fresh, id);
    let mut expected = SOURCE.replace("C4 1 80", "C4 1 65");
    identity::set(&mut expected, id);
    assert_eq!(fresh["document"]["source"], expected);
    assert_eq!(lead_versions(&b), versions);
    assert!(fresh["status"]["undo_id"].is_null());
    assert!(fresh["status"]["redo_id"].is_null());
    gain(&mut b, OWNER, "bass", -4);
    assert_pinned(&save(&mut b, OWNER), id);

    assert_pending_unchanged(&mut s, &before);
    assert_eq!(lead_versions(&s), versions);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}
