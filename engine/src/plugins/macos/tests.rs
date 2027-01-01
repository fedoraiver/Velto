//! Synthetic headers and byte arrays only. No loadable images or native calls.
use super::*;
use std::os::unix::fs::symlink;

pub(in crate::plugins) fn thin(exports: &[&[u8]]) -> Vec<u8> {
    // A tiny flat export trie. All offsets fit in a single ULEB byte.
    let mut trie = vec![0, exports.len() as u8];
    let mut patches = Vec::new();
    for name in exports {
        trie.push(b'_');
        trie.extend_from_slice(name);
        trie.push(0);
        patches.push(trie.len());
        trie.push(0);
    }
    for patch in patches {
        assert!(trie.len() < 128);
        trie[patch] = trie.len() as u8;
        trie.extend_from_slice(&[3, 0, 0x80, 2, 0]); // direct function at 256
    }
    let mut bytes = vec![0; 512];
    for (at, value) in [
        (0, 0xfeed_facfu32),
        (4, 0x0100_000c),
        (12, 8),
        (16, 3),
        (20, 112),
        (32, 0x19),
        (36, 72),
        (64, 512),
        (80, 512),
        (92, 5),
        (104, 0x32),
        (108, 24),
        (112, 1),
        (128, 0x8000_0033),
        (132, 16),
        (136, 288),
        (140, trie.len() as u32),
    ] {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[288..288 + trie.len()].copy_from_slice(&trie);
    bytes
}

fn plist(name: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>CFBundleExecutable</key><string>{name}</string></dict></plist>"#
    )
}

pub(in crate::plugins) fn bundle(path: &Path) -> PathBuf {
    let contents = path.join("Contents");
    let file = contents.join("MacOS/Processor");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(contents.join("Info.plist"), plist("Processor")).unwrap();
    fs::write(&file, thin(&[b"VSTPluginMain"])).unwrap();
    file
}

#[test]
fn macos_paths_and_formats_are_scoped_without_directory_access() {
    use PluginFormat::*;
    let paths = search_paths(
        Some("/Users/mix".into()),
        Some("/extra:relative::/extra:/Library/Audio/Plug-Ins/CLAP".into()),
    );
    assert_eq!(paths.len(), 7);
    assert_eq!(
        paths[0],
        ("/Users/mix/Library/Audio/Plug-Ins/VST3".into(), Vst3)
    );
    assert_eq!(paths[5], ("/Library/Audio/Plug-Ins/VST".into(), Vst2));
    assert_eq!(paths[6], ("/extra".into(), Clap));
    for (path, format) in [("/fx.VsT", Vst2), ("/fx.vst3", Vst3), ("/fx.clap", Clap)] {
        assert_eq!(discovery::module_format(Path::new(path)), Ok(format));
    }
    for path in ["relative.vst", "/fx.dll", "/fx.vst2", "/fx.component"] {
        assert!(discovery::module_format(Path::new(path)).is_err());
    }
}

#[test]
fn macos_bundle_discovery_pins_the_payload_and_stops_at_other_formats() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let cache = Cache(root.join("cache"));
    let path = root.join("Synth.VsT");
    let binary = bundle(&path);
    bundle(&path.join("Contents/hidden.vst3"));
    bundle(&root.join("One.clap"));
    bundle(&root.join("Two.vst3"));
    fs::write(root.join("Other.dll"), b"MZ").unwrap();
    fs::write(root.join("Windows.clap"), b"MZ").unwrap();
    let roots =
        [PluginFormat::Vst2, PluginFormat::Vst3, PluginFormat::Clap].map(|f| (root.clone(), f));
    let catalog = discovery::discover(&roots, &cache);
    assert_eq!(catalog.modules.len(), 4);
    let module = &catalog.modules[0];
    assert_eq!(module.path, path.to_str().unwrap());
    assert_eq!(
        module.id,
        format!("{:x}", Sha256::digest(module.path.as_bytes()))
    );
    assert!(catalog.modules[3].fingerprint.is_none());
    let (actual, pin, hash) = open_binary(&path).unwrap();
    assert_eq!(actual, binary);
    assert_eq!(pin.vst2_entry, Some(c"VSTPluginMain"));
    assert_eq!(
        hash,
        format!("{:x}", Sha256::digest(fs::read(&binary).unwrap()))
    );
    assert_eq!(module.fingerprint.as_ref(), Some(&hash));
    assert!(pin.check(&path).is_ok());
    fs::rename(&binary, binary.with_file_name("Old")).unwrap();
    fs::write(&binary, thin(&[b"main_macho"])).unwrap();
    assert!(pin.check(&path).is_err());
    assert_eq!(
        open_binary(&path).unwrap().1.vst2_entry,
        Some(c"main_macho")
    );
    let mut stale = module.clone();
    assert!(
        scan_controlled(
            &mut stale,
            &cache,
            hash,
            &Cancellation::default(),
            |_, _| panic!("stale scan")
        )
        .is_err()
    );
    assert!(stale.fingerprint.is_none());
    assert!(!cache.0.exists());
    fs::write(&binary, thin(&[b"main", b"VSTPluginMain2"])).unwrap();
    assert!(open_binary(&path).is_err());
}

#[test]
fn macos_plist_and_symlinks_cannot_redirect_the_executable() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("Effect.vst3");
    let file = bundle(&path);
    for bad in ["", ".", "..", "/tmp/x", "../escape", "a/b", "a:b", "a\\b"] {
        assert!(cf::executable(plist(bad).as_bytes()).is_err());
    }
    assert!(cf::executable(b"not a property list").is_err());
    let alias = root.join("Alias.vst3");
    symlink(&path, &alias).unwrap();
    assert!(open_binary(&alias).is_err());
    let other = root.join("Other");
    fs::rename(&file, &other).unwrap();
    symlink(&other, file).unwrap();
    assert!(open_binary(&path).is_err());
    let contents = path.join("Contents");
    fs::rename(contents.join("MacOS"), contents.join("Linked")).unwrap();
    symlink(contents.join("Linked"), contents.join("MacOS")).unwrap();
    assert!(open_binary(&path).is_err());
}

#[test]
fn macos_thin_and_universal_images_require_a_bounded_native_slice() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Echo.clap");
    let file = bundle(&path);
    let accepts = |bytes: &[u8]| {
        fs::write(&file, bytes).unwrap();
        open_binary(&path).is_ok()
    };
    let thin = thin(&[]);
    assert!(accepts(&thin));
    for (offset, value) in [
        (0, 0x5a4du32),
        (4, 0x0100_0007),
        (8, 2),
        (12, 2),
        (16, u32::MAX),
        (20, u32::MAX),
        (36, 0),
        (64, 511),
        (96, 1),
        (112, 2),
        (136, u32::MAX),
    ] {
        let mut bytes = thin.clone();
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(!accepts(&bytes), "{offset}");
    }
    for wide in [false, true] {
        let mut bytes = vec![0; 4096];
        let magic = if wide { 0xcafe_babfu32 } else { 0xcafe_babe };
        bytes[..4].copy_from_slice(&magic.to_be_bytes());
        bytes[4..8].copy_from_slice(&1u32.to_be_bytes());
        bytes[8..12].copy_from_slice(&0x0100_000cu32.to_be_bytes());
        let at = if wide { 20 } else { 16 };
        let length = if wide { 28 } else { 20 };
        bytes[at..at + 4].copy_from_slice(&4096u32.to_be_bytes());
        bytes[length..length + 4].copy_from_slice(&512u32.to_be_bytes());
        bytes.extend_from_slice(&thin);
        assert!(accepts(&bytes));
        assert!(!accepts(&bytes[..bytes.len() - 1]));
        bytes[4096 + 4] = 7;
        assert!(!accepts(&bytes));
        bytes[at..at + 4].fill(0xff);
        assert!(!accepts(&bytes));
    }
}

#[test]
fn macos_vst2_loader_uses_only_the_verified_direct_export() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Echo.vst");
    let file = bundle(&path);
    let mut bytes = thin(&[b"VSTPluginMain", b"main_macho"]);
    let first = bytes[288 + 2 + 1 + b"VSTPluginMain".len() + 1] as usize;
    bytes[288 + first + 1] = 8; // EXPORT_SYMBOL_FLAGS_REEXPORT
    fs::write(&file, &bytes).unwrap();
    assert_eq!(
        open_binary(&path).unwrap().1.vst2_entry,
        Some(c"main_macho")
    );
    bytes[288 + first + 5 + 1] = 16; // EXPORT_SYMBOL_FLAGS_STUB_AND_RESOLVER
    fs::write(&file, &bytes).unwrap();
    assert!(open_binary(&path).is_err());
    bytes[288 + first + 1] = 0;
    for (low, high) in [(0x84, 0), (0x81, 2)] {
        // Reject executable header bytes and unaligned arm64 addresses.
        bytes[288 + first + 2..288 + first + 4].copy_from_slice(&[low, high]);
        fs::write(&file, &bytes).unwrap();
        assert!(open_binary(&path).is_err());
    }
}

#[test]
fn macos_scan_rejects_redirected_claims_and_replacement_before_cache_commit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let cache = Cache(root.join("cache"));
    let path = root.join("One.clap");
    let binary = bundle(&path);
    let other = root.join("Two.clap");
    bundle(&other);
    let catalog = discovery::discover(&[(root, PluginFormat::Clap)], &cache);
    let module = &catalog.modules[0];
    let hash = module.fingerprint.clone().unwrap();
    assert_eq!(module.fingerprint, catalog.modules[1].fingerprint);
    for mut redirected in [
        PluginModule {
            path: other.to_str().unwrap().into(),
            ..module.clone()
        },
        PluginModule {
            format: PluginFormat::Vst3,
            ..module.clone()
        },
    ] {
        assert!(
            scan_controlled(
                &mut redirected,
                &cache,
                hash.clone(),
                &Cancellation::default(),
                |_, _| panic!("redirected authorization")
            )
            .is_err()
        );
        assert!(redirected.fingerprint.is_none());
    }
    let mut stale = module.clone();
    let result = scan_controlled(
        &mut stale,
        &cache,
        hash,
        &Cancellation::default(),
        |approved, _| {
            assert_eq!(approved, path);
            fs::rename(&binary, binary.with_file_name("Old")).unwrap();
            fs::write(&binary, thin(&[b"VSTPluginMain"])).unwrap();
            Ok(Scan {
                classes: vec![],
                discardable: false,
            })
            .into()
        },
    );
    assert!(result.unwrap_err().contains("changed during scan"));
    assert!(stale.fingerprint.is_none());
    assert!(!cache.0.exists());
}

#[test]
fn macos_approval_is_per_module_even_with_identical_executables() {
    use Requester::Client;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("test-bundles");
    bundle(&root.join("A.vst3"));
    bundle(&root.join("B.vst3"));
    let settings = SettingsStore::open(dir.path().join("settings.json"));
    let mut manager = Manager {
        mock_probe: Some(|path, _| {
            assert!(path.ends_with("A.vst3"));
            Ok(Scan {
                classes: vec![],
                discardable: false,
            })
        }),
        ..Default::default()
    };
    manager.set_roots(vec![(root, PluginFormat::Vst3)]);
    manager.start(None, Client("cli"), &settings).unwrap();
    super::super::tests::finish(&mut manager);
    let modules = &manager.catalog.modules;
    assert_eq!(modules.len(), 2);
    assert_eq!(modules[0].fingerprint, modules[1].fingerprint);
    assert_ne!(modules[0].id, modules[1].id);
    let requests = [0, 1].map(|i| {
        (
            modules[i].id.clone(),
            modules[i].fingerprint.clone().unwrap(),
        )
    });
    for (index, request) in requests.into_iter().enumerate() {
        manager
            .start_with(
                Some(request),
                Client("cli"),
                &settings,
                Vec::new,
                |_, module| Path::new(&module.unwrap().path).ends_with("A.vst3"),
            )
            .unwrap();
        super::super::tests::finish(&mut manager);
        assert_eq!(manager.catalog.modules[0].source, PluginSource::Factory);
        assert_eq!(manager.catalog.modules[1].source, PluginSource::File);
        assert_eq!(manager.catalog.error.is_some(), index == 1);
    }
    assert_eq!(
        manager.catalog.error.as_deref(),
        Some("Local permission was not granted")
    );
}

#[test]
fn macos_universal_selects_only_a_unique_nonoverlapping_arm64_slice() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Synth.vst");
    let file = bundle(&path);
    let mut bytes = vec![0u8; 8192];
    for (at, value) in [
        (0, 0xcafe_babeu32),
        (4, 2),
        (8, 0x0100_0007),
        (12, 3),
        (16, 4096),
        (20, 512),
        (24, 12),
        (28, 0x0100_000c),
        (36, 8192),
        (40, 512),
        (44, 12),
    ] {
        bytes[at..at + 4].copy_from_slice(&value.to_be_bytes());
    }
    let mut intel = thin(&[b"VSTPluginMain"]);
    intel[4] = 7;
    intel[8] = 3;
    bytes[4096..4608].copy_from_slice(&intel);
    bytes.extend_from_slice(&thin(&[b"main_macho"]));
    fs::write(&file, &bytes).unwrap();
    assert_eq!(
        open_binary(&path).unwrap().1.vst2_entry,
        Some(c"main_macho")
    );
    for (at, value) in [(36, 4096u32), (36, 8191), (28, 0x0100_0007)] {
        let mut invalid = bytes.clone();
        invalid[at..at + 4].copy_from_slice(&value.to_be_bytes());
        fs::write(&file, invalid).unwrap();
        assert!(open_binary(&path).is_err());
    }
    bytes.copy_within(28..36, 8);
    fs::write(&file, bytes).unwrap();
    assert!(open_binary(&path).is_err());
}
