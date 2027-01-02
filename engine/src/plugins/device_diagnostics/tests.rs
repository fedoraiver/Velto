//! Synthetic catalog records, references and version observations only.
use super::*;
use crate::plugin_state::Snapshot;
use velto_protocol::plugins::{PluginModule, PluginSource};

const CID: &str = "org.example.Echo";

fn module(format: PluginFormat, cid: &str, fingerprint: &str) -> PluginModule {
    serde_json::from_value(json!({
        "format":format, "id":"module", "path":"private", "fingerprint":fingerprint,
        "source":"cache", "duplicates":[], "scan":{"outcome":"success"},
        "classes":[{"cid":cid,"name":"Same name","vendor":"Example","role":"effect"}],
    }))
    .unwrap()
}

#[test]
fn device_evidence_never_combines_a_pin_with_another_modules_class() {
    let hash = "a".repeat(64);
    let mut manager = Manager::default();
    manager.catalog.discovered = true;
    let inspect = |m: &Manager| m.processor_status(PluginFormat::Clap, CID, Some(&hash));
    let other = module(PluginFormat::Clap, CID, &"b".repeat(64));
    let mut wrong_class = module(PluginFormat::Clap, "org.example.echo", &hash);
    wrong_class.id = "pinned".into();
    manager.catalog.modules = vec![other, wrong_class];
    for _ in 0..2 {
        let evidence = inspect(&manager);
        assert_eq!(evidence.status, "fingerprint_mismatch");
        assert_eq!(evidence.class_fingerprint, "mismatch");
        assert_eq!(evidence.different_fingerprint_modules, Some(1));
        assert!(matches!(evidence.pinned_module, Pin::ClassIdMismatch));
        manager.catalog.modules.reverse();
    }
    manager.catalog.modules[1] = module(PluginFormat::Vst2, "ABCD0001", &hash);
    assert!(matches!(
        inspect(&manager).pinned_module,
        Pin::FormatMismatch
    ));
    manager.catalog.modules[1] = module(PluginFormat::Clap, CID, &hash);
    let exact = inspect(&manager);
    assert_eq!(exact.status, "unauthorized");
    assert_eq!(exact.class_fingerprint, "match");
    assert!(matches!(exact.pinned_module, Pin::ScanMatch));
    assert_eq!(exact.different_fingerprint_modules, Some(1));

    manager.catalog.modules[0] = module(PluginFormat::Clap, "org.example.Other", &hash);
    for _ in 0..2 {
        let evidence = inspect(&manager);
        assert_eq!(evidence.status, "unauthorized");
        assert_eq!(evidence.class_fingerprint, "unknown");
        assert!(matches!(evidence.pinned_module, Pin::ConflictingScans));
        manager.catalog.modules.reverse();
    }
}

#[test]
fn device_evidence_distinguishes_missing_metadata_and_rejected_scans() {
    let hash = "a".repeat(64);
    let mut manager = Manager::default();
    let inspect = |m: &Manager| m.processor_status(PluginFormat::Vst2, "ABCD0001", Some(&hash));
    let mut entry = module(PluginFormat::Vst2, "abcd0001", &hash);
    manager.catalog.modules.push(entry.clone());
    assert!(matches!(inspect(&manager).pinned_module, Pin::Unknown));
    manager.catalog.discovered = true;
    assert!(matches!(inspect(&manager).pinned_module, Pin::ScanMatch));
    manager.catalog.busy = true;
    assert!(matches!(inspect(&manager).pinned_module, Pin::Unknown));
    manager.catalog.busy = false;
    manager.catalog.error = Some("Incomplete".into());
    assert_eq!(inspect(&manager).different_fingerprint_modules, None);
    manager.catalog.error = None;
    entry.scan.as_mut().unwrap().outcome = ScanOutcome::UnsupportedLayout;
    entry.error = Some("Unsupported layout".into());
    manager.catalog.modules[0] = entry.clone();
    let failed = inspect(&manager);
    assert!(matches!(failed.pinned_module, Pin::ScanFailed));
    assert_eq!(failed.status, "missing");
    assert_eq!(failed.class_fingerprint, "unknown");
    entry.scan = None;
    entry.error = None;
    entry.source = PluginSource::File;
    entry.classes.clear();
    manager.catalog.modules[0] = entry;
    assert!(matches!(inspect(&manager).pinned_module, Pin::Unverified));

    let cid = "0123456789ABCDEF0123456789ABCDEF";
    let mut metadata = module(PluginFormat::Vst3, cid, &hash);
    metadata.scan = None;
    metadata.source = PluginSource::ModuleInfo;
    manager.catalog.modules = vec![metadata];
    let inspect = |m: &Manager| m.processor_status(PluginFormat::Vst3, cid, Some(&hash));
    assert!(matches!(
        inspect(&manager).pinned_module,
        Pin::MetadataMatch
    ));
    manager.catalog.modules[0].error = Some("Invalid metadata".into());
    let invalid = inspect(&manager);
    assert!(matches!(invalid.pinned_module, Pin::Unverified));
    assert_eq!(invalid.class_fingerprint, "unknown");
    manager.catalog.modules[0].error = None;
    for missing in [None, Some(String::new())] {
        manager.catalog.modules[0].fingerprint = missing;
        let evidence = inspect(&manager);
        assert_eq!(evidence.class_fingerprint, "unknown");
        assert_eq!(evidence.different_fingerprint_modules, Some(0));
    }
}

#[test]
fn device_evidence_checks_state_keys_streams_and_versions_without_reading_blobs() {
    let device = PluginDevice::new(PluginFormat::Clap, "fx".into(), CID, None, false).unwrap();
    let snapshot = Snapshot {
        component: vec![42],
        controller: None,
    };
    let mut state = StateRef::capture(&device.plugin_id(), 1, &snapshot).unwrap();
    let check = |state: &StateRef| state_evidence(&device, Some(state))["status"].clone();
    assert_eq!(state_evidence(&device, None)["status"], "absent");
    assert_eq!(check(&state), "reference_match");
    state.controller = Some(state.component.clone());
    assert_eq!(check(&state), "unexpected_controller");
    state.controller = None;
    state.version = u32::MAX;
    assert_eq!(check(&state), "state_version_mismatch");
    state.plugin = device.format.plugin_id("org.example.echo");
    assert_eq!(check(&state), "class_id_mismatch");
    state.plugin = "vst2_ABCD0001".into();
    assert_eq!(check(&state), "format_mismatch");
    state.plugin = "opaque".into();
    assert_eq!(check(&state), "unknown");
}

#[test]
fn device_evidence_compares_only_observed_and_declared_product_versions() {
    let mut running = MappingTarget {
        generation: 7,
        instance: "fx".into(),
        module: "example".into(),
        fingerprint: "a".repeat(64),
        class_id: "0123456789ABCDEF0123456789ABCDEF".into(),
        version: "1.2.3".into(),
        writable: false,
    };
    let evidence = version_evidence(Some(&running), Some("1.2.2"));
    assert_eq!(evidence["adapter_comparison"], "version_changed");
    assert_eq!(evidence["adapter_target"], "1.2.2");
    assert_eq!(evidence["running"], "1.2.3");
    assert_eq!(evidence["generation"], 7);
    assert_eq!(
        version_evidence(Some(&running), Some("1.2.3"))["adapter_comparison"],
        "match"
    );
    assert_eq!(
        version_evidence(Some(&running), None)["adapter_comparison"],
        "unknown"
    );
    for version in ["", "   ", "1.2.3\n", &"v".repeat(33)] {
        running.version = version.into();
        let evidence = version_evidence(Some(&running), Some("1.2.3"));
        assert_eq!(evidence["adapter_comparison"], "unknown");
        assert!(evidence["running"].is_null());
    }
}

#[test]
fn audio_unit_registration_is_not_ready_for_host_controls_before_validation() {
    let cid = "61756D756162636441424344";
    let hash = "a".repeat(64);
    let mut manager = Manager::default();
    manager.catalog.discovered = true;
    for format in [PluginFormat::Auv2, PluginFormat::Auv3] {
        let mut row = module(format, cid, &hash);
        let inspect = |m: &Manager| m.processor_status(format, cid, Some(&hash)).status;
        row.source = PluginSource::ModuleInfo;
        manager.catalog.modules = vec![row.clone()];
        assert_eq!(inspect(&manager), "scan_required");
        row.source = PluginSource::Factory;
        manager.catalog.modules = vec![row.clone()];
        assert_eq!(inspect(&manager), "unauthorized");
        row.error = Some("Failed".into());
        row.scan.as_mut().unwrap().outcome = ScanOutcome::Failed;
        manager.catalog.modules = vec![row];
        assert_eq!(inspect(&manager), "scan_required");
    }
}
