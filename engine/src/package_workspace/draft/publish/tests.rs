//! Temporary packages only. Leave interrupted files in place across reopen.
use super::super::tests::{NEW, SOURCE, fixture, with_media};
use super::*;

#[test]
fn interrupted_member_staging_cannot_block_recovery_or_become_a_draft() {
    let (_dir, shared) = fixture("copy", false);
    let package = shared.package.clone();
    let original = fs::read(&package).unwrap();
    let edit = SOURCE.replace("Test", "Unpublished");
    fs::write(shared.project(), &edit).unwrap();
    let stage = Staging::new(&shared).unwrap();
    let partial = b"incomplete next write";
    let (mut file, _) = stage.write(partial, digest(partial)).unwrap();
    let path = file.path().to_owned();
    assert!(internal(&path));
    assert!(!path.starts_with(shared.root.parent().unwrap()));
    file.disable_cleanup(true);
    drop((file, stage, shared));

    let (saved, recovery) = Workspace::open_for_session(&package).unwrap();
    let recovery = recovery.unwrap();
    assert_eq!(fs::read_to_string(saved.project()).unwrap(), SOURCE);
    assert_eq!(recovery.candidate().unwrap(), (edit, Entries::new()));
    assert_eq!(fs::read(&path).unwrap(), partial);
    assert_eq!(fs::read(&package).unwrap(), original);
}

#[test]
fn an_incomplete_staged_write_cannot_replace_the_working_project() {
    let (_dir, shared) = fixture("copy", false);
    let original = Version::read(shared.project()).unwrap();
    let stage = Staging::new(&shared).unwrap();
    let intended = SOURCE.replace("Test", "Pending");
    let partial = &intended.as_bytes()[..12];
    assert!(
        Change::install(
            &shared,
            &stage,
            &shared.baseline,
            Path::new(PROJECT),
            partial,
            digest(intended.as_bytes()),
        )
        .is_err()
    );
    original.verify(shared.project()).unwrap();
    shared.verify_original().unwrap();
    assert!(!shared.dirty());
}

fn rollback_file(dir: &TempDir) -> PathBuf {
    let mut stages = fs::read_dir(dir.path().canonicalize().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".velto-stage-")
        });
    let stage = stages.next().unwrap();
    assert!(stages.next().is_none());
    let mut files = fs::read_dir(stage).unwrap();
    let path = files.next().unwrap().unwrap().path();
    assert!(files.next().is_none());
    path
}

#[test]
fn failed_replacement_uses_the_reserved_file_and_keeps_it_on_a_conflict() {
    for conflict in [false, true] {
        let (dir, shared) = fixture("copy", false);
        let source = SOURCE.replace("Test", "Candidate");
        let mut reserved = None;
        let result: Result<(), String> = shared.install(&source, &Entries::new(), |_| {
            let path = rollback_file(&dir);
            assert_eq!(fs::read_to_string(&path).unwrap(), SOURCE);
            reserved = Some(path);
            if conflict {
                fs::write(shared.project(), "late edit").unwrap();
            }
            Err("Injected package replacement failure.".into())
        });
        let message = result.unwrap_err();
        assert!(message.contains("Injected package replacement failure"));
        shared.verify_original().unwrap();
        let path = reserved.unwrap();
        if conflict {
            assert!(message.contains(&path.display().to_string()));
            assert_eq!(fs::read_to_string(shared.project()).unwrap(), "late edit");
            assert_eq!(fs::read_to_string(path).unwrap(), SOURCE);
        } else {
            assert!(!path.parent().unwrap().exists());
            assert_eq!(fs::read_to_string(shared.project()).unwrap(), SOURCE);
            assert!(!shared.dirty());
        }
    }
}

#[test]
fn successful_install_does_not_clean_up_a_changed_rollback_file() {
    let (dir, shared) = fixture("copy", false);
    let source = SOURCE.replace("Test", "Candidate");
    shared
        .install(&source, &Entries::new(), |_| {
            fs::write(rollback_file(&dir), b"late edit").unwrap();
            Ok(())
        })
        .unwrap();
    assert_eq!(fs::read(rollback_file(&dir)).unwrap(), b"late edit");
    assert_eq!(fs::read_to_string(shared.project()).unwrap(), source);
    shared.verify_original().unwrap();
}

#[test]
fn corrupted_rollback_bytes_never_overwrite_the_recoverable_checkout() {
    let (dir, shared) = fixture("copy", false);
    let package = shared.package.clone();
    let source = with_media(SOURCE, "new", NEW);
    let entries = Entries::from([(PathBuf::from(NEW), b"inert member".to_vec())]);
    let result: Result<(), String> = shared.install(&source, &entries, |_| {
        fs::write(rollback_file(&dir), b"damaged").unwrap();
        Err("Injected failure.".into())
    });
    assert!(result.unwrap_err().contains("Could not roll back"));
    assert_eq!(fs::read_to_string(shared.project()).unwrap(), source);
    shared.verify_original().unwrap();
    drop(shared);
    let (saved, recovery) = Workspace::open_for_session(&package).unwrap();
    assert_eq!(fs::read_to_string(saved.project()).unwrap(), SOURCE);
    assert_eq!(recovery.unwrap().candidate().unwrap(), (source, entries));
}

#[test]
fn later_title_edit_keeps_the_new_member_and_the_original_preimage() {
    let (dir, shared) = fixture("copy", false);
    let package = shared.package.clone();
    let original = fs::read(&package).unwrap();
    let source = with_media(SOURCE, "new", NEW);
    let later = source.replace("Test", "Concurrent title");
    assert_ne!(later, source);
    let entries = Entries::from([(PathBuf::from(NEW), b"inert member".to_vec())]);
    let result: Result<(), String> = shared.install(&source, &entries, |_| {
        fs::write(shared.project(), &later).unwrap();
        Err("Injected failure after a concurrent edit.".into())
    });
    assert!(result.unwrap_err().contains("Could not roll back"));
    assert_eq!(fs::read(&package).unwrap(), original);
    assert_eq!(fs::read_to_string(shared.project()).unwrap(), later);
    assert_eq!(fs::read_to_string(rollback_file(&dir)).unwrap(), SOURCE);
    assert_eq!(fs::read(shared.root.join(NEW)).unwrap(), b"inert member");
    drop(shared);
    let (saved, recovery) = Workspace::open_for_session(&package).unwrap();
    assert_eq!(fs::read_to_string(saved.project()).unwrap(), SOURCE);
    assert_eq!(recovery.unwrap().candidate().unwrap(), (later, entries));
}

#[test]
fn inaccessible_project_during_rollback_keeps_its_dependencies_and_preimage() {
    let (dir, shared) = fixture("copy", false);
    let source = with_media(SOURCE, "new", NEW);
    let entries = Entries::from([(PathBuf::from(NEW), b"inert member".to_vec())]);
    let moved = dir.path().join("moved.velto");
    let result: Result<(), String> = shared.install(&source, &entries, |_| {
        fs::rename(shared.project(), &moved).unwrap();
        Err("Injected failure.".into())
    });
    assert!(result.unwrap_err().contains("Could not roll back"));
    assert_eq!(fs::read_to_string(moved).unwrap(), source);
    assert_eq!(fs::read_to_string(rollback_file(&dir)).unwrap(), SOURCE);
    assert_eq!(fs::read(shared.root.join(NEW)).unwrap(), b"inert member");
    shared.verify_original().unwrap();
}

fn interrupt_after_member(shared: Workspace, key: &str, bytes: &[u8]) -> (PathBuf, PathBuf) {
    let package = shared.package.clone();
    let path = shared.root.join(key);
    let stage = Staging::new(&shared).unwrap();
    let change = Change::install(
        &shared,
        &stage,
        &shared.baseline,
        Path::new(key),
        bytes,
        digest(bytes),
    )
    .unwrap();
    assert!(change.previous.is_none());
    drop((change, stage, shared));
    (package, path)
}

#[test]
fn interrupted_media_install_only_allows_the_verified_saved_version() {
    for mode in ["copy", "symlink"] {
        let (_dir, shared) = fixture(mode, false);
        let original = fs::read(&shared.package).unwrap();
        let (package, member) = interrupt_after_member(shared, NEW, b"new bytes");
        let home = package.with_added_extension("workspace");
        let direct = Workspace::open(&package).unwrap();
        assert_eq!(fs::read_to_string(direct.project()).unwrap(), SOURCE);
        assert!(!direct.contains_media(NEW));
        assert!(!direct.root.join(NEW).exists());
        assert!(Workspace::open_for_session(&package).is_err());
        drop(direct);
        let (saved, ticket) = Workspace::open_for_session(&package).unwrap();
        let mut ticket = ticket.unwrap();
        assert_eq!(ticket.summary()["can_restore"], false);
        assert!(ticket.candidate().is_err());
        assert_eq!(fs::read_to_string(saved.project()).unwrap(), SOURCE);
        assert!(!saved.root.join(NEW).exists());
        assert_eq!(fs::read(&member).unwrap(), b"new bytes");
        let kept = ticket.preserve().unwrap();
        assert!(!home.exists());
        assert_eq!(
            fs::read(kept.join("files").join(NEW)).unwrap(),
            b"new bytes"
        );
        assert_eq!(fs::read(&package).unwrap(), original);
        drop((saved, ticket));
        assert!(!Workspace::open(&package).unwrap().dirty());
    }
}

#[test]
fn receipts_never_cover_other_files_or_identical_replacements() {
    for change in ["extra", "changed", "replaced", "receipt"] {
        let (dir, shared) = fixture("copy", false);
        let original = fs::read(&shared.package).unwrap();
        let (package, member) = interrupt_after_member(shared, NEW, b"new bytes");
        let (saved, ticket) = Workspace::open_for_session(&package).unwrap();
        let mut ticket = ticket.unwrap();
        let extra = member.with_file_name("unused.wav");
        match change {
            "extra" => fs::write(&extra, b"unknown").unwrap(),
            "changed" => fs::write(&member, b"different").unwrap(),
            "replaced" => {
                let mut file = NamedTempFile::new_in(dir.path()).unwrap();
                file.write_all(b"new bytes").unwrap();
                file.persist(&member).unwrap();
            }
            _ => {
                let journal = fs::read_dir(dir.path())
                    .unwrap()
                    .map(|e| e.unwrap().path())
                    .find(|p| {
                        p.file_name()
                            .unwrap()
                            .to_string_lossy()
                            .starts_with(".velto-install-")
                    })
                    .unwrap();
                let receipt = fs::read_dir(journal)
                    .unwrap()
                    .next()
                    .unwrap()
                    .unwrap()
                    .path();
                fs::write(receipt, [0; 32]).unwrap();
            }
        }
        assert!(ticket.preserve().is_err());
        drop((saved, ticket));
        assert!(Workspace::open(&package).is_err(), "{change}");
        assert!(Workspace::open_for_session(&package).is_err(), "{change}");
        assert_eq!(fs::read(&package).unwrap(), original);
        if change == "extra" {
            assert_eq!(fs::read(extra).unwrap(), b"unknown");
        }
        assert_eq!(
            fs::read(member).unwrap(),
            if change == "changed" {
                b"different"
            } else {
                b"new bytes"
            }
        );
    }
}

#[test]
fn direct_blob_install_survives_interruption_without_becoming_a_draft() {
    use crate::plugin_state::resources::{Resource, Store};
    let (_dir, shared) = fixture("copy", false);
    let package = shared.package.clone();
    let blob = b"inert component";
    let key = Resource::of(blob).unwrap();
    let store = Store::beside(shared.project());
    let prepared = store.prepare(&key, blob).unwrap();
    assert!(!shared.dirty());
    prepared.publish().unwrap();
    drop(shared);
    let (saved, ticket) = Workspace::open_for_session(&package).unwrap();
    assert!(ticket.unwrap().candidate().is_err());
    assert_eq!(store.read(&key).unwrap(), blob);
    assert!(Store::beside(saved.project()).read(&key).is_err());
    assert_eq!(fs::read_to_string(saved.project()).unwrap(), SOURCE);
}

#[test]
fn direct_text_and_generated_member_temps_stay_outside_the_inventory() {
    let (_dir, shared) = fixture("copy", false);
    let home = shared.root.parent().unwrap().to_owned();
    let package = shared.package.clone();
    let mut remnants = Vec::new();
    for path in [shared.project.clone(), shared.root.join(NEW)] {
        let (mut file, guard) = Staging::prepare(&path, b"partial").unwrap();
        assert!(!file.path().starts_with(&home));
        assert!(internal(file.path()));
        assert!(!shared.dirty());
        guard.verify(&path).unwrap();
        file.write_all(b" altered").unwrap();
        assert!(guard.verify(&path).is_err());
        file.disable_cleanup(true);
        remnants.push(file.path().to_owned());
    }
    drop(shared);
    assert!(!home.exists());
    let (saved, ticket) = Workspace::open_for_session(&package).unwrap();
    assert!(ticket.is_none());
    assert_eq!(fs::read_to_string(saved.project()).unwrap(), SOURCE);
    for path in remnants {
        assert_eq!(fs::read(path).unwrap(), b"partial altered");
    }
}

#[test]
fn installed_manifest_can_select_new_media_before_the_text_switches() {
    let (_dir, shared) = fixture("copy", false);
    let package = shared.package.clone();
    let original = fs::read(&package).unwrap();
    let owner = format!("{:x}", Sha256::digest("project:packaged"));
    let key = PathBuf::from(format!(".velto-resources/pool-{owner}.json"));
    let data = serde_json::json!({"format":2,"owner":owner,"entries":{
        "media:incoming":{"protected":false,"versions":[
            {"kind":"media","path":NEW,"attributes":"1"}
        ]}
    }})
    .to_string();
    let stage = Staging::new(&shared).unwrap();
    fs::create_dir(shared.root.join(".velto-resources")).unwrap();
    for (path, bytes) in [
        (Path::new(NEW), b"new media".as_slice()),
        (&key, data.as_bytes()),
    ] {
        Change::install(
            &shared,
            &stage,
            &shared.baseline,
            path,
            bytes,
            digest(bytes),
        )
        .unwrap();
    }
    let mut tmp = tempfile::tempfile_in(package.parent().unwrap()).unwrap();
    let selected = package::write_indexed(&shared.root, &mut tmp, "copy").unwrap();
    assert!(selected.contains_key(Path::new(NEW)));
    let root = shared.root.clone();
    drop((stage, shared));
    let direct = Workspace::open(&package).unwrap();
    assert_eq!(fs::read_to_string(direct.project()).unwrap(), SOURCE);
    assert!(!direct.root.join(NEW).exists());
    assert!(!direct.root.join(&key).exists());
    assert_eq!(fs::read(root.join(NEW)).unwrap(), b"new media");
    assert_eq!(fs::read_to_string(root.join(&key)).unwrap(), data);
    assert_eq!(fs::read(&package).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[test]
fn changed_receipt_permissions_invalidate_the_ticket_without_repair() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let (dir, shared) = fixture("copy", false);
    let (package, member) = interrupt_after_member(shared, NEW, b"new bytes");
    let journal = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(".velto-install-")
        })
        .unwrap();
    let receipt = fs::read_dir(&journal)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    for (item, mode) in [(&journal, 0o700), (&receipt, 0o600)] {
        let (saved, ticket) = Workspace::open_for_session(&package).unwrap();
        let mut ticket = ticket.unwrap();
        fs::set_permissions(item, fs::Permissions::from_mode(mode | 0o040)).unwrap();
        assert!(ticket.preserve().is_err());
        drop((saved, ticket));
        assert!(Workspace::open(&package).is_err());
        assert!(Workspace::open_for_session(&package).is_err());
        assert_eq!(item.metadata().unwrap().mode() & 0o777, mode | 0o040);
        assert_eq!(fs::read(&member).unwrap(), b"new bytes");
        fs::set_permissions(item, fs::Permissions::from_mode(mode)).unwrap();
    }
}
