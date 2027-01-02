//! Non-runnable fixtures only. Count the actual tree walks and PE inspections
//! on the calling thread, independent of concurrent test workers.
use super::super::tests::{CID, finish, metadata, package, stub, vst2_stub};
use super::*;
use std::{
    cell::RefCell,
    fs,
    sync::atomic::{AtomicUsize, Ordering},
};
use velto_protocol::plugins::PluginRole;

thread_local! {
    static EVENTS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

pub(in super::super) fn walked() {
    EVENTS.with_borrow_mut(|events| {
        if let Some(events) = events {
            events.push("walk".into());
        }
    });
}

pub(in super::super) fn fingerprinted(path: &Path) {
    EVENTS.with_borrow_mut(|events| {
        if let Some(events) = events {
            events.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    });
}

fn measure<T>(expected: &[&str], operation: impl FnOnce() -> T) -> T {
    EVENTS.set(Some(Vec::new()));
    let result = operation();
    let events = EVENTS.take().unwrap();
    assert_eq!(events, expected);
    result
}

fn fixture(root: &Path, formats: &[PluginFormat]) -> (Scope, Cache) {
    let profile = root.parent().unwrap().join("settings.json");
    let roots = formats.iter().map(|f| (root.to_owned(), *f)).collect();
    let scope = Scope::new(&profile, roots, None, true, || {
        panic!("unexpected defaults")
    });
    (scope, Cache(profile.with_extension("vst3-cache-v1")))
}

fn restore(scope: &Scope, cache: &Cache, check: bool) -> PluginCatalog {
    scope.restore(cache, vec![], check, mpsc::sync_channel(1).0)
}

#[test]
fn first_start_searches_only_when_enabled_and_manual_refresh_is_always_complete() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    stub(&root.join("A.clap"));
    let (scope, cache) = fixture(&root, &[PluginFormat::Clap]);
    let cold = measure(&[], || restore(&scope, &cache, false));
    assert!(cold.discovered && !cold.busy && cold.error.is_none() && cold.modules.is_empty());
    assert!(!cache.0.exists());

    let found = measure(&["walk", "A.clap"], || restore(&scope, &cache, true));
    assert_eq!(found.modules.len(), 1);
    stub(&root.join("B.clap"));
    assert_eq!(
        measure(&[], || restore(&scope, &cache, false))
            .modules
            .len(),
        1
    );
    let manual = measure(&["walk", "A.clap", "B.clap"], || {
        scope.refresh(&cache, vec![])
    });
    assert_eq!(manual.modules.len(), 2);
    assert_eq!(
        measure(&[], || restore(&scope, &cache, false))
            .modules
            .len(),
        2
    );

    fs::write(scope.path(&cache), b"{").unwrap();
    assert!(
        measure(&[], || restore(&scope, &cache, false))
            .modules
            .is_empty()
    );
    assert_eq!(
        measure(&["walk", "A.clap", "B.clap"], || restore(
            &scope, &cache, true
        ))
        .modules
        .len(),
        2
    );
}

#[test]
fn incremental_search_reuses_unchanged_images_and_tracks_replacements_removals_and_packages() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    let contents = package(&root, "Package.vst3");
    let legacy = contents.join("moduleinfo.json");
    fs::write(&legacy, metadata("Legacy")).unwrap();
    let image = root.join("Replace.clap");
    stub(&image);
    stub(&root.join("Removed.clap"));
    vst2_stub(&root, "Effect");
    fs::write(root.join("helper.dll"), b"not a plug-in").unwrap();
    let (scope, cache) = fixture(
        &root,
        &[PluginFormat::Vst2, PluginFormat::Vst3, PluginFormat::Clap],
    );
    let first = scope.refresh(&cache, vec![]);
    assert_eq!(first.modules.len(), 4);
    let before = first.modules.last().unwrap().fingerprint.clone();
    assert_eq!(
        measure(&["walk"], || restore(&scope, &cache, true))
            .modules
            .len(),
        4
    );

    // An unavailable identity disables reuse for just that candidate.
    let snapshot = scope.path(&cache);
    let mut data: Value = serde_json::from_slice(&fs::read(&snapshot).unwrap()).unwrap();
    let effect = data["records"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| r["path"].as_str().unwrap().ends_with("Effect.dll"))
        .unwrap();
    effect["stamp"] = Value::Null;
    fs::write(&snapshot, data.to_string()).unwrap();
    measure(&["walk", "Effect.dll"], || restore(&scope, &cache, true));

    // A different file with exactly the same length and last-write timestamp.
    let time = image.metadata().unwrap().modified().unwrap();
    let mut bytes = fs::read(&image).unwrap();
    bytes[95] += 1;
    let replacement = root.join("replacement");
    fs::write(&replacement, bytes).unwrap();
    File::options()
        .write(true)
        .open(&replacement)
        .unwrap()
        .set_modified(time)
        .unwrap();
    fs::rename(replacement, &image).unwrap();
    fs::remove_file(root.join("Removed.clap")).unwrap();
    stub(&root.join("New.clap"));
    let resources = contents.join("Resources");
    fs::create_dir(&resources).unwrap();
    let preferred = resources.join("moduleinfo.json");
    fs::write(&preferred, metadata("Preferred")).unwrap();

    let changed = measure(
        &["walk", "Package.vst3", "New.clap", "Replace.clap"],
        || restore(&scope, &cache, true),
    );
    assert_eq!(changed.modules.len(), 4);
    assert_eq!(changed.modules[1].classes[0].name, "Preferred");
    assert_ne!(changed.modules.last().unwrap().fingerprint, before);
    assert!(
        !changed
            .modules
            .iter()
            .any(|m| m.path.ends_with("Removed.clap"))
    );
    fs::remove_file(preferred).unwrap();
    let reverted = measure(&["walk", "Package.vst3"], || restore(&scope, &cache, true));
    assert_eq!(reverted.modules[1].classes[0].name, "Legacy");
    let binary = contents.join("x86_64-win").join("Package.vst3");
    let mut bytes = fs::read(&binary).unwrap();
    bytes.push(1);
    fs::write(&binary, bytes).unwrap();
    let updated = measure(&["walk", "Package.vst3"], || restore(&scope, &cache, true));
    assert_ne!(updated.modules[1].fingerprint, first.modules[1].fingerprint);
    let warm = measure(&[], || restore(&scope, &cache, false));
    assert_eq!(json!(warm), json!(updated));
}

#[test]
fn project_pins_are_rechecked_once_before_the_walk_and_correct_stale_previews() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    let contents = package(&root, "Used.vst3");
    fs::write(contents.join("moduleinfo.json"), metadata("Used")).unwrap();
    stub(&root.join("Idle.vst3"));
    let (scope, cache) = fixture(&root, &[PluginFormat::Vst3]);
    let original = scope.refresh(&cache, vec![]);
    let fingerprint = original.modules[1].fingerprint.clone().unwrap();
    let pin = (
        PluginFormat::Vst3,
        CID.to_lowercase(),
        fingerprint.to_uppercase(),
    );
    let restore_pinned = |check: bool, refs: Vec<Reference>| {
        let (tx, rx) = mpsc::sync_channel(1);
        let live = scope.restore(&cache, refs, check, tx);
        (live, rx.try_recv().ok())
    };
    let wrong = vec![
        (PluginFormat::Clap, CID.into(), fingerprint.clone()),
        (PluginFormat::Vst3, CID.into(), "0".repeat(64)),
        (PluginFormat::Vst3, "1".repeat(32), fingerprint.clone()),
    ];
    assert!(measure(&[], || restore_pinned(false, wrong)).1.is_none());
    let refs = vec![pin.clone(), pin.clone()];
    let (_, view) = measure(&["Used.vst3", "walk"], || restore_pinned(true, refs));
    assert!(view.unwrap().busy);

    let binary = contents.join("x86_64-win").join("Used.vst3");
    let mut bytes = fs::read(&binary).unwrap();
    bytes.push(1);
    fs::write(&binary, bytes).unwrap();
    let (live, preview) = measure(&["Used.vst3"], || restore_pinned(false, vec![pin]));
    assert_eq!(
        preview.unwrap().modules[1].fingerprint.as_deref(),
        Some(fingerprint.as_str())
    );
    assert_ne!(live.modules[1].fingerprint, original.modules[1].fingerprint);
    assert_eq!(
        json!(measure(&[], || restore(&scope, &cache, false))),
        json!(live)
    );
}

#[test]
fn startup_reuses_the_manager_and_reads_only_independent_explicit_scan_results() {
    static PROBES: AtomicUsize = AtomicUsize::new(0);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    stub(&root.join("Synth.clap"));
    let roots = vec![(root.clone(), PluginFormat::Clap)];
    let settings = SettingsStore::open(dir.path().join("settings.json"));
    let manager = || {
        let mut manager = Manager::default();
        manager.set_roots(roots.clone());
        manager.mock_probe = Some(|_, _| {
            PROBES.fetch_add(1, Ordering::Relaxed);
            Ok(Scan {
                classes: vec![PluginClass {
                    plugin_id: String::new(),
                    cid: "org.Example".into(),
                    name: "Synth".into(),
                    vendor: "Fixture".into(),
                    role: PluginRole::Instrument,
                }],
                discardable: false,
            })
        });
        manager
    };
    let mut m = manager();
    assert_eq!(m.startup(&settings, vec![]).unwrap()["busy"], true);
    assert_eq!(m.startup(&settings, vec![]).unwrap()["busy"], true);
    finish(&mut m);
    assert_eq!(m.startup(&settings, vec![]).unwrap()["busy"], false);
    assert!(m.catalog.modules.is_empty());
    m.start(None, Requester::Desktop, &settings).unwrap();
    finish(&mut m);
    // Only the first preview fetch needs the potentially large module list.
    let mut polling = manager();
    let (_, receiver) = mpsc::sync_channel(1);
    let mut view = m.catalog.clone();
    view.busy = true;
    polling.preview = Some(Preview {
        receiver,
        catalog: Some(view),
    });
    polling.job = Some(thread::spawn(|| (PluginCatalog::default(), false)));
    let shown = polling.desktop_list(&settings, true);
    assert_eq!(shown["busy"], true);
    assert_eq!(shown["modules"].as_array().unwrap().len(), 1);
    let progress = polling.desktop_list(&settings, false);
    assert_eq!(progress["busy"], true);
    assert_eq!(progress["modules"], json!([]));
    assert_eq!(shown["paths_version"], progress["paths_version"]);
    assert_eq!(polling.list()["modules"], json!([]));
    assert_eq!(polling.list_for_poll(true)["modules"], shown["modules"]);
    finish(&mut polling);
    assert_eq!(m.list_for_poll(true), m.list());
    assert_eq!(m.list()["modules"].as_array().unwrap().len(), 1);
    let module = &m.catalog.modules[0];
    let id = module.id.clone();
    let hash = module.fingerprint.clone().unwrap();
    m.scan(7, (id.clone(), hash.clone()), Requester::Desktop, &settings)
        .unwrap();
    finish(&mut m);
    let mut reopened = manager();
    let pin = (PluginFormat::Clap, "org.Example".into(), hash.clone());
    reopened.startup(&settings, vec![pin]).unwrap();
    finish(&mut reopened);
    assert_eq!(reopened.catalog.modules[0].source, PluginSource::Cache);
    assert_eq!(reopened.catalog.modules[0].classes[0].cid, "org.Example");
    assert!(!reopened.default_folders_approved);
    assert_eq!(
        reopened
            .scan(
                8,
                (id.clone(), hash.clone()),
                Requester::Client("mcp"),
                &settings
            )
            .unwrap_err()
            .0,
        "denied"
    );
    let (scope, cache) = fixture(&root, &[PluginFormat::Clap]);
    let wrong_case = (PluginFormat::Clap, "org.example".into(), hash);
    measure(&[], || {
        scope.restore(&cache, vec![wrong_case], false, mpsc::sync_channel(1).0)
    });
    fs::remove_file(cache.0.join(&id)).unwrap();
    assert_eq!(reopened.startup(&settings, vec![]).unwrap()["busy"], false);
    let unseen = measure(&[], || restore(&scope, &cache, false));
    assert_eq!(unseen.modules[0].source, PluginSource::File);
    assert!(unseen.modules[0].classes.is_empty() && unseen.modules[0].scan.is_none());
    assert_eq!(PROBES.load(Ordering::Relaxed), 1);
}

#[test]
fn index_rejects_forged_paths_permissions_identities_and_mismatched_scopes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    let outside = dir.path().join("modules-other").join("Other.clap");
    stub(&outside);
    stub(&root.join("Synth.clap"));
    let (scope, cache) = fixture(&root, &[PluginFormat::Clap]);
    scope.refresh(&cache, vec![]);
    let path = scope.path(&cache);
    let original: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let reject = |bad: Value| {
        fs::write(&path, bad.to_string()).unwrap();
        let restored = measure(&[], || restore(&scope, &cache, false));
        assert!(restored.modules.is_empty());
    };
    for (location, forged) in [
        ("/version", json!(VERSION + 1)),
        ("/scope", json!("different")),
        ("/records/0/format", json!("vst2")),
        ("/records/0/id", json!("a".repeat(64))),
        ("/records/0/image/fingerprint", json!("not a fingerprint")),
        ("/records/0/image/info", json!([])),
    ] {
        let mut forged_record = original.clone();
        *forged_record.pointer_mut(location).unwrap() = forged;
        reject(forged_record);
    }
    for (key, value) in [
        ("scan", json!({"outcome":"success"})),
        ("source", json!("factory")),
        ("trusted", json!(true)),
        ("classes", json!([])),
    ] {
        let mut bad = original.clone();
        bad["records"][0][key] = value;
        reject(bad);
    }
    let canonical = root.canonicalize().unwrap();
    for forged in [
        outside.canonicalize().unwrap(),
        canonical
            .join("..")
            .join("modules-other")
            .join("Other.clap"),
        canonical.join("Synth.clap:stream.clap"),
        canonical.join("Bundle.vst3").join("Child.clap"),
        PathBuf::from(r"\\server\share\Other.clap"),
    ] {
        let mut bad = original.clone();
        bad["records"][0]["path"] = json!(forged);
        bad["records"][0]["id"] = json!(discovery::module_id(forged.to_str().unwrap()));
        reject(bad);
    }
    fs::write(&path, original.to_string()).unwrap();
    let profile = dir.path().join("settings.json");
    let roots = vec![(root.clone(), PluginFormat::Clap)];
    for other in [
        Scope::new(&profile, vec![], None, true, || roots.clone()),
        Scope::new(
            &profile.with_extension("other"),
            roots.clone(),
            None,
            true,
            Vec::new,
        ),
        fixture(&root, &[PluginFormat::Vst3]).0,
    ] {
        assert_ne!(path, other.path(&cache));
        fs::copy(&path, other.path(&cache)).unwrap();
        assert!(restore(&other, &cache, false).modules.is_empty());
    }
    // Even a byte-identical second name must not make a linked file readable.
    fs::hard_link(&path, dir.path().join("alias")).unwrap();
    assert!(restore(&scope, &cache, false).modules.is_empty());
}

#[test]
fn redirected_ancestors_are_never_followed_by_restore_or_incremental_discovery() {
    use std::os::windows::fs::symlink_dir;
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("parent");
    let root = parent.join("modules");
    let outside = dir.path().join("moved");
    stub(&root.join("Module.clap"));
    let (scope, cache) = fixture(&root, &[PluginFormat::Clap]);
    scope.refresh(&cache, vec![]);
    fs::rename(&parent, &outside).unwrap();
    if let Err(e) = symlink_dir(&outside, &parent) {
        if e.raw_os_error() == Some(1314) {
            // Unprivileged symbolic links require Windows Developer Mode.
            return;
        }
        panic!("Cannot create test link: {e}");
    }
    let cold = measure(&[], || restore(&scope, &cache, false));
    assert!(cold.modules.is_empty());
    let refreshed = measure(&["walk"], || restore(&scope, &cache, true));
    assert!(refreshed.modules.iter().all(|m| m.fingerprint.is_none()));
    assert!(files::pin_module(&root.join("Module.clap")).is_err());
    let stored = dir.path().join("original-cache");
    fs::rename(&cache.0, &stored).unwrap();
    symlink_dir(&stored, &cache.0).unwrap();
    assert!(scope.load(&cache).is_none());
    assert!(scope.save(&cache, vec![]).is_err());
}

#[test]
fn incomplete_search_or_pin_check_preserves_the_last_readable_index() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    let contents = package(&root, "Used.vst3");
    fs::write(contents.join("moduleinfo.json"), metadata("Used")).unwrap();
    let sibling = root.join("Other.vst3");
    stub(&sibling);
    let (scope, cache) = fixture(&root, &[PluginFormat::Vst3]);
    let initial = scope.refresh(&cache, vec![]);
    let hash = initial.modules[1].fingerprint.clone().unwrap();
    let saved = fs::read(scope.path(&cache)).unwrap();

    // The configured root disappears for one refresh.
    let offline = dir.path().join("offline");
    fs::rename(&root, &offline).unwrap();
    let partial = restore(&scope, &cache, true);
    assert!(partial.modules.iter().any(|m| m.error.is_some()));
    assert_eq!(fs::read(scope.path(&cache)).unwrap(), saved);
    fs::rename(&offline, &root).unwrap();
    assert_eq!(restore(&scope, &cache, false).modules.len(), 2);

    // A project recheck must not persist a filtered-out sibling.
    let hidden = root.join("temporarily-absent");
    fs::rename(&sibling, &hidden).unwrap();
    let binary = contents.join("x86_64-win").join("Used.vst3");
    let mut data = fs::read(&binary).unwrap();
    data.push(42);
    fs::write(&binary, data).unwrap();
    let pin = (PluginFormat::Vst3, CID.into(), hash.clone());
    let current = scope.restore(&cache, vec![pin], false, mpsc::sync_channel(1).0);
    assert_eq!(current.modules.len(), 1);
    assert_ne!(
        current.modules[0].fingerprint.as_deref(),
        Some(hash.as_str())
    );
    assert_eq!(fs::read(scope.path(&cache)).unwrap(), saved);
    fs::rename(&hidden, &sibling).unwrap();
    assert_eq!(restore(&scope, &cache, false).modules.len(), 2);

    // An independently locked binary reports a diagnostic for this pass.
    use std::os::windows::fs::OpenOptionsExt;
    let lock = File::options()
        .read(true)
        .share_mode(0)
        .open(&sibling)
        .unwrap();
    let partial = scope.refresh(&cache, vec![]);
    assert!(partial.modules.iter().any(|m| m.error.is_some()));
    // The sibling is retained while the readable package change is saved.
    drop(lock);
    let after_lock = restore(&scope, &cache, false);
    assert_eq!(after_lock.modules.len(), 2);
    assert_eq!(
        after_lock.modules[0].fingerprint,
        initial.modules[0].fingerprint
    );
    assert_eq!(
        after_lock.modules[1].fingerprint,
        current.modules[0].fingerprint
    );
    let complete = restore(&scope, &cache, true);
    assert!(complete.modules.iter().all(|m| m.fingerprint.is_some()));
    assert_ne!(fs::read(scope.path(&cache)).unwrap(), saved);
    fs::remove_file(&sibling).unwrap();
    assert_eq!(restore(&scope, &cache, true).modules.len(), 1);
    assert_eq!(scope.load(&cache).unwrap().len(), 1);
}

#[test]
fn locked_package_metadata_cannot_erase_classes_or_block_other_updates() {
    use std::os::windows::fs::OpenOptionsExt;
    for preferred in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("modules");
        let contents = package(&root, "A.vst3");
        let info = if preferred {
            fs::create_dir(contents.join("Resources")).unwrap();
            contents.join("Resources").join("moduleinfo.json")
        } else {
            contents.join("moduleinfo.json")
        };
        fs::write(&info, metadata("Original")).unwrap();
        let (scope, cache) = fixture(&root, &[PluginFormat::Vst3]);
        let first = scope.refresh(&cache, vec![]);
        let hash = first.modules[0].fingerprint.clone().unwrap();
        let pin = (PluginFormat::Vst3, CID.to_owned(), hash.clone());
        let saved = fs::read(scope.path(&cache)).unwrap();
        let lock = File::options()
            .read(true)
            .share_mode(0)
            .open(&info)
            .unwrap();
        for check in [false, true] {
            let view = scope.restore(&cache, vec![pin.clone()], check, mpsc::sync_channel(1).0);
            assert_eq!(view.modules[0].fingerprint.as_ref(), Some(&hash));
            assert!(view.modules[0].error.is_some() && view.modules[0].classes.is_empty());
            assert_eq!(fs::read(scope.path(&cache)).unwrap(), saved);
        }
        stub(&root.join("B.vst3"));
        fs::create_dir(root.join("Broken.vst3")).unwrap();
        let partial = scope.refresh(&cache, vec![]);
        assert!(partial.modules[0].error.is_some());
        drop(lock);
        let restored = measure(&[], || restore(&scope, &cache, false));
        assert_eq!(restored.modules[0].classes[0].name, "Original");
        assert!(
            restored
                .modules
                .iter()
                .any(|m| m.path.ends_with("B.vst3") && m.fingerprint.is_some())
        );
        assert!(
            restored
                .modules
                .iter()
                .all(|m| !m.path.ends_with("Broken.vst3"))
        );

        // A completed read of invalid JSON is a real update, not a lock.
        fs::write(&info, b"{").unwrap();
        let invalid = restore(&scope, &cache, true);
        assert!(invalid.modules[0].error.is_some());
        let warm = restore(&scope, &cache, false);
        assert!(warm.modules[0].error.is_some() && warm.modules[0].classes.is_empty());
        fs::write(&info, metadata("Restored")).unwrap();
        assert_eq!(
            restore(&scope, &cache, true).modules[0].classes[0].name,
            "Restored"
        );
    }
}

#[test]
fn preference_toggle_keeps_the_scope_but_changes_the_next_startup_search() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    stub(&root.join("One.clap"));
    let launch = vec![(root.clone(), PluginFormat::Clap)];
    let profile = dir.path().join("settings.json");
    let mut settings = SettingsStore::open(profile.clone());
    let mut m = Manager::default();
    m.set_roots(launch.clone());
    let page = m.desktop_list(&settings, false);
    let paths =
        serde_json::from_value(json!([{"path":root,"format":"clap","enabled":true}])).unwrap();
    m.set_paths(
        &mut settings,
        page["paths_version"].as_str().unwrap(),
        paths,
        false,
        false,
        Some(true),
    )
    .unwrap();
    m.startup(&settings, vec![]).unwrap();
    finish(&mut m);
    assert_eq!(m.catalog.modules.len(), 1);
    let page = m.desktop_list(&settings, false);
    let paths =
        serde_json::from_value(json!([{"path":root,"format":"clap","enabled":true}])).unwrap();
    m.set_paths(
        &mut settings,
        page["paths_version"].as_str().unwrap(),
        paths,
        false,
        false,
        Some(false),
    )
    .unwrap();
    assert_eq!(m.catalog.modules.len(), 1);
    stub(&root.join("Two.clap"));
    let mut next = Manager::default();
    next.set_roots(launch);
    next.restore_launch_folders(&SettingsStore::open(profile), vec![]);
    finish(&mut next);
    assert_eq!(next.catalog.modules.len(), 1);
}
