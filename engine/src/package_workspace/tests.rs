use super::*;
use std::io::Write;

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::create_dir(source.join("Media")).unwrap();
    let text = crate::identity::independent(
        "velto 1\ntitle \"Initial\"\ntempo 120\nmeter 4/4\nbars 16\n\ntrack keys \"Keys\"\n  sound triangle\n  gain -9\n  clip first 1:1 start\nend\n\npattern start 1\nend\nfinish\n",
    );
    fs::write(source.join(PROJECT), text).unwrap();
    let path = dir.path().canonicalize().unwrap().join("test.veltopack");
    let mut out = fs::File::create_new(&path).unwrap();
    package::write(&source, &mut out, "copy").unwrap();
    (dir, path)
}

fn edit(workspace: &Workspace) -> String {
    let text = fs::read_to_string(workspace.project())
        .unwrap()
        .replace("Initial", "Revised");
    fs::write(workspace.project(), &text).unwrap();
    text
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
    assert_eq!(fs::read_to_string(&project).unwrap(), text);
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn clean_interrupted_workspace_needs_an_independent_package_match() {
    let (_dir, path) = fixture();
    let home = path.with_added_extension("workspace");
    let root = home.join("files");
    fs::create_dir(&home).unwrap();
    let lease = Lease::acquire(&home, &path, true).unwrap();
    fs::create_dir(&root).unwrap();
    package::unpack(&path, &root).unwrap();
    drop(lease);
    let mut workspace = Workspace::open(&path).unwrap();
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
    assert!(Workspace::open(&path).is_err());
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
    use sha2::{Digest, Sha256};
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
