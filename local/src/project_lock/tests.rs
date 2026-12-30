use super::{ProjectLock, same_project};
use std::{fs, path::Path, process::Command};
use tempfile::{NamedTempFile, tempdir};

fn busy(path: &Path) {
    let error = ProjectLock::acquire(path).unwrap_err();
    assert!(error.contains("already open"), "{error}");
}

#[test]
fn independent_projects_can_overlap_during_a_switch() {
    let root = tempdir().unwrap();
    let a = root.path().join("one.velto");
    let b = root.path().join("one.veltopack");
    fs::write(&a, b"").unwrap();
    fs::write(&b, b"").unwrap();
    let old = ProjectLock::acquire(&a).unwrap();
    let new = ProjectLock::acquire(&b).unwrap();
    assert!(!same_project(&a, &b));
    busy(&root.path().join(".").join("one.velto"));
    busy(&b);
    drop(old);
    let _reopened = ProjectLock::acquire(&a).unwrap();
    busy(&b);
    drop(new);
    assert!(ProjectLock::acquire(&b).is_ok());
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}

#[test]
fn hard_links_share_ownership_across_directories() {
    let root = tempdir().unwrap();
    let a = root.path().join("one.velto");
    let b = root.path().join("other").join("two.velto");
    fs::create_dir(b.parent().unwrap()).unwrap();
    fs::write(&a, b"").unwrap();
    fs::hard_link(&a, &b).unwrap();
    assert!(same_project(&a, &b));
    let guard = ProjectLock::acquire(&a).unwrap();
    busy(&b);
    drop(guard);
    let _guard = ProjectLock::acquire(&b).unwrap();
    busy(&a);
}

#[test]
fn replacing_the_file_keeps_the_path_reserved() {
    let root = tempdir().unwrap();
    let project = root.path().join("project.veltopack");
    fs::write(&project, b"old").unwrap();
    let guard = ProjectLock::acquire(&project).unwrap();
    NamedTempFile::new_in(root.path())
        .unwrap()
        .persist(&project)
        .unwrap();
    assert_eq!(fs::metadata(&project).unwrap().len(), 0);
    busy(&project);
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        let alias = root.path().join("new-link.veltopack");
        fs::hard_link(&project, &alias).unwrap();
        busy(&alias);
        busy(&root.path().join("PROJECT.VELTOPACK"));
        // An unsuccessful probe must not pin the new ID after the files split.
        NamedTempFile::new_in(root.path())
            .unwrap()
            .persist(&project)
            .unwrap();
        assert!(!same_project(&project, &alias));
        let _separate = ProjectLock::acquire(&alias).unwrap();
        busy(&project);
    }
    drop(guard);
    assert!(ProjectLock::acquire(&project).is_ok());
}

#[test]
fn a_redirect_resolves_to_its_target() {
    let root = tempdir().unwrap();
    let project = root.path().join("song.velto");
    let redirect = root.path().join("redirect.velto");
    fs::write(&project, b"").unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_file(&project, &redirect) {
        // Windows may require Developer Mode or SeCreateSymbolicLinkPrivilege.
        if e.raw_os_error() == Some(1314) {
            return;
        }
        panic!("{e}");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(&project, &redirect).unwrap();
    let _guard = ProjectLock::acquire(&redirect).unwrap();
    assert!(same_project(&project, &redirect));
    busy(&project);
}

#[test]
fn process_exit_releases_guards_without_destructors() {
    const CHILD: &str = "VELTO_PROJECT_LOCK_TEST_DIRECTORY";
    if let Some(directory) = std::env::var_os(CHILD) {
        let directory = Path::new(&directory);
        busy(&directory.join("parent.velto"));
        let lock = ProjectLock::acquire(&directory.join("child.velto")).unwrap();
        std::mem::forget(lock);
        println!("Child acquired its project");
        return;
    }

    let root = tempdir().unwrap();
    let parent = root.path().join("parent.velto");
    let child = root.path().join("child.velto");
    fs::write(&parent, b"").unwrap();
    fs::write(&child, b"").unwrap();
    let _guard = ProjectLock::acquire(&parent).unwrap();
    let result = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "project_lock::tests::process_exit_releases_guards_without_destructors",
            "--nocapture",
        ])
        .env(CHILD, root.path())
        .env_remove("VELTO_MANAGER_TOKEN")
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout).contains("Child acquired its project"));
    let _reopened = ProjectLock::acquire(&child).unwrap();
    busy(&parent);
}
