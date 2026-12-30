//! Opaque byte fixtures only. The package never needs to be decoded or opened
//! as a session, and the test platform has no access to production storage.
use super::*;
use std::fs;
use tempfile::TempDir;

const ACTOR: &str = "actor_0123456789abcdef0123456789abcdef";
const OTHER: &str = "desktop";
const PROJECT: &str = "p_test";
const MEDIA: &str = "Media/import_0123456789abcdef0123456789abcdef.wav";

fn fixture() -> (TempDir, PathBuf, Stored) {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().canonicalize().unwrap().join("outer.veltopack");
    fs::write(&package, b"opaque outer package").unwrap();
    let state = b"opaque state".to_vec();
    let blob = format!(".velto-resources/{:x}.blob", Sha256::digest(&state));
    let pool = format!(".velto-resources/pool-{}.json", "a".repeat(64));
    let data = Stored {
        base: "base\r\n".into(),
        source: "private\r\n".into(),
        isolated: true,
        base_resources: [7; 32],
        base_revision: 3,
        revision: 7,
        entries: BTreeMap::from([
            (MEDIA.into(), vec![0, 1, 255]),
            (package::LINKS.into(), b"links".to_vec()),
            (pool.into(), b"pool".to_vec()),
            (blob.into(), state),
        ]),
    };
    (dir, package, data)
}

fn root(package: &Path, actor: &str) -> PathBuf {
    platform::local()
        .unwrap()
        .join("Velto")
        .join("Drafts.v1")
        .join(files::scope(package, PROJECT, actor).unwrap())
}

fn part(package: &Path, actor: &str, bytes: &[u8]) -> PathBuf {
    let scope = files::scope(package, PROJECT, actor).unwrap();
    root(package, actor).join(part_id(&scope, bytes))
}

fn check(package: &Path, actor: &str, expected: &Stored) {
    assert!(load(package, PROJECT, actor).unwrap().as_ref() == Some(expected));
}

#[test]
fn reopen_and_discard_are_private_to_package_project_and_actor() {
    let (dir, package, data) = fixture();
    assert!(load(&package, PROJECT, ACTOR).unwrap().is_none());
    assert!(!root(&package, ACTOR).exists());
    save(&package, PROJECT, ACTOR, &data).unwrap();
    check(&package, ACTOR, &data);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    let copy = package.with_file_name("copy.veltopack");
    fs::copy(&package, &copy).unwrap();
    assert!(load(&copy, PROJECT, ACTOR).unwrap().is_none());
    assert!(load(&package, "p_other", ACTOR).unwrap().is_none());
    assert!(load(&package, PROJECT, OTHER).unwrap().is_none());
    let mut second = data.clone();
    second.source = "desktop only".into();
    save(&package, PROJECT, OTHER, &second).unwrap();
    assert_ne!(
        part(&package, ACTOR, b"pool").file_name(),
        part(&package, OTHER, b"pool").file_name()
    );
    // A shared package save may replace the outer file at the same path.
    fs::remove_file(&package).unwrap();
    fs::write(&package, b"new package").unwrap();
    check(&package, ACTOR, &data);
    remove(&package, PROJECT, ACTOR).unwrap();
    remove(&package, PROJECT, ACTOR).unwrap();
    assert!(load(&package, PROJECT, ACTOR).unwrap().is_none());
    assert!(!part(&package, ACTOR, b"pool").exists());
    check(&package, OTHER, &second);
    assert_eq!(fs::read(&package).unwrap(), b"new package");
}

#[test]
fn repeated_parts_and_unchanged_entries_are_reused_across_revisions() {
    let (_dir, package, mut data) = fixture();
    let mut bytes = vec![17; PART * 2];
    bytes.push(42);
    data.entries.insert(MEDIA.into(), bytes);
    save(&package, PROJECT, ACTOR, &data).unwrap();
    let old = part(&package, ACTOR, data.source.as_bytes());
    let chunk = part(&package, ACTOR, &data.entries[Path::new(MEDIA)][..PART]);
    let stamp = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(&chunk)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    data.source.push_str("next");
    data.revision += 1;
    save(&package, PROJECT, ACTOR, &data).unwrap();
    assert!(!old.exists());
    assert_eq!(chunk.metadata().unwrap().modified().unwrap(), stamp);
    check(&package, ACTOR, &data);
}

#[test]
fn protected_records_and_objects_cannot_be_replayed_between_actors() {
    let (_dir, package, data) = fixture();
    for actor in [ACTOR, OTHER] {
        save(&package, PROJECT, actor, &data).unwrap();
    }
    let head = root(&package, ACTOR).join("manifest");
    let original = fs::read(&head).unwrap();
    fs::copy(root(&package, OTHER).join("manifest"), &head).unwrap();
    assert!(load(&package, PROJECT, ACTOR).is_err());
    assert!(save(&package, PROJECT, ACTOR, &data).is_err());
    assert!(remove(&package, PROJECT, ACTOR).is_err());
    fs::write(&head, &original).unwrap();
    let target = part(&package, ACTOR, b"links");
    fs::copy(part(&package, OTHER, b"links"), &target).unwrap();
    assert!(load(&package, PROJECT, ACTOR).is_err());
    assert!(save(&package, PROJECT, ACTOR, &data).is_err());
    assert_eq!(fs::read(&head).unwrap(), original);
    fs::remove_file(target).unwrap();
    assert!(load(&package, PROJECT, ACTOR).is_err());
    check(&package, OTHER, &data);
}

#[test]
fn invalid_paths_and_limits_leave_the_committed_draft_intact() {
    let (_dir, package, data) = fixture();
    save(&package, PROJECT, ACTOR, &data).unwrap();
    for path in [
        "../manifest",
        "/absolute",
        "project.velto",
        "Media/../state",
        r"Media\..\state",
        "Media/shared.wav",
        "Media/x.wav:stream",
        ".velto-resources/../pool.json",
        ".velto-resources/wrong.blob",
    ] {
        let mut bad = data.clone();
        bad.entries.insert(path.into(), vec![1]);
        assert!(save(&package, PROJECT, ACTOR, &bad).is_err(), "{path}");
    }
    let mut bad = data.clone();
    bad.source = "x".repeat(MAX_SOURCE as usize + 1);
    assert!(save(&package, PROJECT, ACTOR, &bad).is_err());
    assert!(save(&package, PROJECT, "../actor", &data).is_err());
    assert!(save(&package, "", ACTOR, &data).is_err());
    let mut bad = data.clone();
    bad.entries.insert(
        format!(".velto-resources/{}.blob", "0".repeat(64)).into(),
        vec![5],
    );
    assert!(save(&package, PROJECT, ACTOR, &bad).is_err());
    check(&package, ACTOR, &data);
}

#[test]
fn declared_lengths_and_names_are_validated_before_materializing_any_bytes() {
    let (_dir, package, data) = fixture();
    let scope = files::scope(&package, PROJECT, ACTOR).unwrap();
    let (mut manifest, _) = Manifest::plan(scope.clone(), &data).unwrap();
    manifest.entries[0].path = "../payload".into();
    assert!(manifest.validate(&scope).is_err());
    let (mut manifest, _) = Manifest::plan(scope.clone(), &data).unwrap();
    manifest.base.parts[0] = "../payload".into();
    assert!(manifest.validate(&scope).is_err());
    let (mut manifest, _) = Manifest::plan(scope.clone(), &data).unwrap();
    manifest.source.bytes = u64::MAX;
    assert!(manifest.validate(&scope).is_err());
    manifest.source.bytes = 1;
    manifest.entries.clear();
    for i in 0..3 {
        let bytes = access::MAX_BYTES;
        manifest.entries.push(Entry {
            path: format!("Media/import_{i:032x}.wav"),
            blob: Blob {
                bytes,
                parts: vec!["f".repeat(64); (bytes as usize).div_ceil(PART)],
            },
        });
    }
    assert!(manifest.validate(&scope).is_err());
    manifest.entries.pop();
    manifest.validate(&scope).unwrap();
}

#[test]
fn a_busy_store_or_failed_publication_preserves_the_previous_manifest() {
    let (_dir, package, data) = fixture();
    save(&package, PROJECT, ACTOR, &data).unwrap();
    let scope = files::scope(&package, PROJECT, ACTOR).unwrap();
    let store = files::Store::open(&scope, false).unwrap().unwrap();
    assert!(load(&package, PROJECT, ACTOR).is_err());
    assert!(remove(&package, PROJECT, ACTOR).is_err());
    assert!(save(&package, PROJECT, ACTOR, &data).is_err());
    let (original, _) = store.current().unwrap();
    let (mut next, _) = Manifest::plan(scope, &data).unwrap();
    next.revision += 1;
    assert!(store.publish(&next, true, || Err(unavailable())).is_err());
    store.verify(&original, &package, PROJECT, ACTOR).unwrap();
    let head = root(&package, ACTOR).join("manifest");
    fs::write(&head, b"replacement").unwrap();
    assert!(store.verify(&original, &package, PROJECT, ACTOR).is_err());
    fs::write(&head, original.unwrap()).unwrap();
    drop(store);
    check(&package, ACTOR, &data);
}

#[test]
fn a_failed_save_removes_only_the_objects_it_created() {
    let (_dir, package, data) = fixture();
    save(&package, PROJECT, ACTOR, &data).unwrap();
    let mut next = data.clone();
    next.base = "next base".into();
    next.source = "next source".into();
    // Publication stages distinct object IDs in sorted order. Block the
    // second new object after the first one has already been written.
    let mut paths = [
        part(&package, ACTOR, next.base.as_bytes()),
        part(&package, ACTOR, next.source.as_bytes()),
    ];
    paths.sort();
    fs::write(&paths[1], b"corrupt").unwrap();
    assert!(save(&package, PROJECT, ACTOR, &next).is_err());
    assert!(!paths[0].exists());
    assert_eq!(fs::read(&paths[1]).unwrap(), b"corrupt");
    check(&package, ACTOR, &data);
}

#[test]
fn aliases_corruption_and_oversized_files_fail_closed() {
    let (_dir, package, data) = fixture();
    save(&package, PROJECT, ACTOR, &data).unwrap();
    let root = root(&package, ACTOR);
    let head = root.join("manifest");
    let alias = package.with_file_name("alias.veltopack");
    for path in [
        &package,
        &head,
        &root.join("lock"),
        &part(&package, ACTOR, b"pool"),
    ] {
        fs::hard_link(path, &alias).unwrap();
        assert!(load(&package, PROJECT, ACTOR).is_err());
        assert!(save(&package, PROJECT, ACTOR, &data).is_err());
        fs::remove_file(&alias).unwrap();
        check(&package, ACTOR, &data);
    }
    let mut bytes = fs::read(&head).unwrap();
    bytes[0] ^= 1;
    fs::write(&head, bytes).unwrap();
    assert!(load(&package, PROJECT, ACTOR).is_err());
    fs::File::create(&head)
        .unwrap()
        .set_len((MAX_MANIFEST * 2) as u64)
        .unwrap();
    assert!(load(&package, PROJECT, ACTOR).is_err());
    assert!(save(&package, PROJECT, ACTOR, &data).is_err());
}

#[cfg(any(unix, windows))]
#[test]
fn links_cannot_redirect_a_package_scope_or_content() {
    #[cfg(unix)]
    use std::os::unix::fs::{symlink as symlink_file, symlink as symlink_dir};
    #[cfg(windows)]
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let (dir, package, data) = fixture();
    let alias = dir.path().join("alias.veltopack");
    let result = symlink_file(&package, &alias);
    // Some Windows installations require a privilege to create symlinks.
    #[cfg(windows)]
    if result
        .as_ref()
        .is_err_and(|e| e.raw_os_error() == Some(1314))
    {
        return;
    }
    result.unwrap();
    assert!(save(&alias, PROJECT, ACTOR, &data).is_err());
    save(&package, PROJECT, ACTOR, &data).unwrap();
    let target = part(&package, ACTOR, b"links");
    fs::remove_file(&target).unwrap();
    symlink_file(&package, target).unwrap();
    assert!(load(&package, PROJECT, ACTOR).is_err());
    assert!(save(&package, PROJECT, ACTOR, &data).is_err());
    symlink_dir(dir.path(), root(&package, OTHER)).unwrap();
    assert!(save(&package, PROJECT, OTHER, &data).is_err());
    assert!(!dir.path().join("lock").exists());
    assert_eq!(fs::read(&package).unwrap(), b"opaque outer package");
}
