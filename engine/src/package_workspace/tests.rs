use super::*;
use sha2::{Digest, Sha256};
use std::io::Write;

fn fixture() -> (tempfile::TempDir, PathBuf) {
    fixture_mode("copy")
}

fn fixture_mode(mode: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::create_dir(source.join("Media")).unwrap();
    let text = crate::identity::independent(
        "velto 1\ntitle \"Initial\"\ntempo 120\nmeter 4/4\nbars 16\n\ntrack keys \"Keys\"\n  sound triangle\n  gain -9\n  clip first 1:1 start\nend\n\npattern start 1\nend\nfinish\n",
    );
    fs::write(source.join(PROJECT), text).unwrap();
    if mode == "symlink" {
        fs::write(source.join(package::LINKS), br#"{"version":1,"files":[]}"#).unwrap();
    }
    let path = dir.path().canonicalize().unwrap().join("test.veltopack");
    let mut out = fs::File::create_new(&path).unwrap();
    package::write(&source, &mut out, mode).unwrap();
    (dir, path)
}

const FREEZE: &str = "Media/freeze_0123456789abcdef0123456789abcdef.wav";
const ID: &str = "frozen_0123456789abcdef0123456789abcdef";
const MARKER: &[u8] = b"mock freeze";

fn stage_freeze(w: &Workspace) -> (String, [u8; 32]) {
    let text = fs::read_to_string(w.project()).unwrap().replace(
        "track keys",
        &format!("media {ID} \"{FREEZE}\" 1\ntrack keys"),
    );
    let project = crate::format::parse(&text).unwrap();
    let owner = format!("{:x}", Sha256::digest(format!("project:{}", project.id)));
    let resources = w.root.join(".velto-resources");
    fs::create_dir(&resources).unwrap();
    let manifest = serde_json::json!({"format":2,"owner":owner,"entries":{
        (format!("media:{ID}")):{"protected":false,"versions":[
            {"kind":"media","path":FREEZE,"attributes":"1"}
        ]}
    }})
    .to_string();
    fs::write(resources.join(format!("pool-{owner}.json")), &manifest).unwrap();
    fs::write(w.project(), &text).unwrap();
    (text, Sha256::digest(manifest).into())
}

#[test]
fn freeze_commit_reopens_and_keeps_retained_bytes_in_both_modes() {
    for mode in ["copy", "symlink"] {
        let (_dir, path) = fixture_mode(mode);
        let mut w = Workspace::open(&path).unwrap();
        let original = fs::read_to_string(w.project()).unwrap();
        w.check_freeze(FREEZE, MARKER.len() as u64).unwrap();
        assert!(!w.contains_freeze(FREEZE));
        assert!(!w.root.join(FREEZE).exists());
        let (text, stamp) = stage_freeze(&w);
        w.save_freeze(FREEZE, MARKER, &text, Some(stamp)).unwrap();
        assert!(!w.dirty());
        assert!(w.contains_freeze(FREEZE));
        assert!(w.check_freeze(FREEZE, 1).is_err());
        assert!(w.read_media_member(FREEZE, Some(&"0".repeat(64))).is_err());
        assert_eq!(w.read_media_member(FREEZE, None).unwrap().0, MARKER);
        // Model undo: the source no longer declares the media, but the
        // portable pool still owns its unused historical version.
        fs::write(w.project(), original).unwrap();
        w.save_force().unwrap();
        drop(w);
        assert!(!path.with_added_extension("workspace").exists());
        let mut w = Workspace::open(&path).unwrap();
        assert_eq!(w.mode(), mode);
        assert_eq!(w.read_media_member(FREEZE, None).unwrap().0, MARKER);
        let target = w.root.join(FREEZE);
        let saved = fs::read(&path).unwrap();
        fs::write(&target, b"replacement").unwrap();
        assert!(w.read_media_member(FREEZE, None).is_err());
        assert!(w.save_force().is_err());
        assert_eq!(fs::read(&path).unwrap(), saved);
        fs::write(target, MARKER).unwrap();
    }
}

#[test]
fn freeze_rejects_conflicts_and_rolls_back_only_its_new_member() {
    let (_dir, path) = fixture_mode("symlink");
    let mut w = Workspace::open(&path).unwrap();
    let original = fs::read(&path).unwrap();
    let target = w.root.join(FREEZE);
    for name in [
        "Media/freeze_x.wav",
        "Media/../escape.wav",
        &FREEZE.to_uppercase(),
    ] {
        assert!(w.check_freeze(name, 1).is_err());
    }
    assert!(w.check_freeze(FREEZE, 0).is_err());
    assert!(
        w.check_freeze(FREEZE, crate::media::access::MAX_BYTES + 1)
            .is_err()
    );
    let (text, stamp) = stage_freeze(&w);
    for (expected, manifest) in [
        ("stale", Some(stamp)),
        (&text, None),
        (&text, Some([0; 32])),
    ] {
        let reason = w
            .save_freeze(FREEZE, MARKER, expected, manifest)
            .unwrap_err();
        assert!(!target.exists(), "{reason}");
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(!w.contains_freeze(FREEZE));
    }
    fs::write(&target, b"occupied").unwrap();
    assert!(w.save_freeze(FREEZE, MARKER, &text, Some(stamp)).is_err());
    assert!(w.save_force().is_err());
    assert_eq!(fs::read(&target).unwrap(), b"occupied");
    fs::remove_file(&target).unwrap();
    fs::write(&path, b"external edit").unwrap();
    assert!(w.save_freeze(FREEZE, MARKER, &text, Some(stamp)).is_err());
    assert!(!target.exists());
    assert_eq!(fs::read(path).unwrap(), b"external edit");
}

#[test]
fn substituted_freeze_links_never_authorize_reads_or_package_updates() {
    let (dir, path) = fixture_mode("symlink");
    let mut w = Workspace::open(&path).unwrap();
    let (text, stamp) = stage_freeze(&w);
    w.save_freeze(FREEZE, MARKER, &text, Some(stamp)).unwrap();
    let target = w.root.join(FREEZE);
    let external = dir.path().join("external");
    // Even a byte-identical target must fail before its contents can be used.
    fs::write(&external, MARKER).unwrap();
    fs::remove_file(&target).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&external, &target).unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_file(&external, &target) {
        assert!(e.raw_os_error() == Some(1314) || e.kind() == ErrorKind::PermissionDenied);
        fs::hard_link(&external, &target).unwrap();
    }
    assert!(w.read_media_member(FREEZE, None).is_err());
    assert!(w.save_force().is_err());
    assert!(w.dirty());
    drop(w);
    assert!(Workspace::open(&path).is_err());
    assert!(target.symlink_metadata().is_ok());
    assert_eq!(fs::read(external).unwrap(), MARKER);
}

fn edit(workspace: &Workspace) -> String {
    let text = fs::read_to_string(workspace.project())
        .unwrap()
        .replace("Initial", "Revised");
    fs::write(workspace.project(), &text).unwrap();
    text
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn hidden(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN;

    path.symlink_metadata().unwrap().file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn newly_created_workspace_hides_only_the_outer_directory() {
    let (_dir, path) = fixture();
    let home = path.with_added_extension("workspace");
    let workspace = Workspace::open(&path).unwrap();
    assert!(hidden(&home));
    for file in [
        &path,
        &workspace.root,
        &workspace.project,
        &home.join("owner"),
    ] {
        assert!(!hidden(file), "{}", file.display());
    }
    drop(workspace);
    assert!(!home.exists());
}

#[test]
fn denied_visibility_change_preserves_edits_and_recovery_marker() {
    let (_dir, path) = fixture();
    let original = fs::read(&path).unwrap();
    let home = path.with_added_extension("workspace");
    let owner = home.join("owner");
    let mut attempted = false;
    let workspace = Workspace::open_with_visibility(&path, |lease| {
        lease.verify().unwrap();
        attempted = true;
        Err(ErrorKind::PermissionDenied.into())
    })
    .unwrap();
    assert!(attempted);
    let text = edit(&workspace);
    drop(workspace);
    // The owner is byte-range locked while the workspace is live on Windows.
    let marker = fs::read(&owner).unwrap();
    assert!(marker.starts_with(b"velto-workspace-1 "));

    let error = Workspace::open_with_visibility(&path, |_| panic!("existing workspace"))
        .err()
        .unwrap();
    assert!(error.contains("Uncommitted or changed workspace entry"));
    assert!(error.contains(home.to_string_lossy().as_ref()));
    assert!(error.contains("move it aside"));
    #[cfg(windows)]
    assert!(error.contains("Hidden items"));
    assert_eq!(fs::read(owner).unwrap(), marker);
    assert_eq!(
        fs::read_to_string(home.join("files").join(PROJECT)).unwrap(),
        text
    );
    assert_eq!(fs::read(path).unwrap(), original);
}

#[cfg(any(unix, windows))]
#[test]
fn linked_workspace_is_rejected_before_changing_visibility() {
    let (dir, path) = fixture();
    let target = dir.path().join("unrelated");
    fs::create_dir(&target).unwrap();
    let home = path.with_added_extension("workspace");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&target, &home).unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_dir(&target, &home) {
        assert!(e.raw_os_error() == Some(1314) || e.kind() == ErrorKind::PermissionDenied);
        return;
    }
    let error = Workspace::open_with_visibility(&path, |_| panic!("linked workspace"))
        .err()
        .unwrap();
    assert!(error.contains("test.veltopack.workspace"));
    assert!(home.is_symlink());
    assert!(fs::read_dir(target).unwrap().next().is_none());
}

#[test]
fn explicit_open_is_exclusive_and_force_applies_only_once() {
    let (_dir, path) = fixture();
    let other = path.with_extension("velto");
    fs::copy(&path, &other).unwrap();
    assert!(Workspace::open(&other).is_err());
    let mut workspace = Workspace::open(&path).unwrap();
    assert_eq!(workspace.mode(), "copy");
    assert!(internal(workspace.project()));
    assert!(crate::project_lock::ProjectLock::acquire(workspace.project()).is_err());
    assert!(!internal(&path));
    assert_eq!(workspace.project().file_name().unwrap(), PROJECT);
    assert!(Workspace::open(&path).is_err());
    assert!(!workspace.dirty());
    let first = Version::read(&path).unwrap();
    workspace.save().unwrap();
    first.verify(&path).unwrap();
    workspace.save_force().unwrap();
    assert!(first.verify(&path).is_err());
    let second = Version::read(&path).unwrap();
    workspace.save().unwrap();
    second.verify(&path).unwrap();
    let text = edit(&workspace);
    assert!(workspace.dirty());
    workspace.save().unwrap();
    assert!(!workspace.dirty());
    drop(workspace);
    assert!(!path.with_added_extension("workspace").exists());
    let reopened = Workspace::open(&path).unwrap();
    assert_eq!(fs::read_to_string(reopened.project()).unwrap(), text);
}

#[test]
fn stale_package_rejects_identical_replacement_and_in_place_changes() {
    for replace in [true, false] {
        let (_dir, path) = fixture();
        let mut workspace = Workspace::open(&path).unwrap();
        let edited = edit(&workspace);
        let mut bytes = fs::read(&path).unwrap();
        if replace {
            let mut other = NamedTempFile::new_in(path.parent().unwrap()).unwrap();
            other.write_all(&bytes).unwrap();
            other.persist(&path).unwrap();
        } else {
            *bytes.last_mut().unwrap() ^= 1;
            fs::write(&path, &bytes).unwrap();
        }
        assert!(workspace.save().unwrap_err().contains("conflict"));
        assert!(workspace.save_force().is_err());
        assert!(workspace.dirty());
        let project = workspace.project().to_owned();
        drop(workspace);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read_to_string(project).unwrap(), edited);
    }
}

#[test]
fn reopen_refuses_unpublished_edits_and_preserves_both_versions() {
    let (_dir, path) = fixture();
    let original = fs::read(&path).unwrap();
    let workspace = Workspace::open(&path).unwrap();
    let project = workspace.project().to_owned();
    let text = edit(&workspace);
    drop(workspace);
    let error = Workspace::open(&path).err().unwrap();
    assert!(error.contains("test.veltopack.workspace"));
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        assert!(hidden(&path.with_added_extension("workspace")));
        assert!(error.contains("Hidden items"));
    }
    assert_eq!(fs::read_to_string(&project).unwrap(), text);
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn clean_interrupted_workspace_needs_an_independent_package_match() {
    let (_dir, path) = fixture();
    let home = path.with_added_extension("workspace");
    let root = home.join("files");
    storage::create_private_dir(&home).unwrap();
    let lease = Lease::acquire(&home, &path, true).unwrap();
    storage::create_private_dir(&root).unwrap();
    package::unpack(&path, &root).unwrap();
    drop(lease);
    let mut workspace =
        Workspace::open_with_visibility(&path, |_| panic!("existing workspace")).unwrap();
    assert!(!workspace.dirty());
    let extra = root.join("notes.txt");
    fs::write(&extra, b"outside the package index").unwrap();
    assert!(workspace.dirty());
    assert!(workspace.save().is_err());
    drop(workspace);
    assert!(Workspace::open(&path).is_err());
    assert_eq!(fs::read(extra).unwrap(), b"outside the package index");
}

#[test]
fn unowned_workspace_and_hard_links_are_never_adopted() {
    let (dir, path) = fixture();
    let alias = dir.path().join("alias.veltopack");
    fs::hard_link(&path, &alias).unwrap();
    assert!(Workspace::open(&path).is_err());
    fs::remove_file(alias).unwrap();
    let home = path.with_added_extension("workspace");
    fs::create_dir(&home).unwrap();
    let existing = home.join("owner");
    fs::write(&existing, b"unrelated").unwrap();
    assert!(Workspace::open_with_visibility(&path, |_| panic!("unknown directory")).is_err());
    assert_eq!(fs::read(existing).unwrap(), b"unrelated");
    assert!(!home.join("files").exists());
}

#[test]
fn failed_pack_keeps_the_last_valid_bytes_and_dirty_source() {
    let (_dir, path) = fixture();
    let mut workspace = Workspace::open(&path).unwrap();
    let original = fs::read(&path).unwrap();
    fs::write(workspace.project(), b"invalid document").unwrap();
    assert!(workspace.save().is_err());
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(workspace.dirty());
    let project = workspace.project().to_owned();
    drop(workspace);
    assert_eq!(fs::read(project).unwrap(), b"invalid document");
}

#[test]
fn swapping_the_workspace_tree_cannot_authorize_a_save_or_cleanup() {
    let (dir, path) = fixture();
    let mut workspace = Workspace::open(&path).unwrap();
    let away = dir.path().join("original");
    let root = workspace.root.clone();
    let original = fs::read(&path).unwrap();
    if let Err(error) = fs::rename(&root, &away) {
        // Windows can deny renaming a directory with a live handle.
        assert!(cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32)));
        return;
    }
    fs::create_dir(&root).unwrap();
    package::unpack(&path, &root).unwrap();
    assert!(workspace.dirty());
    assert!(workspace.save_force().is_err());
    drop(workspace);
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        fs::read(root.join(PROJECT)).unwrap(),
        fs::read(away.join(PROJECT)).unwrap()
    );
}

#[cfg(unix)]
#[test]
fn only_listed_media_links_are_transient_and_targets_are_never_followed() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let media = root.join("Media");
    fs::create_dir(&media).unwrap();
    let name = ".velto-links.json";
    let manifest = br#"{"version":1,"files":[{"path":"Media/0001-test.wav"}]}"#;
    fs::write(root.join(name), manifest).unwrap();
    let index = Index::from([(PathBuf::from(name), Sha256::digest(manifest).into())]);
    let link = media.join("0001-test.wav");
    symlink(root.join("unavailable"), &link).unwrap();
    let tree = verify_tree(root, &index, "symlink").unwrap();
    assert!(verify_tree(root, &index, "copy").is_err());
    tree.remove_links().unwrap();
    assert!(link.symlink_metadata().is_err());
    let other = media.join("private.wav");
    symlink(root.join(name), &other).unwrap();
    assert!(verify_tree(root, &index, "symlink").is_err());
    assert!(other.is_symlink());
    assert_eq!(fs::read(root.join(name)).unwrap(), manifest);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_private_checkouts_reject_permission_changes_without_publishing() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let (_dir, path) = fixture();
    let original = fs::read(&path).unwrap();
    let mut workspace = Workspace::open(&path).unwrap();
    for desktop in [false, true] {
        let checkout = workspace.fork_draft(desktop).unwrap();
        for directory in [checkout.root.as_path(), checkout.root.parent().unwrap()] {
            assert_eq!(directory.metadata().unwrap().mode() & 0o777, 0o700);
        }
        fs::set_permissions(&checkout.root, fs::Permissions::from_mode(0o750)).unwrap();
        assert!(checkout.dirty());
        fs::set_permissions(&checkout.root, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(!checkout.dirty());
    }
    let text = edit(&workspace);
    let home = path.with_added_extension("workspace");
    fs::set_permissions(&home, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(workspace.save().is_err());
    assert!(workspace.fork_draft(false).is_err());
    drop(workspace);
    assert!(Workspace::open_for_session(&path).is_err());
    assert_eq!(
        fs::read_to_string(home.join("files").join(PROJECT)).unwrap(),
        text
    );
    assert_eq!(fs::read(path).unwrap(), original);
}
