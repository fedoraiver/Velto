//! Only temporary packages, plain text and opaque marker bytes.
use super::*;
use crate::plugin_state::resources::Resource;
use sha2::{Digest, Sha256};

const SAVED: &str = "velto 1 id legacy\ntitle \"Saved\"\ntempo 120\nmeter 4/4\nbars 4\ntrack t \"T\"\nend\nfinish\n";
const EDIT: &str = "velto 1 id legacy\ntitle \"Private\"\ntempo 136\nmeter 4/4\nbars 4\ntrack t \"T\"\nend\nfinish\n";

fn package_file(text: &str, mode: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join(PROJECT), text).unwrap();
    if mode == "symlink" {
        fs::write(root.join(package::LINKS), br#"{"version":1,"files":[]}"#).unwrap();
    }
    let path = root.join("test.veltopack");
    let mut output = File::create_new(&path).unwrap();
    package::write(&root, &mut output, mode).unwrap();
    (dir, path)
}

fn interrupt(path: &Path, text: &str) -> PathBuf {
    let (workspace, ticket) = Workspace::open_for_session(path).unwrap();
    assert!(ticket.is_none());
    let project = workspace.project().to_owned();
    fs::write(&project, text).unwrap();
    drop(workspace);
    project
}

fn inspect(path: &Path) -> (Workspace, Recovery) {
    let (saved, recovery) = Workspace::open_for_session(path).unwrap();
    assert!(!saved.dirty());
    (saved, recovery.unwrap())
}

#[test]
fn clean_open_and_cancel_leave_legacy_edits_private_and_locked() {
    let (_dir, path) = package_file(SAVED, "copy");
    let original = fs::read(&path).unwrap();
    let old = interrupt(&path, EDIT);
    let home = path.with_added_extension("workspace");
    let marker = fs::read(home.join("owner")).unwrap();
    assert!(Workspace::open(&path).is_err());
    let (saved, recovery) = inspect(&path);
    let temp = saved.root.parent().unwrap().to_owned();
    assert!(internal(&temp));
    assert_ne!(temp, home);
    assert_eq!(fs::read_to_string(saved.project()).unwrap(), SAVED);
    assert!(ProjectLock::acquire(&old).is_err());
    assert!(ProjectLock::acquire(saved.project()).is_err());
    assert!(Lease::acquire(&home, &path, false).is_err());
    assert!(Workspace::open_for_session(&path).is_err());
    let summary = recovery.summary();
    let ticket = summary["id"].as_str().unwrap();
    assert_eq!(ticket.len(), 32);
    assert_eq!(summary["can_restore"], true);
    assert_eq!(summary["can_save_copy"], true);
    assert_eq!(summary["base_verified"], false);
    assert!(!summary.to_string().contains("Private"));
    assert!(!summary.to_string().contains("test.veltopack"));
    assert_eq!(
        recovery.candidate().unwrap(),
        (EDIT.to_owned(), Members::new())
    );
    drop((recovery, saved));
    assert!(!temp.exists());
    assert_eq!(fs::read(home.join("owner")).unwrap(), marker);
    assert_eq!(fs::read_to_string(old).unwrap(), EDIT);
    assert_eq!(fs::read(&path).unwrap(), original);
    let (_saved, fresh) = inspect(&path);
    assert_ne!(fresh.summary()["id"], ticket);
}

#[test]
fn preserve_moves_the_complete_home_once_without_publishing() {
    for restored in [false, true] {
        let (_dir, path) = package_file(SAVED, "copy");
        let original = fs::read(&path).unwrap();
        let old = interrupt(&path, EDIT);
        let home = path.with_added_extension("workspace");
        let marker = fs::read(home.join("owner")).unwrap();
        let (saved, mut recovery) = inspect(&path);
        if restored {
            assert_eq!(recovery.candidate().unwrap().0, EDIT);
        }
        let kept = recovery.preserve().unwrap();
        assert!(internal(&kept));
        assert_eq!(kept.parent(), home.parent());
        assert!(!home.exists());
        assert!(!old.exists());
        assert!(recovery.preserve().is_err());
        assert!(recovery.candidate().is_err());
        drop((recovery, saved));
        assert_eq!(fs::read(kept.join("owner")).unwrap(), marker);
        assert_eq!(
            fs::read_to_string(kept.join("files").join(PROJECT)).unwrap(),
            EDIT
        );
        assert_eq!(fs::read(&path).unwrap(), original);
        let (reopened, recovery) = Workspace::open_for_session(&path).unwrap();
        assert!(recovery.is_none());
        assert_eq!(fs::read_to_string(reopened.project()).unwrap(), SAVED);
    }
}

#[test]
fn a_saved_change_before_reopening_is_never_certified_as_the_draft_base() {
    let (_dir, path) = package_file(SAVED, "copy");
    let old = interrupt(&path, &format!("\u{feff}{EDIT}"));
    let updated = SAVED.replace("120", "90");
    let (_other, replacement) = package_file(&updated, "copy");
    fs::copy(&replacement, &path).unwrap();
    let (saved, recovery) = inspect(&path);
    assert_eq!(fs::read_to_string(saved.project()).unwrap(), updated);
    assert_eq!(recovery.summary()["base_verified"], false);
    assert_eq!(recovery.candidate().unwrap().0, EDIT);
    drop((saved, recovery));
    assert_eq!(fs::read_to_string(old).unwrap(), format!("\u{feff}{EDIT}"));
    assert_eq!(fs::read(path).unwrap(), fs::read(replacement).unwrap());
}

#[test]
fn verified_overlay_only_returns_changed_and_new_members() {
    let base = SAVED.replace(
        "track t",
        "media m \"Media/m.wav\" 2\nmedia n \"Media/n.wav\" 2\ntrack t",
    );
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir(root.join("Media")).unwrap();
    fs::write(root.join("Media/m.wav"), b"stored").unwrap();
    fs::write(root.join("Media/n.wav"), b"unchanged").unwrap();
    fs::write(root.join(PROJECT), &base).unwrap();
    let path = root.join("with-media.veltopack");
    package::write(&root, &mut File::create_new(&path).unwrap(), "copy").unwrap();
    let blob = b"inert bytes";
    let name = format!(".velto-resources/{:x}.blob", Sha256::digest(blob));
    let source = base.replace(
        "track t",
        &format!(
            "plugin_state fx missing 1 {}\ntrack t",
            Resource::of(blob).unwrap()
        ),
    );
    let project = interrupt(&path, &source);
    let files = project.parent().unwrap();
    fs::create_dir(files.join(".velto-resources")).unwrap();
    fs::write(files.join(&name), blob).unwrap();
    fs::write(files.join("Media/m.wav"), b"modified").unwrap();
    let (saved, recovery) = inspect(&path);
    let (text, members) = recovery.candidate().unwrap();
    assert_eq!(text, source);
    assert_eq!(
        members,
        Members::from([
            (PathBuf::from(&name), blob.to_vec()),
            (PathBuf::from("Media/m.wav"), b"modified".to_vec()),
        ])
    );
    assert_eq!(fs::read(saved.root.join("Media/m.wav")).unwrap(), b"stored");
    assert!(!saved.root.join(&name).exists());
    drop((recovery, saved));
    fs::write(files.join(&name), b"corrupt").unwrap();
    assert!(Workspace::open_for_session(&path).is_err());
}

#[test]
fn invalid_text_external_paths_and_missing_or_mismatched_ids_cannot_restore() {
    let no_id = EDIT.replace(" id legacy", "");
    for (base, edit) in [
        (SAVED.to_owned(), "invalid".to_owned()),
        (SAVED.to_owned(), EDIT.replace("id legacy", "id different")),
        (SAVED.to_owned(), no_id.clone()),
        (SAVED.replace(" id legacy", ""), no_id),
        (
            SAVED.to_owned(),
            EDIT.replace("track t", "media m \"../outside.wav\" 1\ntrack t"),
        ),
        (
            SAVED.to_owned(),
            EDIT.replace("track t", "media m \"Media/missing.wav\" 1\ntrack t"),
        ),
    ] {
        let (_dir, path) = package_file(&base, "copy");
        let old = interrupt(&path, &edit);
        let (saved, recovery) = inspect(&path);
        assert_eq!(recovery.summary()["can_restore"], false);
        assert!(recovery.candidate().is_err());
        assert_eq!(fs::read_to_string(saved.project()).unwrap(), base);
        assert_eq!(fs::read_to_string(old).unwrap(), edit);
    }
}

#[test]
fn link_descriptors_are_never_restored_or_materialized() {
    let (_dir, path) = package_file(SAVED, "symlink");
    let old = interrupt(&path, EDIT);
    let files = old.parent().unwrap();
    let (saved, recovery) = inspect(&path);
    assert!(recovery.candidate().unwrap().1.is_empty());
    drop((saved, recovery));
    let member = "Media/0001-item.wav";
    let external = path.with_file_name("missing.wav");
    let link = json!({"version":1,"files":[{
        "source":external, "path":member, "bytes":1, "fingerprint":"0".repeat(64)
    }]});
    fs::write(files.join(package::LINKS), link.to_string()).unwrap();
    fs::write(
        &old,
        EDIT.replace("track t", &format!("media m \"{member}\" 1\ntrack t")),
    )
    .unwrap();
    let (saved, recovery) = inspect(&path);
    assert!(!external.exists());
    assert!(files.join(member).symlink_metadata().is_err());
    assert!(saved.root.join(member).symlink_metadata().is_err());
    assert_eq!(recovery.summary()["can_restore"], false);
    assert!(recovery.candidate().is_err());
}

#[test]
fn unknown_entries_unowned_directories_and_aliases_are_never_adopted() {
    let (_dir, path) = package_file(SAVED, "copy");
    let old = interrupt(&path, EDIT);
    let root = old.parent().unwrap();
    let home = path.with_added_extension("workspace");
    let live = Lease::acquire(&home, &path, false).unwrap();
    assert!(Workspace::open_for_session(&path).is_err());
    drop(live);
    for extra in [
        home.join("unowned"),
        root.join("notes.txt"),
        root.join("Media/unused.wav"),
    ] {
        fs::write(&extra, b"private").unwrap();
        assert!(Workspace::open_for_session(&path).is_err());
        assert_eq!(fs::read(&extra).unwrap(), b"private");
        fs::remove_file(extra).unwrap();
    }
    let alias = path.with_file_name("alias");
    fs::hard_link(&old, &alias).unwrap();
    assert!(Workspace::open_for_session(&path).is_err());
    fs::remove_file(alias).unwrap();
    fs::write(home.join("owner"), b"unrelated").unwrap();
    assert!(Workspace::open_for_session(&path).is_err());
    assert_eq!(fs::read_to_string(old).unwrap(), EDIT);
}

#[cfg(any(unix, windows))]
#[test]
fn linked_legacy_source_is_never_followed() {
    let (_dir, path) = package_file(SAVED, "copy");
    let old = interrupt(&path, EDIT);
    let external = path.with_file_name("outside");
    fs::rename(&old, &external).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&external, &old).unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_file(&external, &old) {
        assert!(e.raw_os_error() == Some(1314) || e.kind() == ErrorKind::PermissionDenied);
        return;
    }
    assert!(Workspace::open_for_session(&path).is_err());
    assert!(old.is_symlink());
    assert_eq!(fs::read_to_string(external).unwrap(), EDIT);
}

#[test]
fn stale_tickets_cannot_read_or_move_replaced_files_or_changed_trees() {
    for change in [
        "package",
        "external edit",
        "edit",
        "same bytes",
        "new directory",
        "new file",
    ] {
        let (_dir, path) = package_file(SAVED, "copy");
        let old = interrupt(&path, EDIT);
        let (_saved, mut recovery) = inspect(&path);
        let root = old.parent().unwrap();
        match change {
            "package" | "same bytes" => {
                let target = if change == "package" { &path } else { &old };
                let mut replacement = NamedTempFile::new_in(path.parent().unwrap()).unwrap();
                replacement.write_all(&fs::read(target).unwrap()).unwrap();
                replacement.persist(target).unwrap();
            }
            "external edit" => fs::write(&path, b"external").unwrap(),
            "edit" => fs::write(&old, EDIT.replace("136", "137")).unwrap(),
            "new directory" => fs::create_dir(root.join(".velto-resources")).unwrap(),
            _ => fs::write(root.join("Media/extra.wav"), b"late").unwrap(),
        }
        assert!(recovery.candidate().is_err(), "{change}");
        assert!(recovery.preserve().is_err(), "{change}");
        assert!(old.is_file());
        assert!(path.is_file());
    }
}

#[cfg(unix)]
#[test]
fn advisory_locks_do_not_make_markers_or_subdirectories_trusted() {
    for swap in ["owner", "files", "Media"] {
        let (_dir, path) = package_file(SAVED, "copy");
        let old = interrupt(&path, EDIT);
        let home = path.with_added_extension("workspace");
        let (_saved, mut recovery) = inspect(&path);
        let displaced = path.with_file_name("displaced");
        if swap == "owner" {
            fs::write(home.join("owner"), b"new contents").unwrap();
        } else if swap == "files" {
            fs::rename(home.join("files"), &displaced).unwrap();
            fs::create_dir(home.join("files")).unwrap();
            fs::write(&old, EDIT).unwrap();
        } else {
            let media = home.join("files/Media");
            fs::rename(&media, &displaced).unwrap();
            fs::create_dir(media).unwrap();
        }
        assert!(recovery.candidate().is_err(), "{swap}");
        assert!(recovery.preserve().is_err(), "{swap}");
        assert!(old.is_file());
    }
}

#[test]
fn quarantine_does_not_replace_even_an_empty_destination() {
    let (_dir, path) = package_file(SAVED, "copy");
    let old = interrupt(&path, EDIT);
    let (_saved, mut recovery) = inspect(&path);
    let occupied = path.with_file_name("occupied.veltopack.workspace");
    fs::create_dir(&occupied).unwrap();
    assert!(isolate::move_exclusive(&mut recovery, &occupied).is_err());
    assert_eq!(fs::read_dir(occupied).unwrap().count(), 0);
    assert_eq!(fs::read_to_string(old).unwrap(), EDIT);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_recovery_rechecks_permissions_before_inspection_and_preservation() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let (_dir, path) = package_file(SAVED, "copy");
    let original = fs::read(&path).unwrap();
    let old = interrupt(&path, EDIT);
    let home = path.with_added_extension("workspace");
    for (item, mode) in [
        (&home, 0o700),
        (&home.join("owner"), 0o600),
        (&home.join("files"), 0o700),
    ] {
        assert_eq!(item.metadata().unwrap().mode() & 0o777, mode);
        let (saved, mut recovery) = inspect(&path);
        for directory in [saved.root.as_path(), saved.root.parent().unwrap()] {
            assert_eq!(directory.metadata().unwrap().mode() & 0o777, 0o700);
        }
        fs::set_permissions(item, fs::Permissions::from_mode(mode | 0o040)).unwrap();
        assert!(recovery.candidate().is_err());
        assert!(recovery.preserve().is_err());
        drop((recovery, saved));
        assert!(Workspace::open_for_session(&path).is_err());
        assert_eq!(fs::read_to_string(&old).unwrap(), EDIT);
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::set_permissions(item, fs::Permissions::from_mode(mode)).unwrap();
    }
    let (_saved, mut recovery) = inspect(&path);
    assert_eq!(recovery.candidate().unwrap().0, EDIT);
    let kept = recovery.preserve().unwrap();
    assert_eq!(kept.metadata().unwrap().mode() & 0o777, 0o700);
    assert_eq!(
        fs::read_to_string(kept.join("files").join(PROJECT)).unwrap(),
        EDIT
    );
    assert_eq!(fs::read(path).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_legacy_permissions_leave_the_workspace_and_package_untouched() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let (_dir, path) = package_file(SAVED, "copy");
    let original = fs::read(&path).unwrap();
    let old = interrupt(&path, EDIT);
    let home = path.with_added_extension("workspace");
    let owner = home.join("owner");
    let marker = fs::read(&owner).unwrap();
    for (dir_mode, file_mode) in [(0o755, 0o644), (0o700, 0o644), (0o755, 0o600)] {
        fs::set_permissions(&home, fs::Permissions::from_mode(dir_mode)).unwrap();
        fs::set_permissions(&owner, fs::Permissions::from_mode(file_mode)).unwrap();
        let error = Workspace::open_for_session(&path).err().unwrap();
        assert!(error.contains("Keep the entire folder"), "{error}");
        assert_eq!(home.metadata().unwrap().mode() & 0o777, dir_mode);
        assert_eq!(owner.metadata().unwrap().mode() & 0o777, file_mode);
        assert_eq!(fs::read(&owner).unwrap(), marker);
        assert_eq!(fs::read_to_string(&old).unwrap(), EDIT);
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}
