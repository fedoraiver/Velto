//! Use temporary homes only. Exercise the same file and Security.framework
//! operations as production without looking up or modifying the login account.
use super::*;
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
};

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let root = storage(&home, false).unwrap();
    (temp, root)
}

#[test]
fn account_protection_reopens_and_authenticates_private_records() {
    let (one, root) = fixture();
    let (_two, other) = fixture();
    let data = vec![0x63; 4 * 1024 * 1024 + 64];
    let mut record = protect_at(&root, &data, true).unwrap();
    assert!(record.len() > data.len() && record.len() <= data.len() + 4096);
    let reopened = storage(&one.path().canonicalize().unwrap(), false).unwrap();
    assert_eq!(protect_at(&reopened, &record, false).unwrap(), data);
    assert!(protect_at(&other, &record, false).is_err());
    assert!(!other.join(KEY).exists());
    protect_at(&other, b"separate account", true).unwrap();
    assert!(protect_at(&other, &record, false).is_err());
    *record.last_mut().unwrap() ^= 1;
    assert!(protect_at(&root, &record, false).is_err());
    assert!(protect_at(&root, &record[..16], false).is_err());
}

#[test]
fn concurrent_first_writers_reopen_the_same_account_key() {
    let (_temp, root) = fixture();
    let records = std::thread::scope(|scope| {
        let writers = (0..4)
            .map(|_| scope.spawn(|| protect_at(&root, b"draft", true).unwrap()))
            .collect::<Vec<_>>();
        writers
            .into_iter()
            .map(|w| w.join().unwrap())
            .collect::<Vec<_>>()
    });
    for bytes in &records {
        assert_eq!(protect_at(&root, bytes, false).unwrap(), b"draft");
    }
    assert_ne!(records[0], records[1]);
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
}

#[test]
fn account_key_refuses_links_permission_changes_and_corruption() {
    let (temp, root) = fixture();
    let key = root.join(KEY);
    let bytes = protect_at(&root, b"private", true).unwrap();
    assert_eq!(key.metadata().unwrap().mode() & 0o777, 0o600);
    let alias = temp.path().join("copy");
    fs::hard_link(&key, &alias).unwrap();
    assert!(protect_at(&root, &bytes, false).is_err());
    fs::remove_file(&alias).unwrap();
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(protect_at(&root, b"private", true).is_err());
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    fs::rename(&key, &alias).unwrap();
    symlink(&alias, &key).unwrap();
    assert!(protect_at(&root, &bytes, false).is_err());
    fs::remove_file(&key).unwrap();
    fs::rename(alias, &key).unwrap();
    assert_eq!(protect_at(&root, &bytes, false).unwrap(), b"private");
    fs::write(&key, b"damaged").unwrap();
    assert!(protect_at(&root, b"private", true).is_err());
    assert_eq!(fs::read(key).unwrap(), b"damaged");
}

#[test]
fn account_storage_rejects_a_public_or_redirected_velto_directory() {
    let (temp, root) = fixture();
    let home = temp.path().canonicalize().unwrap();
    let other = tempfile::tempdir().unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(storage(&home, false).is_err());
    fs::remove_dir(&root).unwrap();
    symlink(other.path(), &root).unwrap();
    assert!(storage(&home, false).is_err());
    assert!(history_directory(Some(&home)).is_err());
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
}

#[test]
fn realtime_lease_is_nonblocking_private_and_does_not_create_on_status() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    assert!(realtime_at(&home, false).unwrap().is_none());
    assert!(!home.join("Library").exists());
    let lease = realtime_at(&home, true).unwrap().unwrap();
    let root = storage(&home, false).unwrap();
    let path = root.join("Realtime.v1.lock");
    let id = lease.metadata().unwrap().ino();
    assert_eq!(path.metadata().unwrap().ino(), id);
    for acquire in [false, true] {
        assert_eq!(
            realtime_at(&home, acquire).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
    }
    drop(lease);
    assert!(realtime_at(&home, false).unwrap().is_none());
    assert_eq!(
        realtime_at(&home, true)
            .unwrap()
            .unwrap()
            .metadata()
            .unwrap()
            .ino(),
        id
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(realtime_at(&home, true).is_err());
    fs::rename(&path, root.join("kept")).unwrap();
    symlink("kept", &path).unwrap();
    assert!(realtime_at(&home, false).is_err());
    assert!(realtime_at(&home, true).is_err());
    fs::remove_file(&path).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(realtime_at(&home, false).is_err());
    assert!(realtime_at(&home, true).is_err());
    assert!(!path.exists());
}
