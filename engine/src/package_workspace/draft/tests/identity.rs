//! Synthetic packages only. No media decoding or session startup.
use super::*;
use crate::{format, resource_pool::Pool};
use serde_json::{Value, json};

const ID: &str = "temporary_51";
const FIRST: &str = "pattern riff 1\nnote 1:1 C4 1 id n\nend\n";
const SECOND: &str = "pattern riff 1\nnote 1:1 E4 1 id n\nend\n";

fn owner(id: Option<&str>) -> PathBuf {
    PackagePool::path(id)
}

fn fixture_with_history() -> (TempDir, Workspace, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("input");
    fs::create_dir_all(root.join(".velto-resources")).unwrap();
    fs::create_dir(root.join("Media")).unwrap();
    let source = SOURCE
        .replace("velto 1 id packaged", "velto 1 // keep")
        .replace(
            "end\nfinish",
            &format!("clip c 1:1 riff uid t:c\nend\n{SECOND}finish"),
        );
    let mut pinned = source.clone();
    crate::identity::set(&mut pinned, ID);
    fs::write(root.join(PROJECT), &source).unwrap();
    let mut versions = Vec::new();
    for block in [FIRST, SECOND] {
        let bytes = block.as_bytes();
        let key = Resource::of(bytes).unwrap();
        let blob = format!(".velto-resources/{:x}.blob", Sha256::digest(bytes));
        fs::write(root.join(blob), bytes).unwrap();
        versions.push(json!({"kind":"pattern","block":key,"beats":4}));
    }
    let archive = json!({
        "format":2,"owner":format!("{:x}", Sha256::digest("file:project.velto")),
        "entries":{"pattern:riff":{"protected":true,"versions":versions}}
    });
    fs::write(root.join(owner(None)), archive.to_string()).unwrap();
    let path = dir.path().join("test.veltopack");
    package::write(&root, &mut fs::File::create_new(&path).unwrap(), "copy").unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    workspace.bind_project_id(ID);
    (dir, workspace, source, pinned)
}

fn transition(w: &Workspace, before: &str, after: &str) {
    let (p, states) = format::parse_document(before, ID).unwrap();
    let (next, target) = format::parse_document(after, ID).unwrap();
    Pool::open(w.project(), &p, before, &states)
        .unwrap()
        .preserve(w.project(), &p, Some((&next, after, &target)), None, || {
            Ok(())
        })
        .unwrap();
    fs::write(w.project(), after).unwrap();
}

fn assert_published(w: &Workspace, pinned: &str, count: usize) {
    assert_eq!(text(w), pinned);
    assert!(!w.root.join(owner(None)).exists());
    assert!(!w.dirty());
    assert!(w.project_id_persisted());
    let archive: Value =
        serde_json::from_slice(&fs::read(w.root.join(owner(Some(ID)))).unwrap()).unwrap();
    let entry = &archive["entries"]["pattern:riff"];
    assert_eq!(entry["protected"], true);
    assert_eq!(entry["versions"].as_array().unwrap().len(), count);
    let (p, states) = format::parse_with_states(pinned).unwrap();
    Pool::open(w.project(), &p, pinned, &states)
        .unwrap()
        .verify_dependencies()
        .unwrap();
}

#[test]
fn pending_owner_survives_keep_undo_redo_restore_and_publication() {
    for sparse in [true, false] {
        let (_dir, mut shared, source, pinned) = fixture_with_history();
        let draft = shared.fork_draft(!sparse).unwrap();
        let digest = draft.base_resource_digest();
        transition(&draft, &source, &pinned);
        let entries = draft.draft_entries().unwrap();
        assert_eq!(entries.keys().collect::<Vec<_>>(), vec![&owner(Some(ID))]);
        let (project, states) = format::parse_document(&pinned, ID).unwrap();
        assert!(
            Pool::open(draft.project(), &project, &pinned, &states)
                .unwrap()
                .text_history_only(draft.base_manifest(), &entries)
        );
        transition(&draft, &pinned, &source);
        let undone = draft.draft_entries().unwrap();
        assert!(!undone.contains_key(&owner(Some(ID))));
        let mut restored = shared.fork_draft(!sparse).unwrap();
        restored.restore_draft(&source, &undone).unwrap();
        transition(&restored, &source, &pinned);
        assert_eq!(restored.draft_entries().unwrap(), entries);
        let mut retained = shared.fork_draft(!sparse).unwrap();
        retained.restore_draft(&pinned, &entries).unwrap();
        assert_eq!(retained.draft_entries().unwrap(), entries);
        transition(&retained, &pinned, &source);
        transition(&retained, &source, &pinned);
        assert_eq!(retained.draft_entries().unwrap(), entries);
        let before = fs::read(&shared.package).unwrap();
        let history = Some(b"opaque history".as_slice());
        let preview = shared
            .preview_publication(&source, &pinned, &entries, history)
            .unwrap();
        assert_eq!(preview.0, before);
        assert_eq!(text(&shared), source);
        assert!(!shared.dirty());
        shared
            .publish_draft(&source, &pinned, &entries, history, &preview.1)
            .unwrap();
        assert_eq!(fs::read(&shared.package).unwrap(), preview.1);
        assert_eq!(shared.saved_history().unwrap().as_deref(), history);
        assert_published(&shared, &pinned, 2);
        assert_eq!(shared.base_resource_digest(), digest);
        let path = shared.package.clone();
        drop(shared);
        assert_published(&Workspace::open(&path).unwrap(), &pinned, 2);
    }
}

#[test]
fn first_save_rekeys_the_base_or_an_edited_file_pool_without_losing_versions() {
    for edit in [false, true] {
        let (_dir, mut shared, source, pinned) = fixture_with_history();
        let draft = shared.fork_draft(false).unwrap();
        let mut next = pinned;
        if edit {
            let changed = source.replace("E4", "G4");
            transition(&draft, &source, &changed);
            next = next.replace("E4", "G4");
        }
        let delta = draft.draft_entries().unwrap();
        assert_eq!(delta.contains_key(&owner(None)), edit);
        let (_, preview) = shared
            .preview_publication(&source, &next, &delta, None)
            .unwrap();
        shared
            .publish_draft(&source, &next, &delta, None, &preview)
            .unwrap();
        assert_eq!(fs::read(&shared.package).unwrap(), preview);
        assert_published(&shared, &next, if edit { 3 } else { 2 });
    }
}

#[test]
fn owner_handoff_rebases_an_older_checkout_without_adopting_other_edits() {
    let (_dir, mut shared, source, pinned) = fixture_with_history();
    let mut other = shared.fork_draft(false).unwrap();
    let pending = source.replace("Test", "Private");
    let next = pinned.replace("Test", "Private");
    transition(&other, &source, &pending);
    let old = other.base_resource_digest();
    publish(&mut shared, &source, &pinned, &Entries::new());
    other.refresh_draft_origin(&shared).unwrap();
    other.pin_draft_identity(&pending, &next, ID).unwrap();
    assert_eq!(other.base_resource_digest(), old);
    assert_eq!(other.base_resource_digest(), shared.base_resource_digest());
    assert!(other.can_rebase_resources(&shared));
    assert_eq!(text(&other), next);
    assert_eq!(text(&shared), pinned);
    let entries = other.draft_entries().unwrap();
    for delta in [&entries, &Entries::new()] {
        let changes = crate::resource_pool::rebase_entries(
            other.base_manifest(),
            delta,
            shared.project(),
            &pinned,
            &next,
            ID,
        )
        .unwrap();
        assert!(changes.is_empty());
    }
}

#[test]
fn retained_identity_rebinds_only_the_checked_owner_and_all_versions() {
    let (_dir, mut shared, source, pinned) = fixture_with_history();
    let draft = shared.fork_draft(false).unwrap();
    transition(&draft, &source, &pinned);
    let changed = pinned.replace("E4", "G4");
    transition(&draft, &pinned, &changed);
    let mut entries = draft.draft_entries().unwrap();
    let project = "reopened";
    let mut conflict = entries.clone();
    conflict.insert(owner(Some(project)), b"occupied".to_vec());
    let original = conflict.clone();
    assert!(crate::resource_pool::rebind_draft_pool(&mut conflict, ID, project).is_err());
    assert_eq!(conflict, original);
    crate::resource_pool::rebind_draft_pool(&mut entries, ID, project).unwrap();
    assert!(!entries.contains_key(&owner(Some(ID))));
    let path = shared.package.clone();
    drop(draft);
    drop(shared);
    shared = Workspace::open(&path).unwrap();
    shared.bind_project_id(project);
    let mut checkout = shared.fork_draft(false).unwrap();
    let next = changed.replace(ID, project);
    checkout.restore_draft(&next, &entries).unwrap();
    assert_eq!(checkout.draft_entries().unwrap(), entries);
    let archive: Value = serde_json::from_slice(&entries[&owner(Some(project))]).unwrap();
    assert_eq!(
        archive["entries"]["pattern:riff"]["versions"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn failed_second_manifest_write_restores_the_first_without_clobbering_changes() {
    use std::cell::Cell;
    for interfere in [false, true] {
        let (_dir, shared, source, pinned) = fixture_with_history();
        let draft = shared.fork_draft(true).unwrap();
        let file = draft.root.join(owner(None));
        let pending = draft.root.join(owner(Some(ID)));
        let original = fs::read(&file).unwrap();
        let (p, states) = format::parse_document(&source, ID).unwrap();
        let (next, target) = format::parse_document(&pinned, ID).unwrap();
        let checks = Cell::new(0);
        let result = Pool::open(draft.project(), &p, &source, &states)
            .unwrap()
            .preserve(
                draft.project(),
                &p,
                Some((&next, &pinned, &target)),
                None,
                || {
                    checks.set(checks.get() + 1);
                    if checks.get() == 2 {
                        if interfere {
                            fs::write(&pending, b"concurrent writer")?;
                        }
                        return Err(io::Error::other("Simulated conflict."));
                    }
                    Ok(())
                },
            );
        assert!(result.is_err());
        assert_eq!(fs::read(&file).unwrap(), original);
        assert_eq!(text(&draft), source);
        if interfere {
            assert_eq!(fs::read(&pending).unwrap(), b"concurrent writer");
        } else {
            assert!(!pending.exists());
        }
    }
}

#[test]
fn a_missing_preimage_or_changed_historical_blob_cannot_be_certified() {
    let (_dir, shared, source, pinned) = fixture_with_history();
    let w = shared.fork_draft(false).unwrap();
    transition(&w, &source, &pinned);
    let file = w.root.join(owner(None));
    let old = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    assert!(w.draft_entries().is_err());
    fs::write(&file, old).unwrap();
    let path = w
        .root
        .join(format!(".velto-resources/{:x}.blob", Sha256::digest(FIRST)));
    fs::write(&path, SECOND).unwrap();
    assert!(w.draft_entries().is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), SECOND);
}

#[test]
fn standalone_identity_preview_preserves_dirty_edits_and_checks_the_preimage() {
    for manual in [false, true] {
        let (_dir, mut w, source, pinned) = fixture_with_history();
        let original = fs::read(&w.package).unwrap();
        let after = pinned.replace("Test", "Dirty");
        let before = if manual {
            after.clone()
        } else {
            source.replace("Test", "Dirty")
        };
        transition(&w, &source, &before);
        let old = fs::read(w.root.join(owner(None))).unwrap();
        assert!(w.preview_identity(&before, &after, "wrong").is_err());
        let (base, preview) = w.preview_identity(&before, &after, ID).unwrap();
        assert_eq!(base, original);
        assert_eq!(text(&w), before);
        assert_eq!(fs::read(w.root.join(owner(None))).unwrap(), old);
        assert!(
            w.save_identity_previewed(&before, &after, ID, &base)
                .is_err()
        );
        assert_eq!(text(&w), before);
        assert_eq!(fs::read(w.root.join(owner(None))).unwrap(), old);
        fs::write(w.project(), &source).unwrap();
        assert!(
            w.save_identity_previewed(&before, &after, ID, &preview)
                .is_err()
        );
        assert_eq!(fs::read(&w.package).unwrap(), original);
        fs::write(w.project(), &before).unwrap();
        w.save_identity_previewed(&before, &after, ID, &preview)
            .unwrap();
        assert_eq!(fs::read(&w.package).unwrap(), preview);
        assert_published(&w, &after, 2);
    }
}

#[test]
fn owner_handoff_rolls_back_exact_bytes_and_never_overwrites_late_arrivals() {
    for interfere in [false, true] {
        let (_dir, shared, source, pinned) = fixture_with_history();
        let path = shared.root.join(owner(None));
        let original = fs::read(&path).unwrap();
        let outer = fs::read(&shared.package).unwrap();
        let result: Result<(), String> = shared.install(&pinned, &Entries::new(), |_| {
            assert!(!path.exists());
            assert!(shared.root.join(owner(Some(ID))).is_file());
            if interfere {
                fs::write(&path, b"concurrent writer").unwrap();
            }
            Err("Simulated package replacement failure.".into())
        });
        assert!(result.is_err());
        assert_eq!(text(&shared), source);
        assert!(!shared.root.join(owner(Some(ID))).exists());
        assert_eq!(fs::read(&shared.package).unwrap(), outer);
        let expected = if interfere {
            b"concurrent writer".as_slice()
        } else {
            &original
        };
        assert_eq!(fs::read(&path).unwrap(), expected);
    }
}

#[test]
fn ambiguous_or_damaged_resource_handoffs_are_rejected_without_cleanup() {
    let (_dir, mut shared, source, pinned) = fixture_with_history();
    let w = shared.fork_draft(true).unwrap();
    transition(&w, &source, &pinned);
    let file = w.root.join(owner(None));
    let pending = w.root.join(owner(Some(ID)));
    let base = fs::read(&file).unwrap();
    let valid = fs::read(&pending).unwrap();
    let outer = fs::read(&shared.package).unwrap();
    let plan = w.draft_entries().unwrap();
    let (_, preview) = shared
        .preview_publication(&source, &pinned, &plan, None)
        .unwrap();
    for what in [
        "owner",
        "protection",
        "history",
        "duplicate",
        "format",
        "extra",
    ] {
        let mut index: Value = serde_json::from_slice(&valid).unwrap();
        let item = &mut index["entries"]["pattern:riff"];
        match what {
            "owner" => index["owner"] = "f".repeat(64).into(),
            "protection" => item["protected"] = false.into(),
            "history" => {
                item["versions"].as_array_mut().unwrap().remove(0);
            }
            "duplicate" => {
                let versions = item["versions"].as_array_mut().unwrap();
                versions.push(versions[0].clone());
            }
            "format" => index["format"] = 1.into(),
            _ => index["unexpected"] = true.into(),
        }
        let bad = serde_json::to_vec(&index).unwrap();
        fs::write(&pending, &bad).unwrap();
        assert!(w.draft_entries().is_err(), "{what}");
        assert!(w.verify_resource_owners().is_err(), "{what}");
        assert_eq!(fs::read(&pending).unwrap(), bad);
        assert_eq!(fs::read(&file).unwrap(), base);
        if what != "protection" {
            let delta = Entries::from([(owner(Some(ID)), bad)]);
            assert!(
                shared
                    .preview_publication(&source, &pinned, &delta, None)
                    .is_err(),
                "{what}"
            );
            assert!(
                shared
                    .publish_draft(&source, &pinned, &delta, None, &preview)
                    .is_err(),
                "{what}"
            );
        }
    }
    fs::write(&pending, &valid).unwrap();
    let unexpected = w.root.join(owner(Some("other")));
    fs::write(&unexpected, &valid).unwrap();
    assert!(w.draft_entries().is_err());
    assert_eq!(fs::read(&unexpected).unwrap(), valid);
    assert!(
        shared
            .publish_draft(&source, &pinned.replace(ID, "other"), &plan, None, &preview)
            .is_err()
    );
    assert_eq!(fs::read(&shared.package).unwrap(), outer);
    assert!(!shared.dirty());
}

#[test]
fn interrupted_dual_manifest_before_header_switch_preserves_both_owners() {
    let (_dir, shared, source, pinned) = fixture_with_history();
    let package = shared.package.clone();
    let original = fs::read(&package).unwrap();
    let (old, states) = format::parse_document(&source, ID).unwrap();
    let (next, target) = format::parse_document(&pinned, ID).unwrap();
    Pool::open(shared.project(), &old, &source, &states)
        .unwrap()
        .preserve(
            shared.project(),
            &old,
            Some((&next, &pinned, &target)),
            None,
            || Ok(()),
        )
        .unwrap();
    let before = shared.root.join(owner(None));
    let pending = shared.root.join(owner(Some(ID)));
    let previous = fs::read(&before).unwrap();
    let replacement = fs::read(&pending).unwrap();
    assert_eq!(text(&shared), source);
    drop(shared);
    let direct = Workspace::open(&package).unwrap();
    assert_eq!(text(&direct), source);
    assert!(!direct.root.join(owner(Some(ID))).exists());
    drop(direct);
    let (saved, ticket) = Workspace::open_for_session(&package).unwrap();
    assert!(ticket.unwrap().candidate().is_err());
    assert_eq!(text(&saved), source);
    assert_eq!(fs::read(&before).unwrap(), previous);
    assert_eq!(fs::read(&pending).unwrap(), replacement);
    assert_eq!(fs::read(&package).unwrap(), original);
    drop(saved);
    fs::write(&pending, "foreign manifest").unwrap();
    assert!(Workspace::open_for_session(&package).is_err());
    assert_eq!(fs::read(&before).unwrap(), previous);
    assert_eq!(fs::read(&pending).unwrap(), b"foreign manifest");
}

#[test]
fn interrupted_first_save_after_header_switch_keeps_the_old_index() {
    let (_dir, shared, source, pinned) = fixture_with_history();
    let package = shared.package.clone();
    let original = fs::read(&package).unwrap();
    let root = shared.root.clone();
    transition(&shared, &source, &pinned);
    let previous = fs::read(root.join(owner(None))).unwrap();
    let replacement = fs::read(root.join(owner(Some(ID)))).unwrap();
    drop(shared);
    let direct = Workspace::open(&package).unwrap();
    assert_eq!(text(&direct), source);
    assert_eq!(fs::read_to_string(root.join(PROJECT)).unwrap(), pinned);
    assert_eq!(fs::read(root.join(owner(None))).unwrap(), previous);
    assert_eq!(fs::read(root.join(owner(Some(ID)))).unwrap(), replacement);
    assert_eq!(fs::read(&package).unwrap(), original);
}
