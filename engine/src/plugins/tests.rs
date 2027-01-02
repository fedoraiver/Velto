mod cache;
mod comments;
mod scan_reports;
use super::*;
use Requester::{Client, Desktop};
use std::{
    fs,
    time::{Duration, Instant},
};

pub(super) const CID: &str = "00112233445566778899AABBCCDDEEFF";

fn scan_one(
    module: &mut PluginModule,
    cache: &Cache,
    fingerprint: String,
    probe: impl FnOnce(&Path, &str) -> Result<Scan, String>,
) -> Result<(), String> {
    scan_controlled(
        module,
        cache,
        fingerprint,
        &Cancellation::default(),
        |path, hash| probe(path, hash).into(),
    )
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub(super) fn stub(path: &Path) {
    let mut bytes = [0u8; 96];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60] = 64;
    bytes[64..70].copy_from_slice(b"PE\0\0\x64\x86");
    bytes[87..90].copy_from_slice(&[0x20, 11, 2]);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

// File bytes only. The export tables and the target live in separate
// sections with distinct raw offsets and RVAs. There is no runnable code.
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
fn vst2_image(name: &[u8]) -> Vec<u8> {
    let mut image = vec![0u8; 0x600];
    image[..2].copy_from_slice(b"MZ");
    image[0x3c] = 0x80;
    image[0x80..0x86].copy_from_slice(b"PE\0\0\x64\x86");
    image[0x86] = 2;
    image[0x94] = 240;
    image[0x96..0x9a].copy_from_slice(&[2, 0x20, 11, 2]);
    let mut put = |offset: usize, value: u32| {
        image[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    };
    put(0x98 + 108, 16);
    put(0x98 + 112, 0x2000);
    put(0x98 + 116, 0x100);
    for (section, rva, raw) in [(0x188, 0x1000, 0x200), (0x1b0, 0x2000, 0x400)] {
        put(section + 8, 0x200);
        put(section + 12, rva);
        put(section + 16, 0x200);
        put(section + 20, raw);
    }
    put(0x188 + 36, 0x6000_0020);
    put(0x414, 2);
    put(0x418, 1);
    put(0x41c, 0x2040);
    put(0x420, 0x2050);
    put(0x424, 0x2060);
    put(0x444, 0x1010);
    put(0x450, 0x2080);
    put(0x460, 1);
    image[0x480..0x480 + name.len()].copy_from_slice(name);
    image
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
#[test]
fn vst2_discovery_requires_an_exact_direct_x64_code_export() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Synthetic.dll");
    let accepts = |image: &[u8]| {
        fs::write(&path, image).unwrap();
        discovery::open_binary(&path).is_ok()
    };
    let image = vst2_image(b"VSTPluginMain");
    assert!(accepts(&image));
    assert!(accepts(&vst2_image(b"main")));
    for name in [
        b"VSTPluginMain2".as_slice(),
        b"Main",
        b"mainX",
        b"GetPluginFactory",
    ] {
        assert!(!accepts(&vst2_image(name)));
    }
    for (offset, value) in [
        (0x84, 0x0002_014cu32),    // x86
        (0x84, 0x0002_aa64),       // ARM64
        (0x96, 0x020b_0002),       // not a DLL
        (0x98, 0x10b),             // PE32
        (0x98 + 108, 0),           // no export directory
        (0x98 + 116, u32::MAX),    // export range wraps
        (0x188 + 36, 0x4000_0040), // data section
        (0x418, u32::MAX),         // excessive name count
        (0x420, 0x21ff),           // name pointer straddles end of section
        (0x444, 0),                // missing target
        (0x444, 0x2080),           // forwarder
        (0x444, 0x1200),           // past the section
        (0x450, 0x1000),           // name is present but unreferenced
        (0x460, 2),                // invalid ordinal
    ] {
        let mut bad = image.clone();
        bad[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(!accepts(&bad), "offset {offset:x}, value {value:x}");
    }
    for size in [0, 64, 0x90, 0x180, 0x440, 0x480, 0x48d] {
        assert!(!accepts(&image[..size]));
    }

    let mut both = image;
    both[0x418] = 2;
    both[0x454..0x458].copy_from_slice(&0x20a0u32.to_le_bytes());
    both[0x4a0..0x4a4].copy_from_slice(b"main");
    both[0x440..0x444].copy_from_slice(&0x1000u32.to_le_bytes());
    assert!(accepts(&both));
    both[0x444..0x448].copy_from_slice(&0x20c0u32.to_le_bytes());
    assert!(!accepts(&both));
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
#[test]
fn vst2_roots_filter_support_dlls_and_cache_only_the_verified_module() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shared");
    let nested = root.join("nested");
    let path = nested.join("Mock.DLL");
    let cache = Cache(dir.path().join("cache"));
    fs::create_dir_all(&nested).unwrap();
    fs::write(&path, vst2_image(b"main")).unwrap();
    fs::write(root.join("Support.dll"), vst2_image(b"helper")).unwrap();
    fs::write(root.join("Other.vst2"), vst2_image(b"main")).unwrap();
    stub(&root.join("Truncated.dll"));
    stub(&root.join("Other.clap"));
    let contents = package(&root, "Bundle.vst3");
    fs::write(contents.join("Internal.dll"), vst2_image(b"main")).unwrap();
    let roots = [
        (root.clone(), PluginFormat::Vst2),
        (nested, PluginFormat::Vst2),
    ];
    let read = || discovery::discover(&roots, &cache);
    let mut catalog = read();
    assert_eq!(catalog.modules.len(), 1);
    let module = &mut catalog.modules[0];
    assert_eq!(module.format, PluginFormat::Vst2);
    assert!(module.path.ends_with("Mock.DLL"));
    assert!(module.classes.is_empty() && module.error.is_none());
    let id = module.id.clone();
    let hash = module.fingerprint.clone().unwrap();
    scan_one(module, &cache, hash.clone(), |_, _| {
        Ok(Scan {
            classes: vec![PluginClass {
                role: Default::default(),
                plugin_id: String::new(),
                cid: "fabcd012".into(),
                name: "Synthetic".into(),
                vendor: "Fixture".into(),
            }],
            discardable: false,
        })
    })
    .unwrap();
    assert_eq!(module.classes[0].cid, "FABCD012");
    let manager = Manager {
        catalog: read(),
        ..Default::default()
    };
    let entry = &manager.list()["modules"][0];
    assert_eq!(entry["source"], "cache");
    assert_eq!(entry["classes"][0]["plugin_id"], "vst2_FABCD012");
    assert!(!manager.matches_processor(&id, &hash, "FABCD012"));
    assert_eq!(
        manager
            .processor_status(PluginFormat::Vst2, "fabcd012", Some(&hash))
            .status,
        "unauthorized"
    );
    assert_eq!(
        manager
            .processor_status(PluginFormat::Vst2, "FABCD012", Some("changed"))
            .status,
        "fingerprint_mismatch"
    );
    let others = discovery::discover(
        &[
            (root.clone(), PluginFormat::Clap),
            (root, PluginFormat::Vst3),
        ],
        &cache,
    );
    assert_eq!(others.modules.len(), 2);
    assert!(
        others
            .modules
            .iter()
            .all(|m| m.format != PluginFormat::Vst2)
    );
    fs::write(&path, vst2_image(b"VSTPluginMain")).unwrap();
    assert!(scan_one(module, &cache, hash, |_, _| panic!("Stale consent")).is_err());
    assert_eq!(read().modules[0].source, PluginSource::File);
    fs::write(&path, vst2_image(b"helper")).unwrap();
    assert!(read().modules.is_empty());
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn stub(path: &Path) {
    macos::tests::bundle(path);
}

pub(super) fn vst2_stub(root: &Path, name: &str) {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    stub(&root.join(format!("{name}.vst")));
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    fs::write(root.join(format!("{name}.dll")), vst2_image(b"main")).unwrap();
}

fn payload(path: &Path) -> PathBuf {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        path.join("Contents/MacOS/Processor")
    } else {
        path.to_owned()
    }
}

pub(super) fn package(root: &Path, name: &str) -> PathBuf {
    let contents = root.join(name).join("Contents");
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    stub(&root.join(name));
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    stub(&contents.join("x86_64-win").join(name));
    contents
}

pub(super) fn metadata(name: &str) -> String {
    let mut doc = json!({"Factory Info":{"Vendor":"Fixture"},"Classes":[
        {"Name":"Controller","Category":"Component Controller Class"},
        {"Name":name, "Category":PROCESSOR,"CID":CID.to_lowercase()}
    ]})
    .to_string();
    doc.pop();
    doc.push_str(",}");
    doc
}

#[test]
fn static_files_packages_legacy_metadata_and_per_module_failures() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let a = package(&root, "A.vst3");
    let b = package(&root, "B.vst3");
    let c = package(&root, "C.vst3");
    package(&root, "D.vst3");
    stub(&root.join("nested").join("E.VST3"));
    fs::write(root.join("wrong.vst3"), "invalid").unwrap();
    fs::create_dir(root.join("missing.vst3")).unwrap();
    fs::create_dir(a.join("Resources")).unwrap();
    fs::write(a.join("Resources/moduleinfo.json"), metadata("Modern \",}")).unwrap();
    fs::write(a.join("moduleinfo.json"), "wrong").unwrap();
    fs::write(b.join("moduleinfo.json"), metadata("Legacy")).unwrap();
    fs::write(c.join("moduleinfo.json"), "{").unwrap();
    let cache = Cache(dir.path().join("cache"));
    let catalog = discovery::discover(
        &[
            (root.clone(), PluginFormat::Vst3),
            (root.join("nested"), PluginFormat::Vst3),
        ],
        &cache,
    );
    assert_eq!(catalog.modules.len(), 7);
    let find = |name: &str| {
        catalog
            .modules
            .iter()
            .find(|m| m.path.ends_with(name))
            .unwrap()
    };
    let modern = find("A.vst3");
    assert_eq!(modern.source, PluginSource::ModuleInfo);
    assert_eq!(modern.classes.len(), 1);
    assert_eq!(modern.classes[0].name, "Modern \",}");
    assert_eq!(modern.classes[0].cid, CID);
    assert_eq!(modern.classes[0].vendor, "Fixture");
    assert_eq!(find("B.vst3").classes[0].name, "Legacy");
    assert!(find("C.vst3").error.is_some() && find("C.vst3").fingerprint.is_some());
    for name in ["D.vst3", "E.VST3"] {
        let m = find(name);
        assert!(m.error.is_none() && m.fingerprint.is_some() && m.classes.is_empty());
    }
    for name in ["wrong.vst3", "missing.vst3"] {
        assert!(find(name).fingerprint.is_none());
    }
    let manager = Manager {
        catalog,
        ..Default::default()
    };
    let view: PluginCatalog = serde_json::from_value(manager.list()).unwrap();
    let selected = view.modules.iter().find(|m| !m.classes.is_empty()).unwrap();
    let hash = selected.fingerprint.as_deref().unwrap();
    assert!(manager.matches_processor(&selected.id, hash, CID));
    assert!(!manager.matches_processor(&selected.id, "replaced", CID));
    assert!(!manager.matches_processor("other", hash, CID));
    assert!(!manager.matches_processor(&selected.id, hash, "other"));
    assert_eq!(
        view.modules.iter().map(|m| m.classes.len()).sum::<usize>(),
        1
    );
    assert_eq!(
        view.modules
            .iter()
            .find(|m| m.path.ends_with("B.vst3"))
            .unwrap()
            .duplicates,
        [CID]
    );
}

#[test]
fn cache_cannot_select_a_path_or_authorize_replaced_deleted_or_volatile_code() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    let path = root.join("Fixture.vst3");
    stub(&path);
    let cache = Cache(dir.path().join("cache"));
    let read = || discovery::discover(&[(root.clone(), PluginFormat::Vst3)], &cache).modules;
    let mut m = read().pop().unwrap();
    let hash = m.fingerprint.clone().unwrap();
    scan_one(&mut m, &cache, hash.clone(), |_, _| Err("Timed out".into())).unwrap();
    assert_eq!(read()[0].error.as_deref(), Some("Timed out"));
    scan_one(&mut m, &cache, hash.clone(), |_, _| {
        Ok(Scan {
            classes: vec![],
            discardable: true,
        })
    })
    .unwrap();
    assert_eq!(read()[0].source, PluginSource::File);
    let cache_file = cache.0.join(&m.id);
    fs::write(&cache_file,json!({"fingerprint":hash,"trusted":true,"path":"unknown","result":{"Ok":{"classes":[],"discardable":false}}}).to_string()).unwrap();
    let cached = read().pop().unwrap();
    assert_eq!(cached.path, m.path);
    assert_eq!(cached.source, PluginSource::Cache);
    fs::write(cache_file, "{").unwrap();
    assert_eq!(read()[0].source, PluginSource::File);
    scan_one(&mut m, &cache, hash.clone(), |_, _| {
        Ok(Scan {
            classes: vec![],
            discardable: false,
        })
    })
    .unwrap();
    let binary = payload(&path);
    let mut bytes = fs::read(&binary).unwrap();
    bytes[95] = 1;
    fs::write(&binary, bytes).unwrap();
    assert!(scan_one(&mut m, &cache, hash, |_, _| panic!("stale consent")).is_err());
    assert!(m.fingerprint.is_none() && m.error.is_some());
    assert_eq!(read()[0].source, PluginSource::File);
    if path.is_dir() {
        fs::remove_dir_all(path).unwrap()
    } else {
        fs::remove_file(path).unwrap()
    }
    assert!(read().is_empty());
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(super) fn finish(m: &mut Manager) {
    let deadline = Instant::now() + Duration::from_secs(70);
    while m.job.is_some() {
        m.poll();
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn vst2_static_discovery_never_grants_a_native_scan() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("VstPlugins");
    fs::create_dir(&root).unwrap();
    vst2_stub(&root, "Mock");
    let settings = SettingsStore::open(dir.path().join("settings.json"));
    let mut manager = Manager::default();
    manager
        .start_with(
            None,
            Desktop,
            &settings,
            move || {
                vec![
                    (root.join("missing"), PluginFormat::Vst2),
                    (root, PluginFormat::Vst2),
                ]
            },
            |_, _| panic!("Unexpected prompt"),
        )
        .unwrap();
    finish(&mut manager);
    assert_eq!(manager.catalog.modules.len(), 1);
    let module = &manager.catalog.modules[0];
    let request = Some((module.id.clone(), module.fingerprint.clone().unwrap()));
    for client in ["mcp", "script", "client"] {
        for operation in [None, request.clone()] {
            assert_eq!(
                manager
                    .start(operation, Client(client), &settings)
                    .unwrap_err()
                    .0,
                "denied"
            );
        }
    }
    manager
        .start_with(request, Client("cli"), &settings, Vec::new, |_, module| {
            assert_eq!(module.unwrap().format, PluginFormat::Vst2);
            false
        })
        .unwrap();
    finish(&mut manager);
    assert_eq!(
        manager.catalog.error.as_deref(),
        Some("Local permission was not granted")
    );
    assert_eq!(manager.catalog.modules[0].source, PluginSource::File);
    assert!(!manager.default_folders_approved);
}

#[test]
fn desktop_discovery_and_scans_do_not_grant_access_to_other_clients() {
    let mut manager = Manager::default();
    for scan in [false, true] {
        assert_eq!(manager.needs_confirmation(Desktop, scan), Ok(false));
        for label in ["gui", "cli"] {
            assert_eq!(manager.needs_confirmation(Client(label), scan), Ok(true));
        }
        for label in ["desktop", "client", "mcp", "script"] {
            assert_eq!(
                manager
                    .needs_confirmation(Client(label), scan)
                    .unwrap_err()
                    .0,
                "denied"
            );
        }
    }
    manager.catalog.discovered = true;
    assert_eq!(manager.needs_confirmation(Client("gui"), false), Ok(true));
    assert_eq!(
        manager
            .needs_confirmation(Client("mcp"), false)
            .unwrap_err()
            .0,
        "denied"
    );
    manager.default_folders_approved = true;
    assert_eq!(manager.needs_confirmation(Client("mcp"), false), Ok(false));
    assert_eq!(manager.needs_confirmation(Client("cli"), true), Ok(true));
    manager.default_folders_approved = false;
    manager.set_roots(vec![(PathBuf::from("explicit"), PluginFormat::Clap)]);
    assert_eq!(manager.needs_confirmation(Client("mcp"), false), Ok(false));
    assert_eq!(
        manager
            .needs_confirmation(Client("mcp"), true)
            .unwrap_err()
            .0,
        "denied"
    );
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn desktop_scan_skips_the_prompt_but_rechecks_a_replaced_module() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    let path = root.join("Mock.vst3");
    stub(&path);
    let settings = SettingsStore::open(dir.path().join("settings.json"));
    let mut manager = Manager::default();
    manager
        .start_with(
            None,
            Desktop,
            &settings,
            move || vec![(root, PluginFormat::Vst3)],
            |_, _| panic!("Unexpected prompt"),
        )
        .unwrap();
    finish(&mut manager);
    assert_eq!(
        manager
            .start_with(None, Client("mcp"), &settings, Vec::new, |_, _| false)
            .unwrap_err()
            .0,
        "denied"
    );
    let module = &manager.catalog.modules[0];
    let scan = Some((module.id.clone(), module.fingerprint.clone().unwrap()));
    fs::remove_file(payload(&path)).unwrap();
    manager
        .start_with(scan, Desktop, &settings, Vec::new, |_, _| {
            panic!("Unexpected prompt")
        })
        .unwrap();
    finish(&mut manager);
    let module = &manager.catalog.modules[0];
    assert!(module.fingerprint.is_none());
    assert!(module.error.as_deref().unwrap().contains("unavailable"));
    assert!(!manager.default_folders_approved);
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn only_explicit_local_approval_shares_default_folder_access() {
    let dir = tempfile::tempdir().unwrap();
    let settings = SettingsStore::open(dir.path().join("settings.json"));
    let mut manager = Manager::default();
    manager
        .start_with(
            None,
            Client("gui"),
            &settings,
            || panic!("Denied search"),
            |_, _| false,
        )
        .unwrap();
    finish(&mut manager);
    assert!(!manager.catalog.discovered);
    assert_eq!(
        manager.catalog.error.as_deref(),
        Some("Local permission was not granted")
    );
    manager
        .start_with(None, Client("cli"), &settings, Vec::new, |_, module| {
            module.is_none()
        })
        .unwrap();
    finish(&mut manager);
    assert!(manager.default_folders_approved);
    manager
        .start_with(None, Client("mcp"), &settings, Vec::new, |_, _| {
            panic!("Unexpected prompt")
        })
        .unwrap();
    finish(&mut manager);
    assert!(manager.catalog.discovered);
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn client_labels_cannot_authorize_native_scans_even_after_cache_hits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    let settings = SettingsStore::open(dir.path().join("settings.json"));
    let mut m = Manager::default();
    for client in ["mcp", "script", "client"] {
        assert_eq!(
            m.start(None, Client(client), &settings).unwrap_err().0,
            "denied"
        );
    }
    stub(&root.join("Mock.vst3"));
    m.set_roots(vec![(root, PluginFormat::Vst3)]);
    assert_eq!(
        m.start(None, Client("cli"), &settings).unwrap()["busy"],
        true
    );
    assert_eq!(
        m.start(None, Client("cli"), &settings).unwrap_err().0,
        "busy"
    );
    finish(&mut m);
    let module = &mut m.catalog.modules[0];
    let hash = module.fingerprint.clone().unwrap();
    let request = Some((module.id.clone(), hash.clone()));
    let cache = Cache::for_settings(&settings);
    scan_one(module, &cache, hash, |_, _| {
        Ok(Scan {
            classes: vec![],
            discardable: false,
        })
    })
    .unwrap();
    m.start(None, Client("mcp"), &settings).unwrap();
    finish(&mut m);
    assert_eq!(m.catalog.modules[0].source, PluginSource::Cache);
    for client in ["mcp", "script", "client"] {
        assert_eq!(
            m.start(request.clone(), Client(client), &settings)
                .unwrap_err()
                .0,
            "denied"
        );
    }
    m.start_with(request, Client("gui"), &settings, Vec::new, |_, m| {
        assert!(m.is_some());
        false
    })
    .unwrap();
    finish(&mut m);
    assert_eq!(
        m.catalog.error.as_deref(),
        Some("Local permission was not granted")
    );
    assert_eq!(m.catalog.modules[0].source, PluginSource::Cache);
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn isolated_mock_factory_enumerates_processors_and_survives_crash_and_timeout() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    fs::create_dir(&root).unwrap();
    let dll = dir.path().join("fixture.dll");
    let status = std::process::Command::new("rustc")
        .args(["--edition=2024", "--crate-type=cdylib", "-Cdebuginfo=0"])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/plugins/fixtures/factory.rs"))
        .arg("-o")
        .arg(&dll)
        .current_dir(dir.path())
        .status()
        .unwrap();
    assert!(status.success());
    for name in ["Crash.vst3", "Timeout.vst3", "Volatile.vst3"] {
        fs::copy(&dll, root.join(name)).unwrap();
    }
    let contents = package(&root, "Good.vst3");
    fs::copy(&dll, contents.join("x86_64-win/Good.vst3")).unwrap();
    let settings = SettingsStore::open(dir.path().join("settings.json"));
    let mut m = Manager::default();
    m.set_roots(vec![(root, PluginFormat::Vst3)]);
    m.start(None, Client("cli"), &settings).unwrap();
    finish(&mut m);
    let module = |m: &Manager, name: &str| {
        m.catalog
            .modules
            .iter()
            .position(|item| item.path.ends_with(name))
            .unwrap()
    };
    for (name, error) in [
        ("Crash.vst3", "unexpectedly"),
        ("Timeout.vst3", "timed out"),
        ("Volatile.vst3", ""),
        ("Good.vst3", ""),
    ] {
        let index = module(&m, name);
        let item = &m.catalog.modules[index];
        let request = Some((item.id.clone(), item.fingerprint.clone().unwrap()));
        m.start_with(request, Client("gui"), &settings, Vec::new, |_, m| {
            m.is_some()
        })
        .unwrap();
        finish(&mut m);
        let item = &m.catalog.modules[index];
        assert_eq!(item.source, PluginSource::Factory, "{item:?}");
        if !error.is_empty() {
            assert!(item.error.as_ref().unwrap().contains(error), "{item:?}");
        } else {
            assert_eq!(item.classes.len(), 2, "{item:?}");
            assert_eq!(item.classes[0].vendor, "Fixture");
            assert_eq!(item.classes[0].cid, CID);
            assert_eq!(item.classes[1].name, "Processor 2");
            assert_eq!(item.classes[1].cid, "00112233445566778899AABBCCDDEEFD");
        }
    }
    m.start(None, Client("cli"), &settings).unwrap();
    finish(&mut m);
    assert_eq!(
        m.catalog.modules[module(&m, "Volatile.vst3")].source,
        PluginSource::File
    );
    let good = &m.catalog.modules[module(&m, "Good.vst3")];
    assert_eq!(good.source, PluginSource::Cache);
    assert_eq!(good.classes.len(), 2);
    assert!(m.catalog.modules[module(&m, "Crash.vst3")].error.is_some());
}

#[test]
fn command_schema_and_session_reject_trust_or_path_injection() {
    use crate::{
        api::{self, Command},
        session::Session,
    };
    let catalog = api::describe();
    for field in [
        "origin",
        "source",
        "desktop",
        "challenge",
        "trusted_desktop",
    ] {
        for mut request in [
            json!({"op":"discover_plugins"}),
            json!({"op":"scan_plugin","id":"x","fingerprint":"x"}),
            json!({"op":"cancel_plugin_scan","scan_id":"x"}),
        ] {
            request[field] = json!("gui");
            assert!(serde_json::from_value::<Command>(request).is_err());
        }
    }
    for op in [
        "discover_plugins",
        "list_plugins",
        "scan_plugin",
        "cancel_plugin_scan",
    ] {
        let schema = catalog["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == op)
            .unwrap();
        assert_eq!(schema["inputSchema"]["additionalProperties"], false);
        assert!(
            serde_json::from_value::<Command>(
                json!({"op":op,"id":"x","fingerprint":"x","trust":true,"path":"mock.vst3"})
            )
            .is_err()
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("test.velto");
    fs::write(&project, crate::package::sketch_source()).unwrap();
    let mut s = Session::open(project, dir.path().join("settings.json"));
    let mut call = |req: Value| -> Value {
        serde_json::from_str(&s.dispatch_from(1, serde_json::from_value(req).unwrap(), "mcp"))
            .unwrap()
    };
    let original = call(json!({"op":"get"}))["result"]["revision"].clone();
    assert_eq!(
        call(json!({"op":"set_settings","desktop":{"plugins":{"trusted":true}}}))["ok"],
        true
    );
    assert_ne!(call(json!({"op":"discover_plugins"}))["ok"], true);
    assert_ne!(
        call(json!({"op":"scan_plugin","id":"x","fingerprint":"x"}))["ok"],
        true
    );
    assert_ne!(
        call(json!({"op":"execute_action","id":"velto.scan_plugin","origin":"gui"}))["ok"],
        true
    );
    let list = call(json!({"op":"list_plugins"}));
    assert_eq!(list["result"]["discovered"], false);
    assert_eq!(list["result"]["modules"], json!([]));
    assert_eq!(call(json!({"op":"get"}))["result"]["revision"], original);
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn discovery_keeps_the_project_redo_step_and_never_restores_trust() {
    use crate::session::Session;
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("history.velto");
    let root = dir.path().join("modules");
    stub(&root.join("Mock.vst3"));
    fs::write(&project, crate::package::sketch_source()).unwrap();
    let mut s = Session::open(project, dir.path().join("settings.json"));
    s.discovery.set_roots(vec![(root, PluginFormat::Vst3)]);
    let call = |s: &mut Session, req: Value| -> Value {
        serde_json::from_str(&s.dispatch_from(1, serde_json::from_value(req).unwrap(), "mcp"))
            .unwrap()
    };
    let original = call(&mut s, json!({"op":"get"}));
    let edit = call(
        &mut s,
        json!({"op":"set_tempo","revision":original["result"]["revision"],"tempo":123}),
    );
    let undone = call(
        &mut s,
        json!({"op":"undo","revision":edit["result"]["revision"]}),
    );
    assert_eq!(undone["result"]["status"]["can_redo"], true);
    assert_eq!(
        call(&mut s, json!({"op":"discover_plugins"}))["result"]["busy"],
        true
    );
    finish(&mut s.discovery);
    let list = call(&mut s, json!({"op":"list_plugins"}));
    let entry = &list["result"]["modules"][0];
    assert!(entry["fingerprint"].is_string());
    let current = call(&mut s, json!({"op":"get"}));
    assert_eq!(current["result"]["revision"], undone["result"]["revision"]);
    assert_eq!(current["result"]["status"]["can_redo"], true);
    assert_eq!(current["result"]["status"]["can_undo"], false);
    assert_eq!(
        call(
            &mut s,
            json!({"op":"redo","revision":current["result"]["revision"]})
        )["ok"],
        true
    );
    assert_eq!(
        call(
            &mut s,
            json!({"op":"scan_plugin","id":entry["id"],"fingerprint":entry["fingerprint"]})
        )["code"],
        "denied"
    );
}

#[test]
fn offline_device_status_never_grants_load_or_editor_permission() {
    let mut manager = Manager::default();
    let hash = "a".repeat(64);
    assert_eq!(
        manager
            .processor_status(PluginFormat::Vst3, CID, Some(&hash))
            .status,
        "unknown"
    );
    manager.catalog.discovered = true;
    assert_eq!(
        manager
            .processor_status(PluginFormat::Vst3, CID, Some(&hash))
            .status,
        "missing"
    );
    manager.catalog.modules.push(PluginModule {
        scan: None,
        format: crate::model::plugins::PluginFormat::Vst3,
        id: "test".into(),
        path: String::new(),
        fingerprint: Some(hash.clone()),
        source: PluginSource::ModuleInfo,
        classes: vec![PluginClass {
            role: Default::default(),
            plugin_id: String::new(),
            cid: CID.into(),
            name: "Test".into(),
            vendor: String::new(),
        }],
        duplicates: Vec::new(),
        error: None,
    });
    assert_eq!(
        manager
            .processor_status(PluginFormat::Vst3, CID, None)
            .status,
        "unpinned"
    );
    assert_eq!(
        manager
            .processor_status(PluginFormat::Vst3, CID, Some(&"b".repeat(64)))
            .status,
        "fingerprint_mismatch"
    );
    assert_eq!(
        manager
            .processor_status(PluginFormat::Vst3, CID, Some(&hash))
            .status,
        "unauthorized"
    );
    assert!(manager.job.is_none());
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn isolated_clap_factory_preserves_ids_roots_and_native_grants() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    let content = package(&root, "A.vst3");
    fs::write(content.join("moduleinfo.json"), metadata("VST3")).unwrap();
    let dll = root.join("Mock.CLAP");
    assert!(
        std::process::Command::new("rustc")
            .args(["--edition=2024", "--crate-type=cdylib", "-Cdebuginfo=0"])
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/plugins/fixtures/clap.rs"))
            .arg("-o")
            .arg(&dll)
            .current_dir(dir.path())
            .status()
            .unwrap()
            .success()
    );
    let settings = SettingsStore::open(dir.path().join("settings.json"));
    let mut m = Manager::default();
    m.set_roots(vec![(root.clone(), PluginFormat::Vst3)]);
    m.start(None, Client("mcp"), &settings).unwrap();
    finish(&mut m);
    assert_eq!(m.catalog.modules.len(), 1);
    m.set_roots(vec![(root.clone(), PluginFormat::Clap)]);
    m.start(None, Client("mcp"), &settings).unwrap();
    finish(&mut m);
    assert_eq!(m.catalog.modules.len(), 1);
    let module = &m.catalog.modules[0];
    assert!(module.classes.is_empty());
    assert_eq!(module.format, PluginFormat::Clap);
    let hash = module.fingerprint.clone().unwrap();
    let id = module.id.clone();
    let request = Some((id.clone(), hash.clone()));
    assert_eq!(
        m.start(request.clone(), Client("mcp"), &settings)
            .unwrap_err()
            .0,
        "denied"
    );
    m.start_with(
        request.clone(),
        Client("cli"),
        &settings,
        Vec::new,
        |_, m| m.unwrap().format == PluginFormat::Clap,
    )
    .unwrap();
    finish(&mut m);
    assert_eq!(m.catalog.modules[0].error, None);
    assert!(!m.matches_processor(&id, &hash, CID));
    m.set_roots(vec![
        (root.clone(), PluginFormat::Vst3),
        (root, PluginFormat::Clap),
    ]);
    m.start(None, Client("mcp"), &settings).unwrap();
    finish(&mut m);
    let view = m.list();
    let modules = view["modules"].as_array().unwrap();
    assert_eq!(modules.len(), 2);
    assert_eq!(modules[0]["classes"][0]["cid"], CID);
    assert_eq!(modules[1]["format"], "clap");
    assert_eq!(modules[1]["source"], "cache");
    assert_eq!(modules[1]["classes"][0]["cid"], "org.example.Test");
    assert_eq!(modules[1]["classes"][1]["cid"], "org.example.test");
    assert_eq!(modules[1]["classes"][2]["cid"], CID);
    assert_eq!(
        modules[0]["classes"][0]["plugin_id"],
        PluginFormat::Vst3.plugin_id(CID)
    );
    assert_eq!(
        modules[1]["classes"][2]["plugin_id"],
        PluginFormat::Clap.plugin_id(CID)
    );
    assert_ne!(
        modules[1]["classes"][0]["plugin_id"],
        modules[1]["classes"][1]["plugin_id"]
    );
    assert_eq!(
        m.processor_status(PluginFormat::Clap, "org.example.TEST", Some(&hash))
            .status,
        "missing"
    );
    assert_eq!(
        m.start(request, Client("mcp"), &settings).unwrap_err().0,
        "denied"
    );
}

#[test]
fn clap_device_roundtrip_preserves_identity_comments_and_shared_history() {
    use crate::session::Session;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.velto");
    let id = r#"org.example//Test "A" \Beta"#;
    let source = "velto 1\r\ntitle \"Silent\"\r\ntempo 120\r\nmeter 4/4\r\nbars 1\r\ntrack keys \"Keys\"\r\ninsert s 0\r\nend\r\nfinish\r\n";
    fs::write(&path, source).unwrap();
    let mut s = Session::open(path.clone(), dir.path().join("settings.json"));
    let mut call = |req: Value| -> Value {
        serde_json::from_str(&s.dispatch_from(1, serde_json::from_value(req).unwrap(), "mcp"))
            .unwrap()
    };
    let rev = call(json!({"op":"get"}))["result"]["revision"].clone();
    let add = json!({"op":"edit_plugin_device","revision":rev,"track":"keys","action":"add","new_instance":"fx","format":"clap","class_id":id,"fingerprint":"a".repeat(64)});
    let reply = call(add.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    let first = fs::read_to_string(&path).unwrap();
    let list = call(json!({"op":"list_plugin_devices"}));
    let d = &list["result"]["devices"][0];
    assert_eq!(d["format"], "clap");
    assert_eq!(d["class_id"], id);
    assert_eq!(d["plugin_id"], PluginFormat::Clap.plugin_id(id));
    assert_ne!(
        d["plugin_id"],
        PluginFormat::Clap.plugin_id(&id.to_lowercase())
    );
    assert_eq!(d["load_authorized"], false);
    assert_eq!(call(add)["code"], "conflict");
    let undo = call(json!({"op":"undo","revision":reply["result"]["revision"]}));
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    let redo = call(json!({"op":"redo","revision":undo["result"]["revision"]}));
    assert_eq!(redo["ok"], true);
    assert_eq!(fs::read_to_string(&path).unwrap(), first);
    drop(s);
    fs::write(&path, first.replace(" on\r\n", " on // keep\r\n")).unwrap();
    let mut reopened = Session::open(path.clone(), dir.path().join("other.json"));
    let cmd = |req| serde_json::from_value(req).unwrap();
    let read: Value =
        serde_json::from_str(&reopened.dispatch_from(1, cmd(json!({"op":"get"})), "mcp")).unwrap();
    let reply:Value=serde_json::from_str(&reopened.dispatch_from(1,cmd(json!({"op":"edit_plugin_device","revision":read["result"]["revision"],"action":"bypass","instance":"fx","bypassed":true})),"mcp")).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        first.replace(" on\r\n", " bypass // keep\r\n")
    );
    assert!(crate::format::parse(&first.replace(" clap ", " vst3 ")).is_err());
    assert!(crate::format::parse(&first.replace("finish","curve_source a 1\ncurve_point a b 0 0 linear\ncurve_instance lane a 0 1 plugin:fx:vst3_42 x 0 1\nfinish")).is_err());
}
