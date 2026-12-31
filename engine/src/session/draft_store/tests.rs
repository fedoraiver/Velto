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
        history: Vec::new(),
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
    let store = files::Store::open(&Location::Local, &package, &scope, false)
        .unwrap()
        .unwrap();
    assert!(load(&package, PROJECT, ACTOR).is_err());
    assert!(remove(&package, PROJECT, ACTOR).is_err());
    assert!(save(&package, PROJECT, ACTOR, &data).is_err());
    assert!(append(&package, PROJECT, ACTOR, &data).is_err());
    let (original, journal) = store.current().unwrap();
    let (mut next, _) = Manifest::plan(scope, &data).unwrap();
    next.revision += 1;
    let update = journal
        .prepare(original.as_deref(), &next, journal::Write::Transaction)
        .unwrap();
    assert!(
        store
            .publish(&update.bytes, true, || Err(unavailable()))
            .is_err()
    );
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
    let redirected = Location::Custom(root(&package, OTHER));
    assert!(redirected.append(&package, PROJECT, ACTOR, &data).is_err());
    assert!(!dir.path().join("Velto").exists());
    assert!(!dir.path().join("lock").exists());
    assert_eq!(fs::read(&package).unwrap(), b"opaque outer package");
}

#[test]
fn wal_restores_a_complete_draft_with_or_without_undo_history() {
    let (_dir, package, mut data) = fixture();
    append(&package, PROJECT, ACTOR, &data).unwrap();
    check(&package, ACTOR, &data);
    let initial = part(&package, ACTOR, data.source.as_bytes());
    data.base_revision += 1;
    data.revision += 1;
    data.source = "after edit".into();
    data.history = vec![0, 255, 0, 128];
    data.entries.remove(Path::new(MEDIA));
    data.isolated = false;
    append(&package, PROJECT, ACTOR, &data).unwrap();
    check(&package, ACTOR, &data);
    let history = part(&package, ACTOR, &data.history);
    data.history.clear();
    data.revision += 1;
    data.entries.insert(MEDIA.into(), vec![42]);
    append(&package, PROJECT, ACTOR, &data).unwrap();
    check(&package, ACTOR, &data);
    assert!(initial.exists() && history.exists());
    save(&package, PROJECT, ACTOR, &data).unwrap();
    assert!(!initial.exists() && !history.exists());
    check(&package, ACTOR, &data);
    data.source.push_str(" again");
    data.history.push(99);
    append(&package, PROJECT, ACTOR, &data).unwrap();
    remove(&package, PROJECT, ACTOR).unwrap();
    assert!(load(&package, PROJECT, ACTOR).unwrap().is_none());
    assert_eq!(fs::read_dir(root(&package, ACTOR)).unwrap().count(), 1);
    assert!(root(&package, ACTOR).join("lock").exists());
}

#[test]
fn wal_torn_tail_preserves_the_previous_transaction_and_allows_a_new_append() {
    let (_dir, package, mut data) = fixture();
    save(&package, PROJECT, ACTOR, &data).unwrap();
    let head = root(&package, ACTOR).join("manifest");
    data.source.push_str(" one");
    data.revision += 1;
    data.history = vec![1, 2, 3];
    append(&package, PROJECT, ACTOR, &data).unwrap();
    let first = fs::read(&head).unwrap();
    let mut next = data.clone();
    next.source.push_str(" two");
    next.revision += 1;
    next.entries.clear();
    next.history.push(4);
    append(&package, PROJECT, ACTOR, &next).unwrap();
    let complete = fs::read(&head).unwrap();
    assert!(complete.starts_with(&first));
    let scope = files::scope(&package, PROJECT, ACTOR).unwrap();
    for cut in first.len()..complete.len() {
        let journal = journal::Journal::read(&scope, Some(&complete[..cut])).unwrap();
        assert_eq!(journal.latest.unwrap().revision, data.revision);
    }
    fs::write(&head, &complete[..complete.len() - 1]).unwrap();
    check(&package, ACTOR, &data);
    assert_eq!(fs::read(&head).unwrap(), &complete[..complete.len() - 1]);
    data.source.push_str(" replacement");
    data.revision += 1;
    append(&package, PROJECT, ACTOR, &data).unwrap();
    check(&package, ACTOR, &data);
}

#[test]
fn wal_rejects_corruption_reordering_duplicates_and_cross_scope_replay() {
    let (_dir, package, mut data) = fixture();
    let head = root(&package, ACTOR).join("manifest");
    let initial = data.clone();
    save(&package, PROJECT, ACTOR, &data).unwrap();
    let snapshot = fs::read(&head).unwrap();
    for actor in [ACTOR, OTHER] {
        data.revision += 1;
        append(&package, PROJECT, actor, &data).unwrap();
    }
    let first = fs::read(&head).unwrap();
    let foreign = fs::read(root(&package, OTHER).join("manifest")).unwrap();
    data.revision += 1;
    append(&package, PROJECT, ACTOR, &data).unwrap();
    let both = fs::read(&head).unwrap();
    let one = &first[snapshot.len()..];
    let two = &both[first.len()..];
    // Even a byte-identical checkpoint must start a distinct log generation.
    save(&package, PROJECT, ACTOR, &initial).unwrap();
    let fresh = fs::read(&head).unwrap();
    assert_ne!(snapshot, fresh);
    let mut bad = vec![
        foreign,
        snapshot[..snapshot.len() - 1].to_vec(),
        [&snapshot[..], two, one].concat(),
        [&first[..], one].concat(),
        [&fresh[..], one].concat(),
        [&both[..], b"garbage"].concat(),
    ];
    for index in [snapshot.len() + 4, first.len() - 1, both.len() - 1] {
        let mut damaged = both.clone();
        damaged[index] ^= 1;
        bad.push(damaged);
    }
    for bytes in bad {
        fs::write(&head, &bytes).unwrap();
        assert!(load(&package, PROJECT, ACTOR).is_err());
        assert!(append(&package, PROJECT, ACTOR, &data).is_err());
        assert!(save(&package, PROJECT, ACTOR, &data).is_err());
        assert!(remove(&package, PROJECT, ACTOR).is_err());
        assert_eq!(fs::read(&head).unwrap(), bytes);
    }
    fs::write(&head, fresh).unwrap();
    check(&package, ACTOR, &initial);
}

#[test]
fn wal_rotates_to_a_snapshot_and_reclaims_only_retired_objects() {
    let (_dir, package, mut data) = fixture();
    let head = root(&package, ACTOR).join("manifest");
    save(&package, PROJECT, ACTOR, &data).unwrap();
    let snapshot = fs::read(&head).unwrap();
    let obsolete = part(&package, ACTOR, data.source.as_bytes());
    for i in 0..journal::INTERVAL {
        data.source = format!("transaction {i}");
        data.revision += 1;
        append(&package, PROJECT, ACTOR, &data).unwrap();
    }
    assert!(fs::read(&head).unwrap().starts_with(&snapshot));
    assert!(obsolete.exists());
    let mut next = data.clone();
    next.source.push_str(" rotated");
    next.revision += 1;
    append(&package, PROJECT, ACTOR, &next).unwrap();
    check(&package, ACTOR, &next);
    let rotated = fs::read(&head).unwrap();
    assert!(!rotated.starts_with(&snapshot));
    assert!(!obsolete.exists());
    fs::write(&head, &rotated[..rotated.len() - 1]).unwrap();
    check(&package, ACTOR, &data);
}

#[test]
fn wal_history_is_bounded_and_protected_like_the_draft() {
    let (_dir, package, mut data) = fixture();
    data.history = vec![9; PART + 3];
    append(&package, PROJECT, ACTOR, &data).unwrap();
    check(&package, ACTOR, &data);
    let tail = part(&package, ACTOR, &data.history[PART..]);
    fs::write(tail, b"changed").unwrap();
    assert!(load(&package, PROJECT, ACTOR).is_err());
    assert!(append(&package, PROJECT, ACTOR, &data).is_err());
    let scope = files::scope(&package, PROJECT, ACTOR).unwrap();
    let (mut manifest, _) = Manifest::plan(scope.clone(), &data).unwrap();
    manifest.history.bytes = MAX_HISTORY + 1;
    manifest.history.parts = vec!["a".repeat(64); (MAX_HISTORY as usize / PART) + 1];
    assert!(manifest.validate(&scope).is_err());
}

#[test]
fn wal_upgrades_a_kept_draft_without_history_on_the_first_append() {
    let (_dir, package, mut data) = fixture();
    save(&package, PROJECT, ACTOR, &data).unwrap();
    let head = root(&package, ACTOR).join("manifest");
    let scope = files::scope(&package, PROJECT, ACTOR).unwrap();
    let (manifest, _) = Manifest::plan(scope, &data).unwrap();
    let mut legacy = serde_json::to_value(manifest).unwrap();
    legacy.as_object_mut().unwrap().remove("history");
    let mut bytes = serde_json::to_vec(&legacy).unwrap();
    fs::write(&head, platform::protect(&mut bytes, true).unwrap()).unwrap();
    check(&package, ACTOR, &data);
    data.history = vec![4, 5];
    data.revision += 1;
    append(&package, PROJECT, ACTOR, &data).unwrap();
    check(&package, ACTOR, &data);
}

#[test]
fn wal_locations_are_explicit_local_and_confined_to_the_selected_root() {
    let (_dir, package, mut data) = fixture();
    let parent = package.parent().unwrap();
    let custom = parent.join("custom");
    fs::create_dir(&custom).unwrap();
    let internal = parent.join("private.veltopack.workspace");
    fs::create_dir(&internal).unwrap();
    let mut traversal = custom.as_os_str().to_owned();
    traversal.push(std::path::MAIN_SEPARATOR_STR);
    traversal.push("..");
    for root in [
        PathBuf::from("relative"),
        PathBuf::from(traversal),
        parent.join("missing"),
        parent.join("alternate:stream"),
        internal,
        package.clone(),
    ] {
        assert!(
            Location::Custom(root)
                .append(&package, PROJECT, ACTOR, &data)
                .is_err()
        );
    }
    let custom = Location::Custom(custom);
    custom.save(&package, PROJECT, ACTOR, &data).unwrap();
    let beside = Location::BesidePackage;
    assert!(beside.load(&package, PROJECT, ACTOR).unwrap().is_none());
    let mut other = data.clone();
    other.source = "beside".into();
    beside.append(&package, PROJECT, ACTOR, &other).unwrap();
    data.history.push(11);
    custom.append(&package, PROJECT, ACTOR, &data).unwrap();
    assert!(custom.load(&package, PROJECT, ACTOR).unwrap() == Some(data));
    assert!(load(&package, PROJECT, ACTOR).unwrap().is_none());
    custom.remove(&package, PROJECT, ACTOR).unwrap();
    assert!(beside.load(&package, PROJECT, ACTOR).unwrap() == Some(other));
    assert_eq!(fs::read(&package).unwrap(), b"opaque outer package");
}

#[cfg(target_os = "macos")]
#[test]
fn macos_private_draft_modes_are_enforced_at_every_location() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let (_dir, package, data) = fixture();
    let custom = tempfile::tempdir().unwrap();
    let custom = custom.path().canonicalize().unwrap();
    let scope = files::scope(&package, PROJECT, ACTOR).unwrap();
    for (location, parent) in [
        (Location::Local, local_root().unwrap()),
        (
            Location::BesidePackage,
            package.parent().unwrap().to_owned(),
        ),
        (Location::Custom(custom.clone()), custom),
    ] {
        location.append(&package, PROJECT, ACTOR, &data).unwrap();
        let root = parent.join("Velto/Drafts.v1").join(&scope);
        let manifest = fs::read(root.join("manifest")).unwrap();
        let source = fs::read(root.join(part_id(&scope, data.source.as_bytes()))).unwrap();
        assert!(
            !source
                .windows(data.source.len())
                .any(|s| s == data.source.as_bytes())
        );
        assert!(!manifest.windows(scope.len()).any(|s| s == scope.as_bytes()));
        for path in [
            parent.join("Velto"),
            parent.join("Velto/Drafts.v1"),
            root.clone(),
            root.join("lock"),
            root.join("manifest"),
            root.join(part_id(&scope, data.source.as_bytes())),
        ] {
            let mode = if path.is_dir() { 0o700 } else { 0o600 };
            assert_eq!(path.metadata().unwrap().mode() & 0o777, mode);
            fs::set_permissions(&path, fs::Permissions::from_mode(mode | 0o040)).unwrap();
            assert!(location.load(&package, PROJECT, ACTOR).is_err());
            assert!(location.append(&package, PROJECT, ACTOR, &data).is_err());
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(fs::read(root.join("manifest")).unwrap(), manifest);
        }
        assert!(location.load(&package, PROJECT, ACTOR).unwrap().as_ref() == Some(&data));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_swapping_a_pinned_draft_directory_cannot_redirect_publication_or_cleanup() {
    use std::os::unix::fs::DirBuilderExt;
    let (_dir, package, data) = fixture();
    save(&package, PROJECT, ACTOR, &data).unwrap();
    let root = root(&package, ACTOR);
    let moved = root.with_file_name("moved");
    let old = fs::read(root.join("manifest")).unwrap();
    let scope = files::scope(&package, PROJECT, ACTOR).unwrap();
    let store = files::Store::open(&Location::Local, &package, &scope, false)
        .unwrap()
        .unwrap();
    let part = part_id(&scope, data.source.as_bytes());
    assert!(
        store
            .publish(b"replacement", true, || {
                fs::rename(&root, &moved).unwrap();
                fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
                fs::write(root.join("manifest"), b"other manifest").unwrap();
                fs::write(root.join(&part), b"other data").unwrap();
                Ok(())
            })
            .is_err()
    );
    assert!(store.remove_head().is_err());
    store.cleanup([part.as_str()]);
    assert_eq!(fs::read(moved.join("manifest")).unwrap(), old);
    assert!(moved.join(&part).is_file());
    assert_eq!(fs::read(root.join("manifest")).unwrap(), b"other manifest");
    assert_eq!(fs::read(root.join(part)).unwrap(), b"other data");
}

#[cfg(target_os = "macos")]
#[test]
fn macos_journal_rechecks_each_part_before_replacing_the_manifest() {
    let (_dir, package, data) = fixture();
    save(&package, PROJECT, ACTOR, &data).unwrap();
    let scope = files::scope(&package, PROJECT, ACTOR).unwrap();
    let store = files::Store::open(&Location::Local, &package, &scope, false)
        .unwrap()
        .unwrap();
    let root = root(&package, ACTOR);
    let old = fs::read(root.join("manifest")).unwrap();
    let id = part_id(&scope, data.source.as_bytes());
    let (stamp, _) = store.read_part(&id, data.source.len()).unwrap();
    let path = root.join(&id);
    let held = root.join("held");
    fs::rename(&path, &held).unwrap();
    fs::copy(&held, &path).unwrap();
    // A byte-identical copy has a different identity, even with intact permissions.
    assert!(
        store
            .publish(b"new manifest", true, || store.verify_part(&id, &stamp))
            .is_err()
    );
    assert_eq!(fs::read(root.join("manifest")).unwrap(), old);
    let (stamp, _) = store.read_part(&id, data.source.len()).unwrap();
    fs::write(&path, b"short").unwrap();
    assert!(store.verify_part(&id, &stamp).is_err());
    assert_eq!(fs::read(root.join("manifest")).unwrap(), old);
}
