//! Only temporary, non-runnable images and synthetic scan results.
use super::*;
use velto_protocol::plugins::PluginRole;

fn fake_scan(module: &mut PluginModule, cache: &Cache, name: &str) {
    let cid = match module.format {
        PluginFormat::Vst2 => "ABCD0001",
        PluginFormat::Vst3 => CID,
        PluginFormat::Clap => "org.example.MixedCase",
        PluginFormat::Auv2 | PluginFormat::Auv3 => "61756D756162436476656E64",
    };
    let hash = module.fingerprint.clone().unwrap();
    scan_one(module, cache, hash, |_, _| {
        Ok(Scan {
            classes: vec![PluginClass {
                plugin_id: String::new(),
                cid: cid.into(),
                name: name.into(),
                vendor: "Fixture".into(),
                role: PluginRole::Effect,
            }],
            discardable: false,
        })
    })
    .unwrap();
}

#[test]
fn only_unversioned_cache_classes_can_omit_roles() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    let contents = package(&root, "Example.vst3");
    fs::write(contents.join("moduleinfo.json"), metadata("Fallback")).unwrap();
    let cache = Cache(dir.path().to_owned());
    let roots = [(root, PluginFormat::Vst3)];
    let read = || discovery::discover(&roots, &cache).modules.pop().unwrap();
    let module = read();
    let file = cache.0.join(&module.id);
    let old_class = json!({"cid":CID, "name":"Echo", "vendor":"Fixture"});
    assert!(serde_json::from_value::<PluginClass>(old_class.clone()).is_err());
    let mut legacy = json!({"fingerprint":module.fingerprint, "result":{"Ok":{
        "discardable":false, "classes":[old_class,
            {"cid":"1234567890ABCDEF1234567890ABCDEF", "name":"Keys",
             "vendor":"Other", "role":"instrument"}
        ]
    }}});
    fs::write(&file, legacy.to_string()).unwrap();
    let restored = read();
    assert_eq!(restored.source, PluginSource::Cache);
    let class = &restored.classes[0];
    assert_eq!(class.cid, CID);
    assert_eq!(class.name, "Echo");
    assert_eq!(class.vendor, "Fixture");
    assert_eq!(class.role, PluginRole::Unknown);
    assert_eq!(restored.classes[1].role, PluginRole::Instrument);
    assert_eq!(fs::read_to_string(&file).unwrap(), legacy.to_string());

    for invalid in [Value::Null, json!("unrecognized")] {
        legacy["result"]["Ok"]["classes"][0]["role"] = invalid;
        fs::write(&file, legacy.to_string()).unwrap();
        assert_eq!(read().source, PluginSource::ModuleInfo);
    }
    let mut fallback = read();
    fake_scan(&mut fallback, &cache, "Current");
    let mut current: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    current["result"]["Ok"]["classes"][0]
        .as_object_mut()
        .unwrap()
        .remove("role");
    fs::write(&file, current.to_string()).unwrap();
    assert_eq!(read().source, PluginSource::ModuleInfo);
}

#[test]
fn reopening_custom_settings_restores_all_formats_and_only_invalidates_changed_images() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    let config = dir.path().join("profiles").join("mix.local.json");
    stub(&root.join("Synth.clap"));
    stub(&root.join("Delay.vst3"));
    vst2_stub(&root, "Echo");
    let roots = [PluginFormat::Vst2, PluginFormat::Vst3, PluginFormat::Clap]
        .map(|format| (root.clone(), format));
    let cache = Cache::for_settings(&SettingsStore::open(config.clone()));
    assert_eq!(cache.0, dir.path().join("profiles/mix.local.vst3-cache-v1"));
    let mut initial = discovery::discover(&roots, &cache);
    assert_eq!(initial.modules.len(), 3);
    for module in &mut initial.modules {
        let name = module.format.key();
        fake_scan(module, &cache, name);
    }
    for other in [
        config.with_file_name("mix.json"),
        dir.path().join("mix.local.json"),
    ] {
        let other = Cache::for_settings(&SettingsStore::open(other));
        let catalog = discovery::discover(&roots, &other);
        assert!(
            catalog
                .modules
                .iter()
                .all(|m| m.source == PluginSource::File)
        );
    }

    let cache = Cache::for_settings(&SettingsStore::open(config));
    let restored = discovery::discover(&roots, &cache);
    assert_eq!(restored.modules.len(), 3);
    for module in &restored.modules {
        assert_eq!(module.source, PluginSource::Cache);
        assert_eq!(module.classes[0].name, module.format.key());
        assert_eq!(module.classes[0].role, PluginRole::Effect);
    }
    assert_eq!(restored.modules[2].classes[0].cid, "org.example.MixedCase");

    let path = payload(&root.join("Delay.vst3"));
    let mut bytes = fs::read(&path).unwrap();
    bytes[95] = 1;
    fs::write(path, bytes).unwrap();
    stub(&root.join("New.vst3"));
    let mut partial = discovery::discover(&roots[1..2], &cache);
    assert_eq!(partial.modules.len(), 2);
    assert!(
        partial
            .modules
            .iter()
            .all(|m| m.source == PluginSource::File)
    );
    fake_scan(&mut partial.modules[0], &cache, "Updated");
    let all = discovery::discover(&roots, &cache);
    assert_eq!(all.modules.len(), 4);
    assert_eq!(all.modules[0].source, PluginSource::Cache);
    assert_eq!(all.modules[1].classes[0].name, "Updated");
    assert_eq!(all.modules[2].source, PluginSource::File);
    assert_eq!(all.modules[3].source, PluginSource::Cache);
}

#[test]
fn invalid_records_and_cached_failures_are_isolated_by_module() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    stub(&root.join("A.clap"));
    stub(&root.join("B.clap"));
    let cache = Cache(dir.path().join("cache"));
    let roots = [(root, PluginFormat::Clap)];
    let mut initial = discovery::discover(&roots, &cache);
    let [a, b] = initial.modules.as_mut_slice() else {
        panic!("Expected two modules")
    };
    assert_eq!(a.fingerprint, b.fingerprint);
    fake_scan(a, &cache, "First");
    fake_scan(b, &cache, "Second");
    let file = cache.0.join(&a.id);
    let record: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(record["version"], 1);
    assert_eq!(record["format"], "clap");
    assert_eq!(record["module_id"], a.id);
    for (key, value) in [
        ("version", json!(2)),
        ("version", Value::Null),
        ("format", json!("vst3")),
        ("module_id", json!(b.id)),
        ("fingerprint", json!("0".repeat(64))),
        ("result", json!({"Ok":{"discardable":true,"classes":[]}})),
        (
            "result",
            json!({"Ok":{"discardable":false,"classes":[
                {"cid":"", "name":"Invalid", "vendor":"Fixture", "role":"effect"}
            ]}}),
        ),
    ] {
        let mut invalid = record.clone();
        invalid[key] = value;
        fs::write(&file, invalid.to_string()).unwrap();
        let catalog = discovery::discover(&roots, &cache);
        assert_eq!(catalog.error, None);
        assert_eq!(catalog.modules[0].source, PluginSource::File, "{key}");
        assert_eq!(catalog.modules[1].source, PluginSource::Cache);
        assert_eq!(catalog.modules[1].classes[0].name, "Second");
    }
    let hash = a.fingerprint.clone().unwrap();
    scan_one(a, &cache, hash, |_, _| Err("Timed out".into())).unwrap();
    let catalog = discovery::discover(&roots, &cache);
    assert_eq!(catalog.modules[0].source, PluginSource::Cache);
    assert_eq!(catalog.modules[0].error.as_deref(), Some("Timed out"));
    assert_eq!(catalog.modules[1].classes[0].name, "Second");
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn launch_restore_requires_an_existing_profile_cache_and_never_adds_desktop_roots() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static PROBES: AtomicUsize = AtomicUsize::new(0);
    let probe = |_: &Path, _: &str| {
        PROBES.fetch_add(1, Ordering::Relaxed);
        Err("Simulated rescan failure".into())
    };
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("profile.json");
    let mut settings = SettingsStore::open(config.clone());
    let roots =
        ["enabled", "disabled", "custom"].map(|name| (dir.path().join(name), PluginFormat::Clap));
    for (path, _) in &roots {
        stub(&path.join("Cached.clap"));
    }
    let mut manager = Manager::default();
    manager.mock_probe = Some(probe);
    manager.set_roots(roots[..2].to_vec());
    let restore = |manager: &mut Manager, settings: &SettingsStore| {
        #[cfg(all(windows, target_arch = "x86_64"))]
        manager.restore_launch_folders(settings, vec![]);
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        manager.restore_launch_folders(settings);
    };
    restore(&mut manager, &settings);
    finish(&mut manager);
    assert!(manager.catalog.modules.is_empty());

    let cache = Cache::for_settings(&settings);
    for module in &mut discovery::discover(&roots, &cache).modules {
        fake_scan(module, &cache, "Cached");
    }
    stub(&roots[0].0.join("New.clap"));
    let rows = || {
        serde_json::from_value::<Vec<folders::Folder>>(json!([
            {"path":roots[0].0, "format":"clap", "enabled":true},
            {"path":roots[1].0, "format":"clap", "enabled":false},
            {"path":roots[2].0, "format":"clap", "enabled":true}
        ]))
        .unwrap()
    };
    let initial = manager.desktop_list(&settings, false);
    let page = manager
        .set_paths(
            &mut settings,
            initial["paths_version"].as_str().unwrap(),
            rows(),
            false,
            false,
            None,
        )
        .unwrap();
    let version = page["paths_version"].as_str().unwrap();
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        // Only an explicit search builds the first launch index. The desktop
        // can include a custom root, but cannot publish it for headless use.
        manager.start(None, Desktop, &settings).unwrap();
        finish(&mut manager);
        assert_eq!(manager.catalog.modules.len(), 3);
        manager.start(None, Client("mcp"), &settings).unwrap();
        finish(&mut manager);
        assert_eq!(manager.catalog.modules.len(), 2);
        let late = roots[0].0.join("Late.clap");
        stub(&late);
        restore(&mut manager, &settings);
        assert!(!manager.busy());
        assert_eq!(manager.catalog.modules.len(), 2);
    }
    drop(settings);

    let mut settings = SettingsStore::open(config);
    let mut reopened = Manager::default();
    reopened.mock_probe = Some(probe);
    restore(&mut reopened, &settings);
    assert!(!reopened.busy());
    assert!(reopened.catalog.error.is_none());
    reopened.set_roots(roots[..2].to_vec());
    restore(&mut reopened, &settings);
    assert!(reopened.busy());
    finish(&mut reopened);
    assert!(reopened.catalog.discovered);
    assert_eq!(reopened.catalog.error, None);
    assert_eq!(reopened.catalog.modules.len(), 2);
    assert_eq!(reopened.catalog.modules[0].source, PluginSource::Cache);
    assert_eq!(reopened.catalog.modules[1].source, PluginSource::File);
    assert!(!reopened.default_folders_approved);
    for client in ["startup", "mcp", "script"] {
        assert_eq!(
            reopened
                .needs_confirmation(Client(client), true)
                .unwrap_err()
                .0,
            "denied"
        );
    }
    assert!(reopened.list().get("search_paths").is_none());

    // Saving an unchanged list preserves the catalog. Clearing it revokes
    // previously selectable targets immediately, even without a refresh.
    let same = reopened
        .set_paths(&mut settings, version, rows(), false, false, None)
        .unwrap();
    assert_eq!(same["modules"].as_array().unwrap().len(), 2);
    let empty = reopened
        .set_paths(&mut settings, version, vec![], false, false, None)
        .unwrap();
    assert_eq!(empty["busy"], false);
    assert_eq!(empty["discovered"], false);
    assert_eq!(empty["modules"], json!([]));
    restore(&mut reopened, &settings);
    finish(&mut reopened);
    assert!(reopened.catalog.modules.is_empty());
    #[cfg(all(windows, target_arch = "x86_64"))]
    fs::remove_file(roots[0].0.join("Late.clap")).unwrap();

    reopened
        .set_paths(
            &mut settings,
            empty["paths_version"].as_str().unwrap(),
            vec![],
            true,
            true,
            None,
        )
        .unwrap();
    finish(&mut reopened);
    assert_eq!(reopened.catalog.modules.len(), 3);
    assert_eq!(reopened.catalog.modules[2].source, PluginSource::Cache);
    assert!(
        Path::new(&reopened.catalog.modules[2].path)
            .ends_with(Path::new("disabled").join("Cached.clap"))
    );
    assert_eq!(PROBES.load(Ordering::Relaxed), 0);

    // A manual rescan of an already cached module must still reach the probe.
    let module = &reopened.catalog.modules[2];
    let request = (module.id.clone(), module.fingerprint.clone().unwrap());
    reopened
        .start(Some(request), Requester::Desktop, &settings)
        .unwrap();
    finish(&mut reopened);
    assert_eq!(PROBES.load(Ordering::Relaxed), 1);
    assert_eq!(
        reopened.catalog.modules[2].error.as_deref(),
        Some("Simulated rescan failure")
    );
}
