use super::*;
use crate::{Document, Studio, editor::live_tests::click, plugins::placement};

fn module(index: usize) -> Value {
    let (format, ext) = [("vst2", "dll"), ("vst3", "vst3"), ("clap", "clap")][index % 3];
    json!({
        "id":format!("module-{index}"), "format":format, "path":format!("Fixture{index}.{ext}"),
        "fingerprint":format!("{index:064x}"), "source":"file",
        "classes":[], "duplicates":[], "error":null
    })
}

fn page(modules: Vec<Value>) -> Value {
    json!({"ok":true, "result":{
        "busy":false, "discovered":true, "modules":modules, "error":null,
        "paths_version":"folders", "search_paths":[]
    }})
}

fn busy() -> Value {
    json!({"ok":true, "result":{"busy":true, "discovered":true, "modules":[], "error":null}})
}

fn accepted(id: &str) -> Value {
    let mut reply = busy();
    reply["result"]["scan_id"] = json!(id);
    reply
}

#[test]
fn timeout_retries_exclude_layout_limits_crashes_and_successes() {
    let mut modules = (0..249).map(module).collect::<Vec<_>>();
    for (i, row) in modules.iter_mut().enumerate() {
        row["source"] = json!("cache");
        let outcome = match i {
            0..218 => "success",
            218..222 => "timeout",
            _ => "unsupported_layout",
        };
        row["scan"] = json!({"outcome":outcome});
        if i < 218 {
            let cid = match i % 3 {
                0 => format!("{:08X}", i + 1),
                1 => format!("{:032X}", i + 1),
                _ => format!("org.example.fixture{i}"),
            };
            row["classes"] = json!([{
                "cid":cid,"name":"Synthetic","vendor":"Fixture","role":"effect"
            }]);
        }
        if i >= 218 {
            row["error"] = json!(match i {
                218..222 => "Plug-in scanner timed out",
                222..244 => "VST2 needs zero or one stereo input and 1 to 16 stereo outputs",
                _ => "VST2 instruments with audio inputs are unsupported",
            });
        }
        if i >= 222 {
            row["format"] = json!("vst2");
            row["path"] = json!(format!("Blocked{i}.dll"));
        }
    }
    let mut manager = Manager::default();
    manager.receive("list_plugins", &page(modules));
    let rows = &manager.catalog.modules;
    assert_eq!(rows.iter().filter(|m| timed_out(m)).count(), 4);
    assert_eq!(rows.iter().filter(|m| pending(m)).count(), 0);
    assert_eq!(rows.iter().filter(|m| problem(m)).count(), 31);
    assert!(manager.take_scan_request().is_none());
    let mut target = manager.catalog.modules[218].clone();
    manager.batch = Batch {
        targets: vec![target.clone()],
        retry_timeouts: true,
        phase: Phase::Ready,
        ..Default::default()
    };
    target.scan.as_mut().unwrap().outcome = ScanOutcome::Crash;
    assert!(!timed_out(&target));
    std::sync::Arc::make_mut(&mut manager.catalog).modules[218] = target;
    assert!(manager.take_scan_request().is_none());
    assert!(matches!(manager.batch.phase, Phase::Stopped(_)));
}

#[test]
fn diagnostics_show_measured_channels_and_explicit_unknowns_for_old_records() {
    let mut scan: PluginScan = serde_json::from_value(json!({"outcome":"timeout"})).unwrap();
    let old = summary(scan, PluginFormat::Vst2, false);
    assert_eq!(old.matches("Unknown").count(), 3);
    assert!(!old.contains("ms"));
    scan.outcome = ScanOutcome::UnsupportedLayout;
    scan.stage = Some(ScanStage::CheckingLayout);
    scan.elapsed_ms = Some(94);
    scan.limit_ms = Some(30_000);
    scan.declared_io = Some(velto_protocol::plugins::DeclaredIo {
        inputs: 4,
        outputs: 6,
    });
    let current = summary(scan, PluginFormat::Vst2, false);
    for key in [
        "Unsupported layout",
        "Checking layout",
        "94 ms",
        "30000 ms",
        "4 / 6",
    ] {
        assert!(current.contains(key), "{current}");
    }
    assert!(!summary(scan, PluginFormat::Vst2, true).contains("Unsupported layout"));
}

#[test]
fn vst2_teardown_stages_remain_distinct_on_timeout() {
    for (stage, label) in [
        ("closing", "Closing instance"),
        ("unloading", "Unloading module"),
        ("finalizing", "Preparing scan reply"),
        ("exiting", "Waiting for scanner exit"),
    ] {
        let scan = serde_json::from_value(json!({"outcome":"timeout", "stage":stage})).unwrap();
        let english = summary(scan, PluginFormat::Vst2, false);
        assert!(english.contains("Scan timed out") && english.contains(label));
        assert!(!summary(scan, PluginFormat::Vst2, true).contains(label));
    }
}

#[test]
fn cancel_during_submission_waits_for_its_own_id_and_drains_without_failure() {
    let mut manager = manager();
    let (ticket, _) = manager.take_scan_request().unwrap();
    manager.batch.cancel();
    manager.scan_reply(ticket + 1, "scan_plugin", &accepted("other"));
    assert!(manager.take_scan_request().is_none());
    manager.scan_reply(ticket, "scan_plugin", &accepted("own"));
    let (ticket, request) = manager.take_scan_request().unwrap();
    assert_eq!(request, json!({"op":"cancel_plugin_scan","scan_id":"own"}));
    manager.scan_reply(
        ticket,
        "cancel_plugin_scan",
        &json!({"ok":true,"result":{"cancelled":true}}),
    );
    let waiting = poll(&mut manager);
    manager.scan_reply(waiting, "list_plugins", &busy());
    let done = poll(&mut manager);
    manager.scan_reply(done, "list_plugins", &page((0..3).map(module).collect()));
    assert!(!manager.batch.active());
    assert_eq!(manager.batch.finished, 0);
    assert!(manager.batch.failures.is_empty());
    assert!(manager.take_scan_request().is_none());
    assert!(pending(&manager.catalog.modules[0]));
}

#[test]
fn revalidation_keeps_historical_reasons_separate_from_current_channel_limits() {
    let mut entry: PluginModule = serde_json::from_value(module(0)).unwrap();
    entry.source = PluginSource::Cache;
    entry.error = Some("VST2 needs zero or one stereo input and 1 to 16 stereo outputs".into());
    assert_eq!(action(&entry), "Revalidate");
    assert_eq!(
        channels(entry.scan, false),
        "Declared channels (in / out) Unknown"
    );
    assert!(reason(&entry, entry.error.as_deref().unwrap(), false).contains("old VST2 limits"));
    assert!(guidance(&entry, false).unwrap().contains("Revalidate"));
    assert!(!guidance(&entry, true).unwrap().contains("Revalidate"));
    let mut unpinned = entry.clone();
    unpinned.fingerprint = None;
    assert!(!scannable(&unpinned));
    assert!(
        guidance(&unpinned, false)
            .unwrap()
            .contains("Discover plug-ins")
    );
    for (inputs, outputs) in [(16, 8), (0, 34)] {
        let prior = "VST2 supports 0 to 8 input channels and 1 to 32 output channels.";
        entry.error = Some(prior.into());
        entry.scan = Some(
            serde_json::from_value(json!({
                "outcome":"unsupported_layout","declared_io":{"inputs":inputs,"outputs":outputs}
            }))
            .unwrap(),
        );
        assert_eq!(action(&entry), "Revalidate");
        assert!(reason(&entry, prior, false).contains("old VST2 limits"));
        assert!(channels(entry.scan, false).ends_with(&format!("{inputs} / {outputs}")));
        assert!(problem(&entry) && !pending(&entry) && !timed_out(&entry));
    }
    let legacy = "VST2 supports 0 to 16 input channels and 1 to 34 output channels.";
    entry.error = Some(legacy.into());
    assert_eq!(action(&entry), "Revalidate");
    assert!(reason(&entry, legacy, false).contains("old VST2 limits"));
    let current =
        "VST2 requires a nonnegative input channel count and at least one output channel.";
    entry.error = Some(current.into());
    entry.scan = Some(
        serde_json::from_value(json!({
            "outcome":"unsupported_layout","declared_io":{"inputs":-1,"outputs":33}
        }))
        .unwrap(),
    );
    assert_eq!(action(&entry), "Rescan");
    assert_eq!(reason(&entry, current, false), current);
    assert_ne!(reason(&entry, current, true), current);
    assert!(channels(entry.scan, false).ends_with("-1 / 33"));
    assert!(guidance(&entry, false).is_none());
    assert!(problem(&entry) && !pending(&entry) && !timed_out(&entry));
}

#[test]
fn revalidation_of_a_cached_layout_requires_one_explicit_pinned_request() {
    let ctx = egui::Context::default();
    let mut studio = Studio {
        doc: Some(Box::new(Document {
            file: "mock.velto".into(),
            revision: 1,
            project: None,
            source: String::new(),
            error: None,
        })),
        ..Default::default()
    };
    studio.settings.open = true;
    let mut target = module(0);
    target["source"] = json!("cache");
    target["error"] = json!("VST2 supports 0 to 8 input channels and 1 to 32 output channels.");
    target["scan"] =
        json!({"outcome":"unsupported_layout","declared_io":{"inputs":16,"outputs":8}});
    let mut catalog = page(vec![target]);
    catalog["result"]["can_discover"] = json!(false);
    studio.settings.plugins.receive("list_plugins", &catalog);
    assert_eq!(click(&ctx, &mut studio, 0, "Plug-ins"), None);
    assert_eq!(click(&ctx, &mut studio, 0, "Revalidate"), None);
    catalog["result"]["can_discover"] = json!(true);
    studio.settings.plugins.receive("list_plugins", &catalog);
    let manager = &mut studio.settings.plugins;
    let entry = &manager.catalog.modules[0];
    assert!(problem(entry) && !pending(entry) && !timed_out(entry));
    assert_eq!(entry.scan.unwrap().declared_io.unwrap().inputs, 16);
    assert!(manager.take_scan_request().is_none());
    assert_eq!(
        click(&ctx, &mut studio, 0, "Revalidate"),
        Some(json!({
            "op":"scan_plugin","id":"module-0","fingerprint":module(0)["fingerprint"]
        }))
    );
    studio
        .settings
        .plugins
        .receive("scan_plugin", &accepted("manual"));
    assert_eq!(click(&ctx, &mut studio, 0, "Revalidate"), None);
    let manager = &mut studio.settings.plugins;
    assert_eq!(manager.manual_scan.as_deref(), Some("manual"));
    assert!(manager.take_scan_request().is_none());
    manager.receive("list_plugins", &catalog);
    assert!(manager.manual_scan.is_none());
    assert!(problem(&manager.catalog.modules[0]));
    assert!(manager.take_scan_request().is_none());
}

#[test]
fn manual_rescan_can_only_cancel_the_accepted_request() {
    let ctx = egui::Context::default();
    let mut studio = Studio {
        doc: Some(Box::new(Document {
            file: "mock.velto".into(),
            revision: 1,
            project: None,
            source: String::new(),
            error: None,
        })),
        ..Default::default()
    };
    studio.settings.open = true;
    let mut target = module(0);
    target["source"] = json!("cache");
    target["error"] = json!("Plug-in scanner timed out");
    target["scan"] = json!({"outcome":"timeout"});
    let catalog = page(vec![target]);
    studio.settings.plugins.receive("list_plugins", &catalog);
    assert_eq!(click(&ctx, &mut studio, 0, "Plug-ins"), None);
    assert_eq!(
        click(&ctx, &mut studio, 0, "Rescan"),
        Some(json!({
            "op":"scan_plugin","id":"module-0","fingerprint":module(0)["fingerprint"]
        }))
    );
    studio
        .settings
        .plugins
        .receive("scan_plugin", &accepted("manual"));
    studio
        .settings
        .plugins
        .receive("list_plugins", &accepted("foreign"));
    assert_eq!(
        studio.settings.plugins.manual_scan.as_deref(),
        Some("manual")
    );
    assert!(studio.settings.plugins.catalog.busy);
    assert_eq!(
        click(&ctx, &mut studio, 0, "Cancel scan"),
        Some(json!({
            "op":"cancel_plugin_scan","scan_id":"manual"
        }))
    );
    let manager = &mut studio.settings.plugins;
    manager.receive(
        "cancel_plugin_scan",
        &json!({"ok":true,"result":{"cancelled":true}}),
    );
    assert!(manager.manual_scan.is_none());
    manager.receive("list_plugins", &catalog);
    assert!(timed_out(&manager.catalog.modules[0]));
    assert!(manager.take_scan_request().is_none());
    assert_eq!(
        click(&ctx, &mut studio, 0, "Retry visible timeouts (1)"),
        None
    );
    let manager = &mut studio.settings.plugins;
    assert!(manager.batch.retry_timeouts);
    let (_, retry) = manager.take_scan_request().unwrap();
    assert_eq!(retry["op"], "scan_plugin");
    assert_eq!(retry["id"], "module-0");
}

fn manager() -> Manager {
    let mut manager = Manager::default();
    manager.receive("list_plugins", &page((0..3).map(module).collect()));
    manager.batch = Batch {
        targets: manager.catalog.modules.clone(),
        phase: Phase::Ready,
        ..Default::default()
    };
    manager
}

fn poll(manager: &mut Manager) -> u64 {
    assert!(matches!(manager.batch.phase, Phase::Poll(_)));
    manager.batch.phase = Phase::Poll(Instant::now());
    let (ticket, request) = manager.take_scan_request().unwrap();
    assert_eq!(request, json!({"op":"list_plugins"}));
    assert!(manager.take_scan_request().is_none());
    ticket
}

#[test]
fn pending_counts_static_binaries_and_excludes_directories_and_prior_results() {
    let mut modules = (0..248).map(module).collect::<Vec<_>>();
    modules[1]["source"] = json!("module_info");
    for i in [248, 249] {
        let mut directory = module(i);
        directory["path"] = json!(format!("Root{i}/SurgeXTData"));
        directory["fingerprint"] = Value::Null;
        directory["error"] = json!("Cannot inspect x64 module");
        modules.push(directory);
    }
    let mut manager = Manager::default();
    manager.receive("list_plugins", &page(modules));
    assert!(manager.take_scan_request().is_none());
    let rows = &manager.catalog.modules;
    assert_eq!(rows.iter().filter(|m| pending(m)).count(), 248);
    assert_eq!(rows.iter().filter(|m| problem(m)).count(), 2);
    let mut other = rows[1].clone();
    other.duplicates.push("already-listed".into());
    assert!(!pending(&other));
    other.duplicates.clear();
    for source in [PluginSource::Factory, PluginSource::Cache] {
        other.source = source;
        assert!(!pending(&other));
        assert!(problem(&other));
        other.error = Some("Scan timed out".into());
        assert!(!pending(&other));
        other.error = None;
    }
}

#[test]
fn missing_desktop_snapshot_or_early_cancel_prevents_dispatch() {
    let mut unverified = manager();
    let mut public = page((0..3).map(module).collect());
    let result = public["result"].as_object_mut().unwrap();
    result.remove("paths_version");
    result.remove("search_paths");
    unverified.receive("list_plugins", &public);
    assert!(!unverified.folders.available());
    assert!(unverified.take_scan_request().is_none());
    assert!(!unverified.batch.active());

    let mut cancelled = manager();
    cancelled.batch.cancel();
    assert!(cancelled.take_scan_request().is_none());
    assert_eq!(cancelled.batch.finished, 0);
}

#[test]
fn batch_click_pins_only_visible_pending_modules_and_cancel_drains_one() {
    let ctx = egui::Context::default();
    let mut studio = Studio {
        doc: Some(Box::new(Document {
            file: "mock.velto".into(),
            revision: 1,
            project: None,
            source: String::new(),
            error: None,
        })),
        ..Default::default()
    };
    studio.settings.open = true;
    let mut catalog = page((0..4).map(module).collect());
    studio.settings.plugins.receive("list_plugins", &catalog);
    assert_eq!(click(&ctx, &mut studio, 0, "Plug-ins"), None);
    assert_eq!(click(&ctx, &mut studio, 0, "Pending scan (4)"), None);
    studio.settings.plugins.query = ".dll".into();
    assert!(studio.settings.plugins.take_scan_request().is_none());
    assert_eq!(
        click(&ctx, &mut studio, 0, "Scan visible pending modules (2)"),
        None
    );
    let manager = &mut studio.settings.plugins;
    manager.query.clear();
    assert_eq!(manager.batch.targets.len(), 2);
    assert_eq!(manager.batch.targets[1].id, "module-3");
    let (ticket, request) = manager.take_scan_request().unwrap();
    assert_eq!(request["id"], "module-0");
    manager.scan_reply(ticket, "scan_plugin", &busy());
    assert_eq!(click(&ctx, &mut studio, 0, "Cancel scan"), None);
    studio.settings.open = false;
    let manager = &mut studio.settings.plugins;
    let ticket = poll(manager);
    catalog["result"]["modules"][0]["source"] = json!("factory");
    manager.scan_reply(ticket, "list_plugins", &catalog);
    assert!(manager.batch.cancelled);
    assert_eq!(manager.batch.finished, 1);
    assert!(!manager.batch.active());
    assert!(manager.take_scan_request().is_none());
}

#[test]
fn ticketed_scans_publish_three_formats_without_an_open_panel() {
    let mut manager = manager();
    let mut catalog = page((0..3).map(module).collect());
    let ctx = egui::Context::default();
    for (index, cid) in [
        "12345678",
        "0123456789ABCDEF0123456789ABCDEF",
        "org.example.test",
    ]
    .into_iter()
    .enumerate()
    {
        let (ticket, cmd) = manager.take_scan_request().unwrap();
        assert!(is_scan_ticket(ticket));
        assert!(!is_scan_ticket(1));
        assert_eq!(
            cmd,
            json!({"op":"scan_plugin","id":module(index)["id"],"fingerprint":module(index)["fingerprint"]})
        );
        assert!(manager.take_scan_request().is_none());
        manager.scan_reply(ticket, "list_plugins", &catalog);
        manager.receive("scan_plugin", &busy());
        assert!(manager.take_scan_request().is_none());
        manager.scan_reply(ticket, "scan_plugin", &busy());
        manager.next_poll = Some(Instant::now());
        assert!(
            manager
                .catalog_request(&[json!({"name":"list_plugins"})])
                .is_none()
        );
        let first = poll(&mut manager);
        manager.scan_reply(first, "list_plugins", &busy());
        let second = poll(&mut manager);
        let row = &mut catalog["result"]["modules"][index];
        row["source"] = json!("factory");
        row["classes"] = json!([{"cid":cid,"name":"Found","vendor":"Fixture","role":"unknown"}]);
        manager.scan_reply(first, "list_plugins", &catalog);
        assert!(manager.catalog.busy);
        manager.receive("list_plugins", &page((0..3).map(module).collect()));
        assert_eq!(manager.batch.finished, index);
        assert!(manager.take_scan_request().is_none());
        manager.scan_reply(second, "list_plugins", &catalog);
        manager.scan_reply(second, "list_plugins", &busy());
        assert_eq!(manager.batch.finished, index + 1);
        manager.publish_catalog(&ctx, true);
        let updated = placement::catalog(&ctx);
        assert!(!updated.busy);
        assert_eq!(updated.modules[index].classes[0].cid, cid);
    }
    assert!(!manager.batch.active());
    assert!(manager.batch.failures.is_empty());
    assert!(manager.take_scan_request().is_none());
}

#[test]
fn module_failures_continue_but_changed_targets_stop_the_batch() {
    let mut manager = manager();
    let mut catalog = page((0..3).map(module).collect());
    for i in 0usize..2 {
        let (ticket, _) = manager.take_scan_request().unwrap();
        manager.scan_reply(ticket, "scan_plugin", &busy());
        let ticket = poll(&mut manager);
        let row = &mut catalog["result"]["modules"][i];
        row["source"] = json!("factory");
        if i == 0 {
            row["error"] = json!("Scan timed out");
        }
        manager.scan_reply(ticket, "list_plugins", &catalog);
    }
    assert_eq!(
        manager.batch.failures,
        vec![(0, "Scan timed out".to_owned()), (1, EMPTY.to_owned())]
    );
    catalog["result"]["modules"][2]["fingerprint"] = json!("replacement");
    manager.receive("list_plugins", &catalog);
    assert!(manager.take_scan_request().is_none());
    assert!(matches!(manager.batch.phase, Phase::Stopped(_)));
}

#[test]
fn busy_rejection_queue_failure_and_stale_tickets_never_adopt_a_job() {
    let mut old = manager();
    let (stale, _) = old.take_scan_request().unwrap();
    let mut current = manager();
    let (ticket, _) = current.take_scan_request().unwrap();
    current.scan_reply(stale, "scan_plugin", &busy());
    current.scan_send_failed(stale, "Late failure".into());
    current.scan_reply(
        ticket,
        "scan_plugin",
        &json!({"ok":false,"code":"busy","error":"Other job"}),
    );
    current.scan_reply(ticket, "scan_plugin", &busy());
    assert!(matches!(&current.batch.phase, Phase::Stopped(reason) if reason == "Other job"));
    assert!(current.take_scan_request().is_none());
    old.scan_send_failed(stale, "Queue full".into());
    assert!(matches!(&old.batch.phase, Phase::Stopped(reason) if reason == "Queue full"));
    assert!(old.take_scan_request().is_none());
    let mut other = manager();
    let (ticket, _) = other.take_scan_request().unwrap();
    other.scan_reply(ticket, "scan_plugin", &busy());
    let ticket = poll(&mut other);
    other.scan_reply(ticket, "list_plugins", &page((0..3).map(module).collect()));
    assert!(matches!(other.batch.phase, Phase::Stopped(_)));
    assert_eq!(other.batch.finished, 0);
}

#[test]
fn audio_unit_metadata_needs_an_explicit_scan_and_a_successful_result() {
    let cid = "61756D756162636441424344";
    for format in [PluginFormat::Auv2, PluginFormat::Auv3] {
        let mut entry = module(0);
        entry["format"] = json!(format);
        entry["path"] = json!(format!("/AudioComponents/{}/{cid}", format.key()));
        entry["source"] = json!("module_info");
        entry["classes"] = json!([{"name":"Keys","vendor":"Lab","cid":cid,"role":"instrument"}]);
        let mut catalog = page(vec![entry.clone()]);
        catalog["result"]["can_discover"] = json!(true);
        let mut manager = Manager::default();
        manager.receive("list_plugins", &catalog);
        if !format.can_add() {
            assert!(manager.catalog.modules.is_empty());
            continue;
        }
        let target = manager.catalog.modules[0].clone();
        assert!(pending(&target) && target.needs_audio_unit_scan());
        assert_eq!(action(&target), "Scan");
        assert!(
            guidance(&target, false)
                .unwrap()
                .contains("Settings → Plug-ins")
        );
        assert_ne!(guidance(&target, false), guidance(&target, true));
        assert!(manager.take_scan_request().is_none());
        manager.batch = Batch {
            targets: vec![target.clone()],
            phase: Phase::Ready,
            ..Default::default()
        };
        let (_, request) = manager.take_scan_request().unwrap();
        assert_eq!(
            request,
            json!({"op":"scan_plugin","id":target.id,"fingerprint":target.fingerprint})
        );
        for (source, outcome, required) in [
            ("cache", "timeout", true),
            ("factory", "failed", true),
            ("factory", "success", false),
            ("cache", "success", false),
        ] {
            entry["source"] = json!(source);
            entry["scan"] = json!({"outcome":outcome,"stage":"verifying"});
            let row: PluginModule = serde_json::from_value(entry.clone()).unwrap();
            assert_eq!(row.needs_audio_unit_scan(), required);
            assert!(!pending(&row));
            assert!(
                summary(row.scan.unwrap(), format, false)
                    .contains("Checking Audio Unit registration")
            );
        }
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn audio_unit_scan_button_requires_desktop_access_and_pins_the_registration() {
    let ctx = egui::Context::default();
    let mut studio = Studio {
        doc: Some(Box::new(Document {
            file: "mock.velto".into(),
            revision: 1,
            project: None,
            source: String::new(),
            error: None,
        })),
        ..Default::default()
    };
    studio.settings.open = true;
    let cid = "61756D756162636441424344";
    let mut catalog = page(vec![
        json!({"id":"keys","fingerprint":"a".repeat(64),"format":"auv3","source":"module_info",
        "path":format!("/AudioComponents/auv3/{cid}"),"duplicates":[],
        "classes":[{"cid":cid,"name":"Keys","vendor":"Lab","role":"instrument"}]}),
    ]);
    catalog["result"]["can_discover"] = json!(false);
    studio.settings.plugins.receive("list_plugins", &catalog);
    assert_eq!(click(&ctx, &mut studio, 0, "Plug-ins"), None);
    assert_eq!(click(&ctx, &mut studio, 0, "Scan"), None);
    catalog["result"]["can_discover"] = json!(true);
    studio.settings.plugins.receive("list_plugins", &catalog);
    assert_eq!(
        click(&ctx, &mut studio, 0, "Scan"),
        Some(json!({"op":"scan_plugin","id":"keys","fingerprint":"a".repeat(64)}))
    );
}
