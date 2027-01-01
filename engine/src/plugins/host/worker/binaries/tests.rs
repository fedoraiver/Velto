//! Synthetic headers only. No module is loaded, scanned or initialized.
use super::*;
use sha2::{Digest, Sha256};
use std::{cell::Cell, fs, io::Seek};

fn image(last: u8) -> [u8; 96] {
    let mut bytes = [0; 96];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60] = 64;
    bytes[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    bytes[87..90].copy_from_slice(&[0x20, 11, 2]);
    bytes[95] = last;
    bytes
}

fn device(path: &Path, slot: usize, content: u8) -> Device {
    Device {
        format: PluginFormat::Vst3,
        buses: Default::default(),
        instance: format!("effect{slot}"),
        class_id: format!("{:032X}", slot + 1),
        module_id: format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes())),
        fingerprint: format!("{:x}", Sha256::digest(image(content))),
        path: path.to_str().unwrap().into(),
        slot: format!("slot{slot}"),
        position: slot,
        state: None,
    }
}

#[derive(Default)]
struct Counts {
    passes: usize,
    hashed_bytes: u64,
}

impl Counts {
    fn verify<'a>(
        &mut self,
        devices: &'a [Device],
        identify: impl Fn(&File) -> Option<Identity>,
    ) -> Result<Binaries<'a>, String> {
        Binaries::verify_with(devices, identify, |path, file| {
            self.passes += 1;
            let digest = discovery::fingerprint_binary(path, file)?;
            // SHA-256 reads from byte zero to EOF after the PE checks.
            self.hashed_bytes += file.stream_position()?;
            Ok(digest)
        })
    }
}

#[test]
fn repeated_slots_hash_once_per_pinned_image_per_launch() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let a = root.join("a").join("Same.vst3");
    let b = root.join("b").join("Same.vst3");
    for path in [&a, &b] {
        fs::create_dir(path.parent().unwrap()).unwrap();
        fs::write(path, image(0)).unwrap();
    }
    let devices = [
        device(&a, 0, 0),
        device(&b, 1, 0),
        device(&a, 2, 0),
        device(&a, 3, 0),
    ];
    let mut counts = Counts::default();
    for launch in 1..=2 {
        let verified = counts.verify(&devices, identity).unwrap();
        let (images, _parents) = verified.bind(&devices).unwrap();
        let passes = if images[0].id.is_some() { 2 } else { 4 };
        assert_eq!(counts.passes, launch * passes);
        assert_eq!(counts.hashed_bytes, counts.passes as u64 * 96);
        assert_eq!(images.len(), devices.len());
        for (binary, device) in images.iter().zip(&devices) {
            binary.before_load(device).unwrap();
            assert_eq!(binary.path, Path::new(&device.path));
        }
        // Equal names and bytes in two directories are not interchangeable.
        assert!(images[0].confirm(&b).is_err());
        assert!(images[0].loaded(std::ptr::null_mut()).is_err());
    }
}

#[test]
fn missing_or_different_file_identity_forces_a_fresh_pass() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Test.vst3");
    fs::write(&path, image(0)).unwrap();
    let devices: Vec<_> = (0..4).map(|slot| device(&path, slot, 0)).collect();
    let keys = [
        Some(Identity(1, [1; 16])),
        Some(Identity(2, [1; 16])),
        Some(Identity(2, [2; 16])),
        None,
    ];
    let calls = Cell::new(0);
    let mut counts = Counts::default();
    counts
        .verify(&devices, |_| {
            let index = calls.get();
            calls.set(index + 1);
            keys[index]
        })
        .unwrap();
    assert_eq!((counts.passes, counts.hashed_bytes), (4, 384));
    counts.verify(&devices, |_| None).unwrap();
    assert_eq!((counts.passes, counts.hashed_bytes), (8, 768));
}

#[test]
fn matching_spelling_cannot_override_a_different_live_file_id() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let a = root.join("A.clap");
    let b = root.join("B.clap");
    for path in [&a, &b] {
        fs::write(path, image(0)).unwrap();
    }
    let mut device = device(&a, 0, 0);
    device.format = PluginFormat::Clap;
    device.class_id = "local.fixture".into();
    let devices = [device];
    let (mut images, _parents) = Binaries::verify(&devices).unwrap().bind(&devices).unwrap();
    let binary = &mut images[0];
    // Model a name resolving to a different file while the original pin lives.
    // The two files deliberately have equal lengths, headers and digests.
    binary.path = b.clone();
    if binary.id.is_some() && identity(&File::open(&b).unwrap()).is_some() {
        assert!(binary.confirm(&b).is_err());
    }
}

#[test]
fn a_hit_still_checks_each_approval_and_rejects_a_changed_or_withdrawn_selection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Test.vst3");
    fs::write(&path, image(0)).unwrap();
    let mut devices = [device(&path, 0, 0), device(&path, 1, 1)];
    let mut counts = Counts::default();
    let result = counts.verify(&devices, |_| Some(Identity(1, [1; 16])));
    assert_eq!(result.err().as_deref(), Some(CHANGED));
    assert_eq!((counts.passes, counts.hashed_bytes), (1, 96));

    devices[1] = device(&path, 1, 0);
    let verify = || Binaries::verify(&devices).unwrap();
    assert!(verify().bind(&devices[..1]).is_err());
    let mut changed = devices.clone();
    changed[0].fingerprint = "0".repeat(64);
    assert!(verify().bind(&changed).is_err());
    changed = devices.clone();
    changed.swap(0, 1);
    assert!(verify().bind(&changed).is_err());
    changed = devices.clone();
    changed[1].class_id = "F".repeat(32);
    assert!(verify().bind(&changed).is_err());
}

#[test]
fn locked_package_rejects_writers_and_rechecks_after_same_size_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().canonicalize().unwrap().join("Bundle.vst3");
    let arch = package.join("Contents").join("x86_64-win");
    fs::create_dir_all(&arch).unwrap();
    let path = arch.join("Bundle.vst3");
    fs::write(&path, image(0)).unwrap();
    let modified = path.metadata().unwrap().modified().unwrap();
    let devices = [device(&package, 0, 0), device(&package, 1, 0)];
    let writer = File::options().write(true).open(&path).unwrap();
    assert!(Binaries::verify(&devices).is_err());
    drop(writer);
    let verified = Binaries::verify(&devices).unwrap();
    let (images, parents) = verified.bind(&devices).unwrap();
    assert_eq!(images[0].path, path);
    images[0].before_load(&devices[0]).unwrap();
    assert!(File::options().write(true).open(&path).is_err());
    assert!(fs::rename(&path, arch.join("Old.vst3")).is_err());
    assert!(fs::rename(&arch, package.join("Moved")).is_err());
    // The grant covers the primary image only. No dependency is trusted or
    // fingerprinted as a side effect of a hit.
    let adjacent = arch.join("Support.dll");
    fs::write(&adjacent, image(1)).unwrap();
    assert!(images[1].confirm(&adjacent).is_err());
    drop(parents);
    assert!(File::options().write(true).open(&path).is_err());
    drop(images);

    fs::rename(&path, arch.join("Old.vst3")).unwrap();
    fs::write(&path, image(1)).unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert_eq!(Binaries::verify(&devices).err().as_deref(), Some(CHANGED));
}

#[test]
fn a_valid_slot_cannot_skip_the_next_format_or_vst2_export_check() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Test.vst3");
    fs::write(&path, image(0)).unwrap();
    let mut devices = [device(&path, 0, 0), device(&path, 1, 0)];
    devices[1].format = PluginFormat::Vst2;
    assert!(Binaries::verify(&devices).is_err());
    let dll = path.with_extension("dll");
    fs::hard_link(&path, &dll).unwrap();
    devices[1].path = dll.to_str().unwrap().into();
    let mut counts = Counts::default();
    assert!(counts.verify(&devices, identity).is_err());
    assert_eq!(counts.passes, 2);
}
