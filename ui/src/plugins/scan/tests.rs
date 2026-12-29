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
