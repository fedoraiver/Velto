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
