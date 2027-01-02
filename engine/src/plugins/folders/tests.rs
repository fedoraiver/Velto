use super::*;
use std::fs;

fn folder(path: PathBuf, format: PluginFormat, enabled: bool) -> Folder {
    Folder {
        path: path.to_str().unwrap().to_owned(),
        format,
        enabled,
    }
}

#[test]
fn plugin_folders_reject_duplicates_and_relative_or_unbounded_lists() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("Instruments");
    let row = folder(p.clone(), PluginFormat::Vst2, true);
    let duplicate = folder(
        dir.path()
            .join(if cfg!(target_os = "macos") {
                "Instruments"
            } else {
                "instruments"
            })
            .join(""),
        PluginFormat::Vst2,
        false,
    );
    assert!(Selection::checked(vec![row.clone(), duplicate], &[]).is_err());
    assert!(Selection::checked(vec![row.clone(); MAX_PATHS + 1], &[]).is_err());
    assert!(Selection::checked(vec![row, folder(p, PluginFormat::Vst3, true)], &[]).is_ok());
    for path in [
        PathBuf::from("relative"),
        dir.path().join("..").join("outer"),
    ] {
        assert!(Selection::checked(vec![folder(path, PluginFormat::Clap, true)], &[]).is_err());
    }
    #[cfg(windows)]
    for path in [
        r"\\server\share\folder",
        r"\\?\C:\files",
        r"C:\",
        r"C:\data:other",
    ] {
        assert!(
            Selection::checked(vec![folder(path.into(), PluginFormat::Vst2, true)], &[]).is_err()
        );
    }
}

#[test]
fn plugin_folders_custom_paths_are_only_used_by_the_verified_desktop() {
    let dir = tempfile::tempdir().unwrap();
    let base = vec![
        (dir.path().join("first"), PluginFormat::Clap),
        (dir.path().join("second"), PluginFormat::Vst3),
    ];
    let extras = dir.path().join("desktop");
    let selection = Selection::checked(
        vec![
            folder(base[0].0.clone(), PluginFormat::Clap, false),
            folder(base[1].0.clone(), PluginFormat::Vst3, true),
            folder(extras.clone(), PluginFormat::Vst2, true),
            folder(extras.clone(), PluginFormat::Clap, false),
        ],
        &base,
    )
    .unwrap();
    let mut private = base.clone();
    let mut other = base.clone();
    selection.apply(&mut private, true);
    selection.apply(&mut other, false);
    assert_eq!(other, [base[1].clone()]);
    assert_eq!(private, [base[1].clone(), (extras, PluginFormat::Vst2)]);
    let mut cleared = base;
    Selection::checked(vec![], &cleared)
        .unwrap()
        .apply(&mut cleared, true);
    assert!(cleared.is_empty());
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn plugin_folders_keep_cleared_launch_scopes_separate_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mut settings = SettingsStore::open(file.clone());
    let mut manager = Manager::default();
    let root = |name: &str| (dir.path().join(name), PluginFormat::Vst2);
    manager.set_roots(vec![root("A")]);
    let page = manager.desktop_list(&settings, false);
    let version = page["paths_version"].as_str().unwrap();
    manager.check_folder_version(&settings, version).unwrap();
    manager
        .set_paths(&mut settings, version, vec![], false, false, None)
        .unwrap();
    assert_eq!(
        manager
            .check_folder_version(&settings, version)
            .unwrap_err()
            .0,
        "conflict"
    );
    assert!(manager.job.is_none());
    manager.set_roots(vec![root("B")]);
    for reset in [false, true] {
        let page = manager.desktop_list(&settings, false);
        manager
            .set_paths(
                &mut settings,
                page["paths_version"].as_str().unwrap(),
                vec![],
                reset,
                false,
                None,
            )
            .unwrap();
        let reopened = SettingsStore::open(file.clone());
        let mut other = Manager::default();
        #[cfg(windows)]
        other.set_roots(vec![root("a"), root("A")]);
        #[cfg(target_os = "macos")]
        {
            other.set_roots(vec![root("a")]);
            assert_eq!(
                other.desktop_list(&reopened, false)["search_paths"][0]["enabled"],
                true
            );
            other.set_roots(vec![root("A"), root("A")]);
        }
        let rows = other.desktop_list(&reopened, false);
        assert_eq!(rows["search_paths"].as_array().unwrap().len(), 1);
        assert_eq!(rows["search_paths"][0]["enabled"], false);
        assert_eq!(
            manager.desktop_list(&reopened, false)["search_paths"][0]["enabled"],
            reset
        );
    }
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[test]
fn plugin_folders_save_reopen_search_conflict_and_reset_use_only_temporary_roots() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mut settings = SettingsStore::open(file.clone());
    let mut manager = Manager::default();
    let original = dir.path().join("launch");
    let custom = dir.path().join("extra");
    fs::create_dir(&original).unwrap();
    fs::create_dir(&custom).unwrap();
    for root in [&original, &custom] {
        fs::write(root.join("fixture.clap"), b"invalid, no plugin code").unwrap();
    }
    manager.set_roots(vec![(original.clone(), PluginFormat::Clap)]);
    let initial = manager.desktop_list(&settings, false);
    let initial_id = initial["paths_version"].as_str().unwrap();
    let paths = vec![
        folder(original.clone(), PluginFormat::Clap, false),
        folder(custom.clone(), PluginFormat::Clap, true),
    ];
    manager
        .set_paths(&mut settings, initial_id, paths, false, true, None)
        .unwrap();
    super::super::tests::finish(&mut manager);
    let page = manager.desktop_list(&settings, false);
    assert_eq!(page["modules"].as_array().unwrap().len(), 1);
    assert!(
        page["modules"][0]["path"]
            .as_str()
            .unwrap()
            .contains("extra")
    );
    assert_eq!(page["search_paths"][0]["enabled"], false);
    assert_eq!(page["search_paths"][1]["source"], "custom");
    assert!(manager.list().get("search_paths").is_none());
    assert!(
        settings.describe()["settings"]
            .get("plugin_folders")
            .is_none()
    );
    assert_eq!(
        manager
            .set_paths(&mut settings, initial_id, vec![], false, false, None)
            .unwrap_err()
            .0,
        "conflict"
    );
    let mut reopened = SettingsStore::open(file);
    assert_eq!(
        manager.desktop_list(&reopened, false)["search_paths"],
        page["search_paths"]
    );
    assert!(reopened.plugin_folders().for_roots(&[]).is_none());
    assert!(
        reopened
            .plugin_folders()
            .for_roots(&[(original, PluginFormat::Vst2)])
            .is_none()
    );
    let empty = manager
        .set_paths(
            &mut reopened,
            page["paths_version"].as_str().unwrap(),
            vec![],
            false,
            false,
            None,
        )
        .unwrap();
    assert_eq!(empty["search_paths"].as_array().unwrap().len(), 1);
    assert_eq!(empty["search_paths"][0]["enabled"], false);
    let reset = manager
        .set_paths(
            &mut reopened,
            empty["paths_version"].as_str().unwrap(),
            vec![],
            true,
            false,
            None,
        )
        .unwrap();
    assert_eq!(reset["search_paths"], initial["search_paths"]);
}

#[test]
fn audio_unit_bundles_are_never_file_search_roots() {
    for format in [PluginFormat::Auv2, PluginFormat::Auv3] {
        let row = Folder {
            format,
            path: format!("/example/Keys.{}", format.extension()),
            enabled: true,
        };
        assert!(matches!(
            Selection::checked(vec![row], &[]),
            Err(("invalid", _))
        ));
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn startup_preference_is_versioned_without_replacing_inherited_folders_or_catalog() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mut settings = SettingsStore::open(file.clone());
    let mut manager = Manager::default();
    let root = dir.path().join("launch");
    manager.set_roots(vec![(root.clone(), PluginFormat::Clap)]);
    manager.catalog.discovered = true;
    let initial = manager.desktop_list(&settings, false);
    assert_eq!(initial["check_on_startup"], false);
    let original = initial["paths_version"].as_str().unwrap();
    let enabled = manager
        .set_paths(
            &mut settings,
            original,
            vec![folder(root, PluginFormat::Clap, true)],
            false,
            false,
            Some(true),
        )
        .unwrap();
    assert_ne!(enabled["paths_version"], original);
    assert_eq!(enabled["check_on_startup"], true);
    assert_eq!(enabled["search_paths"], initial["search_paths"]);
    assert_eq!(enabled["discovered"], true);
    assert!(!manager.busy());
    assert!(manager.list().get("check_on_startup").is_none());
    assert!(
        settings.describe()["settings"]
            .get("plugin_folders")
            .is_none()
    );
    assert_eq!(
        manager
            .set_paths(&mut settings, original, vec![], false, false, Some(false))
            .unwrap_err()
            .0,
        "conflict"
    );
    let mut reopened = SettingsStore::open(file.clone());
    assert!(reopened.plugin_folders().check_on_startup());
    assert!(
        reopened
            .plugin_folders()
            .for_roots(&manager.roots)
            .is_none()
    );
    let cleared = manager
        .set_paths(
            &mut reopened,
            enabled["paths_version"].as_str().unwrap(),
            vec![],
            false,
            false,
            None,
        )
        .unwrap();
    assert_eq!(cleared["check_on_startup"], true);
    assert_eq!(cleared["discovered"], false);
    assert_eq!(cleared["search_paths"][0]["enabled"], false);
    let reset = manager
        .set_paths(
            &mut reopened,
            cleared["paths_version"].as_str().unwrap(),
            vec![],
            true,
            false,
            Some(false),
        )
        .unwrap();
    assert_eq!(reset["paths_version"], original);
    assert!(
        !SettingsStore::open(file)
            .plugin_folders()
            .check_on_startup()
    );
}
