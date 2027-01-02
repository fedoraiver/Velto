//! Synthetic progress frames and temporary non-executable files only.
use super::*;
use crate::plugins::diagnostics::{ProbeExit, Progress, TIMEOUT, deadline, decode, layout_error};
use velto_protocol::plugins::{DeclaredIo, PluginRole, ScanOutcome, ScanStage};

const VST2_ID: &str = "ABCD1000";

fn class(role: PluginRole) -> PluginClass {
    PluginClass {
        role,
        cid: VST2_ID.into(),
        plugin_id: String::new(),
        name: "Synthetic".into(),
        vendor: "Fixture".into(),
    }
}

fn vst2_report(inputs: i32, outputs: i32, synth: bool) -> Report {
    let io = DeclaredIo { inputs, outputs };
    let class = class(if synth {
        PluginRole::Instrument
    } else {
        PluginRole::Effect
    });
    let progress = serde_json::to_string(&Progress::Declaration(io, class.clone())).unwrap();
    let result = match layout_error(io) {
        Some(reason) => Err(reason.to_owned()),
        None => Ok(Scan {
            classes: vec![class],
            discardable: false,
        }),
    };
    let teardown = if result.is_ok() {
        "VELTO_PROGRESS {\"Stage\":\"finalizing\"}\n"
    } else {
        ""
    };
    let frame = format!(
        "VELTO_PROGRESS {progress}\n{teardown}VELTO_PLUGIN {}\n",
        serde_json::to_string(&result).unwrap()
    );
    decode(
        PluginFormat::Vst2,
        frame.as_bytes(),
        ProbeExit::Normal,
        Duration::from_millis(52),
        Duration::from_secs(30),
    )
}

fn vst2_module() -> PluginModule {
    serde_json::from_value(json!({
        "id":"synthetic", "path":"Fixture.dll", "format":"vst2",
        "fingerprint":"a".repeat(64), "source":"file", "classes":[], "duplicates":[]
    }))
    .unwrap()
}

#[test]
fn obsolete_vst2_failures_remain_failures_until_fresh_evidence() {
    let prior = "VST2 supports 0 to 16 input channels and 1 to 34 output channels.";
    let old = "VST2 supports 0 to 8 input channels and 1 to 32 output channels.";
    for (inputs, outputs, synth, reason) in [
        (16, 8, false, old),
        (17, 35, false, prior),
        (0, 128, true, prior),
        (0, 34, true, old),
        (
            1,
            2,
            true,
            "VST2 needs zero or one stereo input and 1 to 16 stereo outputs",
        ),
        (
            2,
            2,
            true,
            "VST2 instruments with audio inputs are unsupported",
        ),
    ] {
        let mut module = vst2_module();
        let mut previous = vst2_report(inputs, outputs, synth);
        previous.identity = Some(previous.result.as_ref().unwrap().classes[0].clone());
        previous.result = Err(reason.into());
        previous.scan.as_mut().unwrap().outcome = ScanOutcome::UnsupportedLayout;
        assert!(previous.valid(PluginFormat::Vst2));
        install(&mut module, previous, PluginSource::Cache);
        assert_eq!(module.error.as_deref(), Some(reason));
        assert_eq!(module.scan.unwrap().declared_io.unwrap().inputs, inputs);
        assert_eq!(module.scan.unwrap().declared_io.unwrap().outputs, outputs);
        assert_eq!(module.classes[0].cid, VST2_ID);
        let fresh = vst2_report(inputs, outputs, synth);
        assert!(fresh.valid(PluginFormat::Vst2));
        assert_eq!(
            fresh.diagnostic(PluginFormat::Vst2).outcome,
            ScanOutcome::Success
        );
    }
}

#[test]
fn only_explicit_timeout_retries_get_the_longer_deadline() {
    let mut module = vst2_module();
    assert_eq!(deadline(&module), Duration::from_secs(30));
    let mut counts = [0usize; 4];
    for i in 0..249 {
        let result = match i {
            0..218 => Ok(Scan {
                classes: vec![class(PluginRole::Effect)],
                discardable: false,
            }),
            218..222 => Err(TIMEOUT.to_owned()),
            222..244 => {
                Err("VST2 needs zero or one stereo input and 1 to 16 stereo outputs".to_owned())
            }
            _ => Err("VST2 instruments with audio inputs are unsupported".to_owned()),
        };
        let old: Report = serde_json::from_value(json!({"result":result})).unwrap();
        install(&mut module, old, PluginSource::Cache);
        let scan = module.scan.unwrap();
        assert_eq!(
            (scan.stage, scan.elapsed_ms, scan.limit_ms, scan.declared_io),
            (None, None, None, None)
        );
        let slot = match scan.outcome {
            ScanOutcome::Success => 0,
            ScanOutcome::Timeout => 1,
            ScanOutcome::UnsupportedLayout
                if module.error.as_deref().unwrap().contains("stereo") =>
            {
                2
            }
            ScanOutcome::UnsupportedLayout => 3,
            _ => panic!("Unexpected outcome"),
        };
        counts[slot] += 1;
        assert_eq!(deadline(&module).as_secs(), if slot == 1 { 60 } else { 30 });
    }
    assert_eq!(counts, [218, 4, 22, 5]);
    for (message, outcome) in [
        (
            "Plug-in scanner exited unexpectedly (exit code: 3)",
            ScanOutcome::Crash,
        ),
        (
            "Vendor message: Plug-in scanner timed out",
            ScanOutcome::Failed,
        ),
    ] {
        install(
            &mut module,
            Err(message.to_owned()).into(),
            PluginSource::Cache,
        );
        assert_eq!(module.scan.unwrap().outcome, outcome);
        assert_eq!(deadline(&module).as_secs(), 30);
    }
}

#[test]
fn last_flushed_stage_survives_abnormal_exit_and_isolated_cache_reload() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    for name in ["A", "B", "C", "D"] {
        stub(&root.join(format!("{name}.vst3")));
    }
    let cache = Cache(dir.path().join("cache"));
    let roots = [(root, PluginFormat::Vst3)];
    let mut catalog = discovery::discover(&roots, &cache);
    let input = b"unrelated vendor output\nVELTO_PROGRESS {\"Stage\":\"loading\"}\nVELTO_PROGRESS {\"Stage\":\"initializing\"}\nVELTO_PROGRESS {";
    let success = b"VELTO_PLUGIN {\"Ok\":{\"classes\":[],\"discardable\":false}}\n";
    let replies = [
        (input.as_slice(), ProbeExit::Timeout, ScanOutcome::Timeout),
        (
            input.as_slice(),
            ProbeExit::Crash("status 3".into()),
            ScanOutcome::Crash,
        ),
        (input.as_slice(), ProbeExit::Normal, ScanOutcome::Failed),
        (success.as_slice(), ProbeExit::Normal, ScanOutcome::Success),
    ];
    for (module, (bytes, exit, expected)) in catalog.modules.iter_mut().zip(replies) {
        let hash = module.fingerprint.clone().unwrap();
        scan_controlled(module, &cache, hash, &Cancellation::default(), |_, _| {
            decode(
                PluginFormat::Vst3,
                bytes,
                exit,
                Duration::from_millis(30_004),
                Duration::from_secs(30),
            )
        })
        .unwrap();
        let scan = module.scan.unwrap();
        assert_eq!(scan.outcome, expected);
        assert_eq!(scan.elapsed_ms, Some(30_004));
        assert_eq!(scan.limit_ms, Some(30_000));
        assert_eq!(
            scan.stage,
            Some(if expected == ScanOutcome::Success {
                ScanStage::Complete
            } else {
                ScanStage::Initializing
            })
        );
        assert_eq!(scan.declared_io, None);
        assert_eq!(module.error.is_some(), expected != ScanOutcome::Success);
    }
    let restored = discovery::discover(&roots, &cache);
    assert_eq!(restored.modules.len(), 4);
    assert!(restored.error.is_none());
    for (original, cached) in catalog.modules.iter().zip(&restored.modules) {
        assert_eq!(cached.source, PluginSource::Cache);
        assert_eq!(original.scan, cached.scan);
        assert_eq!(original.error, cached.error);
    }
}

#[test]
fn a_failed_factory_keeps_static_package_identity_for_display_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    let contents = package(&root, "Fixture.vst3");
    fs::write(contents.join("moduleinfo.json"), metadata("Static")).unwrap();
    let cache = Cache(dir.path().join("cache"));
    let roots = [(root, PluginFormat::Vst3)];
    let read = || discovery::discover(&roots, &cache);
    let mut module = read().modules.pop().unwrap();
    let hash = module.fingerprint.clone().unwrap();
    scan_one(
        &mut module,
        &cache,
        hash.clone(),
        |_, _| Err(TIMEOUT.into()),
    )
    .unwrap();
    assert_eq!(module.classes[0].name, "Static");
    let manager = Manager {
        catalog: read(),
        ..Default::default()
    };
    let cached = &manager.catalog.modules[0];
    assert_eq!(cached.source, PluginSource::Cache);
    assert_eq!(cached.scan.unwrap().outcome, ScanOutcome::Timeout);
    assert_eq!(cached.classes[0].name, "Static");
    assert!(!manager.matches_processor(&cached.id, &hash, CID));
}

#[test]
fn vst2_reports_keep_declared_counts_for_valid_and_invalid_layouts() {
    for (inputs, outputs, synth) in [
        (0, 1, true),
        (2, 32, false),
        (1, 2, false),
        (4, 2, false),
        (2, 3, false),
        (2, 2, true),
        (8, 32, true),
        (16, 8, false),
        (0, 34, true),
        (17, 2, false),
        (2, 35, false),
        (2, 36, false),
        (17, 2, true),
        (64, 128, true),
        // These are metadata only. Launch must budget native buffers separately.
        (i32::MAX, 2, false),
    ] {
        let report = vst2_report(inputs, outputs, synth);
        assert_eq!(report.scan.unwrap().outcome, ScanOutcome::Success);
        assert!(report.valid(PluginFormat::Vst2));
    }
    for (inputs, outputs, synth) in [(-1, 2, false), (2, 0, false), (17, -1, true)] {
        let report = vst2_report(inputs, outputs, synth);
        let scan = report.scan.unwrap();
        assert_eq!(scan.outcome, ScanOutcome::UnsupportedLayout);
        assert_eq!(scan.declared_io, Some(DeclaredIo { inputs, outputs }));
        assert_eq!(scan.stage, Some(ScanStage::CheckingLayout));
        assert_eq!(report.identity.unwrap().cid, VST2_ID);
        assert!(report.result.is_err());
    }
}

#[test]
fn rejected_layout_keeps_identity_without_claiming_a_usable_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    fs::create_dir_all(&root).unwrap();
    vst2_stub(&root, "Fixture");
    let cache = Cache(dir.path().join("cache"));
    let roots = [(root, PluginFormat::Vst2)];
    let mut module = discovery::discover(&roots, &cache).modules.pop().unwrap();
    let hash = module.fingerprint.clone().unwrap();
    scan_controlled(
        &mut module,
        &cache,
        hash.clone(),
        &Cancellation::default(),
        |_, _| vst2_report(17, 0, true),
    )
    .unwrap();
    let mut manager = Manager {
        catalog: discovery::discover(&roots, &cache),
        ..Default::default()
    };
    let restored = &manager.catalog.modules[0];
    assert_eq!(restored.source, PluginSource::Cache);
    assert_eq!(restored.scan, module.scan);
    assert_eq!(restored.classes[0].role, PluginRole::Instrument);
    assert!(manager.unsupported_vst2_layout(VST2_ID, &hash));
    assert_eq!(
        manager
            .processor_status(PluginFormat::Vst2, VST2_ID, Some(&hash))
            .status,
        "missing"
    );
    let mut good = vst2_module();
    good.id = "another".into();
    install(&mut good, vst2_report(2, 2, false), PluginSource::Cache);
    manager.catalog.modules.push(good);
    let view = manager.list();
    for i in 0..2 {
        assert_eq!(
            view["modules"][i]["classes"][0]["plugin_id"],
            "vst2_ABCD1000"
        );
        assert_eq!(view["modules"][i]["duplicates"], json!([]));
    }
    assert!(view["modules"][0]["error"].is_string());
    assert!(view["modules"][1]["error"].is_null());
    let file = cache.0.join(&module.id);
    let mut bad: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    bad["scan"]["outcome"] = json!("success");
    fs::write(file, bad.to_string()).unwrap();
    assert_eq!(
        discovery::discover(&roots, &cache).modules[0].source,
        PluginSource::File
    );
}

#[test]
fn cancellation_owns_one_connection_and_preserves_the_previous_cache() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("modules");
    stub(&root.join("Silent.vst3"));
    let cache = Cache(dir.path().join("cache"));
    let mut module = discovery::discover(&[(root, PluginFormat::Vst3)], &cache)
        .modules
        .pop()
        .unwrap();
    let hash = module.fingerprint.clone().unwrap();
    let complete = Cancellation::default();
    scan_controlled(&mut module, &cache, hash.clone(), &complete, |_, _| {
        Ok(Scan {
            classes: vec![],
            discardable: false,
        })
        .into()
    })
    .unwrap();
    assert!(!complete.request());
    let file = cache.0.join(&module.id);
    let before = fs::read(&file).unwrap();
    let cancel = Cancellation::default();
    let manager = Manager {
        active_scan: Some(ActiveScan {
            owner: Some(42),
            id: "one".into(),
            cancel: cancel.clone(),
        }),
        ..Default::default()
    };
    assert!(manager.list().get("scan_id").is_none());
    assert_eq!(manager.cancel_scan(41, "one").unwrap_err().0, "denied");
    assert_eq!(manager.cancel_scan(42, "old").unwrap()["cancelled"], false);
    scan_controlled(&mut module, &cache, hash.clone(), &cancel, |_, _| {
        assert_eq!(manager.cancel_scan(42, "one").unwrap()["cancelled"], true);
        Err(TIMEOUT.to_owned()).into()
    })
    .unwrap();
    scan_controlled(&mut module, &cache, hash, &cancel, |_, _| {
        panic!("Cancelled before launch")
    })
    .unwrap();
    assert_eq!(before, fs::read(file).unwrap());
    assert_eq!(module.error, None);
    assert_eq!(module.scan.unwrap().outcome, ScanOutcome::Success);
}

#[test]
fn pinned_unsupported_layout_is_rejected_before_a_project_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("silent.velto");
    let source = "velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\ntrack keys \"Keys\"\nend\nfinish\n";
    fs::write(&path, source).unwrap();
    let mut session = crate::session::Session::open(path.clone(), dir.path().join("settings.json"));
    let mut module = vst2_module();
    install(&mut module, vst2_report(17, 0, true), PluginSource::Cache);
    session.discovery.catalog.discovered = true;
    session.discovery.catalog.modules.push(module);
    let mut send = |request: Value| -> Value {
        serde_json::from_str(&session.dispatch_from(
            7,
            serde_json::from_value(request).unwrap(),
            "mcp",
        ))
        .unwrap()
    };
    let revision = send(json!({"op":"source"}))["result"]["revision"].clone();
    let mut add = json!({"op":"edit_plugin_device", "revision":revision, "action":"add", "track":"keys",
        "new_instance":"rack", "format":"vst2", "class_id":"abcd1000", "fingerprint":"A".repeat(64)});
    let rejected = send(add.clone());
    assert_eq!(rejected["code"], "invalid");
    assert!(rejected["error"].as_str().unwrap().contains("layout"));
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    add["fingerprint"] = Value::Null;
    assert_eq!(send(add)["ok"], true);
}
