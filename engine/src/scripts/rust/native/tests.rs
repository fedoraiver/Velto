//! Exercise the transport without loading a library or running an extension.

fn deadline() -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(60)
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
#[test]
fn native_rejects_unsupported_hosts() {
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let error = super::run(&[], &[], &cancelled, deadline()).unwrap_err();
    assert!(error.contains("Windows x64"));
}

#[test]
fn native_validates_limits_and_dll_type_before_staging() {
    let mut image = [0u8; 0x80];
    image[..2].copy_from_slice(b"MZ");
    image[0x3c] = 0x40;
    image[0x40..0x46].copy_from_slice(b"PE\0\0\x64\x86");
    image[0x57] = 0x20;
    image[0x58..0x5a].copy_from_slice(&[0x0b, 0x02]);
    let max = 32 * 1024 * 1024;
    super::abi::validate_sizes(64 * 1024 * 1024, max).unwrap();
    assert!(super::abi::validate_sizes(image.len(), max + 1).is_err());
    super::abi::validate_dll(&image).unwrap();
    assert!(dylib(&image).is_err());
    assert!(super::abi::validate_dll(&image[..0x59]).is_err());
    for index in [0, 0x40, 0x44, 0x57, 0x59] {
        let mut invalid = image;
        invalid[index] = 0;
        assert!(super::abi::validate_dll(&invalid).is_err());
    }
    image[0x3c..0x40].fill(0xff);
    assert!(super::abi::validate_dll(&image).is_err());
    assert!(
        super::abi::validate_sizes(64 * 1024 * 1024 + 1, 1)
            .unwrap_err()
            .contains("64 MiB")
    );
}

fn dylib(image: &[u8]) -> Result<(), String> {
    crate::scripts::rust::Extension::validate_dylib(std::io::Cursor::new(image), image.len() as u64)
}

// Synthetic Mach-O header, build version and one import. No executable code.
fn header(import: &[u8]) -> Vec<u8> {
    let mut bytes: Vec<u8> = [
        0xfeed_facfu32,
        0x0100_000c,
        0,
        6,
        2,
        88,
        0,
        0,
        0x32,
        24,
        1,
        0,
        0,
        0,
        0x0c,
        64,
        24,
        0,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    bytes.extend_from_slice(import);
    bytes.resize(120, 0);
    bytes
}

#[test]
fn native_macho_requires_a_bounded_mac_arm64_dylib() {
    let image = header(b"/usr/lib/libSystem.B.dylib");
    dylib(&image).unwrap();
    assert!(super::abi::validate_dll(&image).is_err());
    for len in 0..image.len() {
        assert!(dylib(&image[..len]).is_err());
    }
    for (offset, word) in [
        (0, 0xcafe_babeu32),
        (4, 0x0100_0007),
        (8, 2),
        (12, 2),
        (12, 8),
        (16, 1),
        (16, u32::MAX),
        (20, u32::MAX),
        (32, 0x25),
        (36, 16),
        (36, 23),
        (40, 2),
        (52, 1),
        (56, 0x32),
        (60, 0),
        (60, u32::MAX),
        (64, 23),
        (64, 64),
    ] {
        let mut invalid = image.clone();
        invalid[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
        assert!(dylib(&invalid).is_err(), "offset {offset}, value {word}");
    }
}

#[test]
fn native_macho_rejects_unreviewed_dependency_paths() {
    for path in [
        &b"@rpath/extra.dylib"[..],
        b"@loader_path/extra.dylib",
        b"/usr/lib/../local/lib/extra.dylib",
        b"/System/LibraryExtra/extra.dylib",
        b"/usr/lib/0123456789012345678901234567890",
    ] {
        assert!(
            dylib(&header(path))
                .unwrap_err()
                .contains("system libraries")
        );
    }
    for kind in [0x0cu32, 0x8000_0018, 0x8000_001f, 0x20, 0x8000_0023] {
        let mut image = header(b"local.dylib");
        image[56..60].copy_from_slice(&kind.to_le_bytes());
        assert!(dylib(&image).is_err());
    }
}

#[test]
fn native_passes_raw_bytes_and_bounds_the_reply() {
    unsafe extern "C" fn respond(
        input: *const u8,
        len: u32,
        output: *mut u8,
        capacity: u32,
    ) -> u32 {
        // SAFETY: Only the bounded host invocation below calls this fixture.
        let bytes = unsafe { std::slice::from_raw_parts(input, len as usize) };
        match bytes {
            b"empty" => 0,
            b"overflow" => capacity + 1,
            b"full" => capacity,
            _ if len <= capacity => {
                // SAFETY: The disjoint output has room for all input bytes.
                unsafe { std::ptr::copy_nonoverlapping(input, output, len as usize) };
                len
            }
            _ => 0,
        }
    }

    let cancelled = std::sync::atomic::AtomicBool::new(false);
    // SAFETY: The fixture is synchronous, bounded and retains no pointers.
    let call =
        |request: &[u8]| unsafe { super::abi::invoke(respond, request, &cancelled, deadline()) };
    assert_eq!(call(b"\xff\0{}").unwrap(), b"\xff\0{}");
    assert_eq!(call(b"full").unwrap().len(), 1024 * 1024);
    assert!(call(b"empty").is_err());
    assert!(call(b"overflow").is_err());
}

#[test]
fn native_skips_expired_calls_and_discards_late_results() {
    use std::sync::atomic::{AtomicBool, Ordering};

    static CANCELLED: AtomicBool = AtomicBool::new(false);
    static CALLED: AtomicBool = AtomicBool::new(false);
    unsafe extern "C" fn cancel(_: *const u8, _: u32, _: *mut u8, _: u32) -> u32 {
        CALLED.store(true, Ordering::Relaxed);
        CANCELLED.store(true, Ordering::Relaxed);
        1
    }

    // SAFETY: The fixture only sets flags and returns synchronously.
    let call = |until| unsafe { super::abi::invoke(cancel, b"{}", &CANCELLED, until) };
    assert_eq!(
        call(std::time::Instant::now()).unwrap_err(),
        "Script timed out."
    );
    assert!(!CALLED.load(Ordering::Relaxed));
    assert_eq!(call(deadline()).unwrap_err(), "Script cancelled.");
    assert!(CALLED.swap(false, Ordering::Relaxed));
    assert_eq!(call(deadline()).unwrap_err(), "Script cancelled.");
    assert!(!CALLED.load(Ordering::Relaxed));
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn native_snapshot_rechecks_pins_and_cleans_each_copy() {
    use super::windows::Snapshot;

    let mut data = vec![0x42; 16385];
    let first = Snapshot::stage(&data).unwrap();
    let second = Snapshot::stage(&data).unwrap();
    let path = first.path.to_path_buf();
    assert_ne!(path.parent(), second.path.parent());
    assert_ne!(path.file_name(), second.path.file_name());
    assert_eq!(std::fs::read(&path).unwrap(), data);
    assert!(std::fs::File::options().write(true).open(&path).is_err());
    assert!(std::fs::remove_file(&path).is_err());
    assert!(Snapshot::verify(&path, &data[..16384]).is_err());
    data[16384] ^= 1;
    assert!(Snapshot::verify(&path, &data).is_err());
    drop(first);
    assert!(!path.try_exists().unwrap());
    assert!(!path.parent().unwrap().try_exists().unwrap());
    assert!(second.path.try_exists().unwrap());
}
