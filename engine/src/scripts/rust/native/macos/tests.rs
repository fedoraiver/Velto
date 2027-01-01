//! Only inert bytes and synthetic mapping records. No dyld calls.
use super::{Snapshot, matches_mapping};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::Path,
};

fn mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[test]
fn native_macos_rejects_cancelled_expired_and_foreign_calls_before_staging() {
    use std::{
        sync::atomic::AtomicBool,
        time::{Duration, Instant},
    };

    let call = |stop, deadline| {
        super::super::run(b"MZ", b"{}", &AtomicBool::new(stop), deadline).unwrap_err()
    };
    let now = Instant::now();
    let later = now + Duration::from_secs(60);
    assert_eq!(call(true, later), "Script cancelled.");
    assert_eq!(call(false, now), "Script timed out.");
    assert!(call(false, later).contains("Mach-O"));
}

#[test]
fn native_macos_rechecks_the_entire_private_copy_and_cleans_on_cancel() {
    let data = vec![42; 16385];
    let first = Snapshot::stage(&data).unwrap();
    let second = Snapshot::stage(&data).unwrap();
    let path = first.path.clone();
    let parent = path.parent().unwrap();
    assert_ne!(Some(parent), second.path.parent());
    assert_ne!(path.file_name(), second.path.file_name());
    assert_eq!(path.extension().unwrap(), "dylib");
    assert_eq!(parent.metadata().unwrap().mode() & 0o777, 0o500);
    assert_eq!(first.identity().unwrap().mode() & 0o777, 0o500);
    first.verify(|| Ok(())).unwrap();
    let cancel = || Err("Script cancelled.".into());
    assert_eq!(first.verify(cancel).unwrap_err(), "Script cancelled.");

    mode(&path, 0o600);
    assert!(first.identity().is_err());
    let mut changed = data.clone();
    changed[16384] ^= 1;
    fs::write(&path, changed).unwrap();
    mode(&path, 0o500);
    assert!(
        first
            .verify(|| Ok(()))
            .unwrap_err()
            .contains("bytes changed")
    );
    drop(first);
    assert!(!parent.try_exists().unwrap());
    second.verify(|| Ok(())).unwrap();
}

#[test]
fn native_macos_rejects_links_and_preserves_an_unexpected_replacement() {
    let image = b"inert snapshot";
    let snapshot = Snapshot::stage(image).unwrap();
    let path = snapshot.path.clone();
    let parent = path.parent().unwrap();
    let saved = parent.join("saved");
    mode(parent, 0o700);
    fs::hard_link(&path, &saved).unwrap();
    mode(parent, 0o500);
    assert!(snapshot.identity().is_err());

    mode(parent, 0o700);
    fs::remove_file(&path).unwrap();
    symlink(&saved, &path).unwrap();
    mode(parent, 0o500);
    assert!(snapshot.identity().is_err());

    mode(parent, 0o700);
    fs::remove_file(&path).unwrap();
    fs::remove_file(&saved).unwrap();
    fs::write(&path, image).unwrap();
    mode(&path, 0o500);
    mode(parent, 0o500);
    assert!(snapshot.verify(|| Ok(())).is_err());
    drop(snapshot);
    assert_eq!(fs::read(&path).unwrap(), image);
    mode(parent, 0o700);
    fs::remove_file(path.as_path()).unwrap();
    fs::remove_dir(parent).unwrap();
}

#[test]
fn native_macos_requires_executable_code_in_the_pinned_file() {
    let file = tempfile::tempfile().unwrap().metadata().unwrap();
    // SAFETY: A synthetic proc_regionwithpathinfo consists only of integer fields.
    let mut region: libc::proc_regionwithpathinfo = unsafe { std::mem::zeroed() };
    region.prp_vip.vip_vi.vi_stat.vst_dev = file.dev() as u32;
    region.prp_vip.vip_vi.vi_stat.vst_ino = file.ino();
    region.prp_prinfo.pri_address = 0x1000;
    region.prp_prinfo.pri_size = 0x1000;
    region.prp_prinfo.pri_protection = libc::VM_PROT_EXECUTE as u32;
    assert!(matches_mapping(0x1004, &file, &region));
    for bad in [0xffc, 0x1001, 0x2000, u64::MAX] {
        assert!(!matches_mapping(bad, &file, &region));
    }
    region.prp_vip.vip_vi.vi_stat.vst_ino ^= 1;
    assert!(!matches_mapping(0x1004, &file, &region));
    region.prp_vip.vip_vi.vi_stat.vst_ino ^= 1;
    region.prp_vip.vip_vi.vi_stat.vst_dev ^= 1;
    assert!(!matches_mapping(0x1004, &file, &region));
    region.prp_vip.vip_vi.vi_stat.vst_dev ^= 1;
    region.prp_prinfo.pri_protection |= libc::VM_PROT_WRITE as u32;
    assert!(!matches_mapping(0x1004, &file, &region));
    region.prp_prinfo.pri_protection = libc::VM_PROT_READ as u32;
    assert!(!matches_mapping(0x1004, &file, &region));
}
