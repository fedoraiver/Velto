use super::*;

const CID: &str = "0123456789ABCDEF0123456789ABCDEF";
const VST2_CID: &str = "1234ABCD";

fn document(revision: u64, id: &str) -> Document {
    serde_json::from_value(json!({
        "file":"mock.velto","revision":revision,"source":"",
        "project":{"id":"project","id_persisted":true,"title":"Mock","tempo":120.,"meter":[4,4],
            "bars":1,"sections":[],"tracks":[{"id":"keys","name":"Keys","sound":"sine","color":[0,0,0],"line":1,
            "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[],
            "inserts":[{"id":"slot","latency_frames":0,"device":{
                "instance_id":id,"format":"vst3","class_id":CID,"fingerprint":"a".repeat(64),"bypassed":false
            }}]}]}
    })).unwrap()
}

fn edit() -> Value {
    json!({"op":"edit_plugin_device","action":"add","revision":41,"track":"keys",
        "format":"vst3","class_id":CID,"fingerprint":"a".repeat(64)})
}

fn success() -> Value {
    json!({"ok":true,"result":{"instance_id":"fx","revision":42,"changed":true,"preview":false}})
}

fn hosts(busy: bool) -> Value {
    json!({"ok":true,"result":{"revision":42,"busy":busy,"available":true,"formats":{"vst3":true},
        "hosts":[],"failed":[]}})
}

fn running(open: bool) -> Value {
    let mut reply = hosts(false);
    reply["result"]["hosts"] = json!([{"generation":9,"instances":[
        {"instance":"other","editor_supported":true,"editor_open":!open},
        {"instance":"fx","format":"vst3","class_id":CID,"fingerprint":"a".repeat(64),
            "editor_supported":true,"editor_open":open}
    ]}]);
    reply
}

fn placed(desktop: &Desktop) -> (Launches, Document) {
    let mut launches = Launches::default();
    launches.panel_request(Some(Panel::Inspector), Some(&edit()));
    let ticket = launches.track(&edit(), desktop).unwrap();
    let old = document(41, "old");
    launches.edited(ticket, Some(&old), &success());
    assert!(launches.next(&old, Instant::now()).is_none());
    let doc = document(42, "fx");
    launches.snapshot(&doc);
    (launches, doc)
}

fn take(launches: &mut Launches, doc: &Document) -> (u64, Value) {
    launches.next(doc, Instant::now() + POLL).unwrap()
}

#[test]
fn only_direct_catalog_placements_with_their_own_committed_reply_qualify() {
    let desktop = Desktop::default();
    let mut launches = Launches::default();
    let old = document(41, "old");
    let doc = document(42, "fx");
    launches.snapshot(&doc);
    assert!(launches.next(&doc, Instant::now()).is_none());
    for panel in [Panel::Api, Panel::Custom(1), Panel::Source] {
        launches.panel_request(Some(panel), Some(&edit()));
        assert!(launches.track(&edit(), &desktop).is_none());
    }
    let mut placeholder = edit();
    placeholder["fingerprint"] = Value::Null;
    for cmd in [
        placeholder,
        json!({"op":"edit_plugin_device","action":"copy","instance":"old"}),
    ] {
        launches.panel_request(Some(Panel::Inspector), Some(&cmd));
        assert!(launches.track(&cmd, &desktop).is_none());
    }
    launches.panel_request(Some(Panel::Mixer), Some(&edit()));
    assert!(
        launches
            .track(&json!({"op":"execute_action"}), &desktop)
            .is_none()
    );
    for bad in [
        json!({"ok":false,"error":"conflict"}),
        json!({"ok":true,"result":{"revision":42,"changed":true,"preview":false}}),
        json!({"ok":true,"result":{"revision":42,"instance_id":"old","changed":true,"preview":false}}),
        json!({"ok":true,"result":{"revision":42,"instance_id":"fx","changed":false,"preview":false}}),
        json!({"ok":true,"result":{"revision":42,"instance_id":"fx","changed":true,"preview":true}}),
    ] {
        launches.panel_request(Some(Panel::Browser), Some(&edit()));
        let ticket = launches.track(&edit(), &desktop).unwrap();
        launches.edited(ticket + 1, Some(&old), &success());
        launches.edited(ticket, Some(&old), &bad);
        launches.edited(ticket, Some(&old), &success());
        assert!(launches.jobs.is_empty());
    }
    for panel in [
        Some(Panel::Arrangement),
        Some(Panel::Browser),
        Some(Panel::Mixer),
        None,
    ] {
        let mut replace = edit();
        replace.as_object_mut().unwrap().remove("track");
        replace["action"] = json!("replace");
        replace["instance"] = json!("old");
        launches.panel_request(panel, Some(&replace));
        let ticket = launches.track(&replace, &desktop).unwrap();
        launches.edited(ticket, Some(&old), &success());
        launches.snapshot(&doc);
        assert_eq!(launches.jobs[0].device.instance_id, "fx");
        launches.clear();
    }
}

#[test]
fn start_once_then_open_the_exact_ready_generation_and_never_reopen_on_close() {
    let (mut q, doc) = placed(&Desktop::default());
    let (inspect, list) = take(&mut q, &doc);
    assert_eq!(list, json!({"op":"list_plugin_hosts"}));
    assert!(q.next(&doc, Instant::now()).is_none());
    q.receive(inspect, "list_plugin_hosts", &hosts(false), false)
        .unwrap();
    let (start, cmd) = take(&mut q, &doc);
    assert_eq!(
        cmd,
        json!({"op":"control_plugin_host","action":"start","isolated":true,"instance":"fx","revision":42})
    );
    q.receive(start, "control_plugin_host", &hosts(true), false)
        .unwrap();
    let (wait, cmd) = take(&mut q, &doc);
    assert_eq!(cmd, list);
    assert!(
        !q.receive(inspect, "list_plugin_hosts", &running(true), false)
            .unwrap()
    );
    q.receive(wait, "list_plugin_hosts", &running(false), false)
        .unwrap();
    let (show, cmd) = take(&mut q, &doc);
    assert_eq!(
        cmd,
        json!({"op":"control_plugin_editor","action":"open","instance":"fx","revision":42,"generation":9})
    );
    q.receive(
        show,
        "control_plugin_editor",
        &json!({"ok":true,"result":{"revision":42,"instance":"fx","generation":9,"pending":true}}),
        false,
    )
    .unwrap();
    let (watch, cmd) = take(&mut q, &doc);
    assert_eq!(cmd, json!({"op":"list_plugin_devices"}));
    q.receive(
        watch,
        "list_plugin_devices",
        &json!({"ok":true,"result":{"revision":42,"project_id":"project",
        "editors":{"fx":{"generation":9,"editor_open":false,"pending":false}}}}),
        false,
    )
    .unwrap();
    assert!(q.jobs.is_empty());
}

#[test]
fn vst2_placement_starts_and_opens_the_pinned_instance_without_a_vst3_bridge() {
    let mut q = Launches::default();
    let old = document(41, "old");
    let mut request = edit();
    request["format"] = json!("vst2");
    request["class_id"] = json!("1234abcd");
    q.panel_request(Some(Panel::Inspector), Some(&request));
    let ticket = q.track(&request, &Desktop::default()).unwrap();
    q.edited(ticket, Some(&old), &success());

    let mut doc = document(42, "fx");
    doc.project.as_mut().unwrap().tracks[0].inserts[0].device = Some(
        PluginDevice::new(
            PluginFormat::Vst2,
            "fx".into(),
            VST2_CID,
            Some(&"a".repeat(64)),
            false,
        )
        .unwrap(),
    );
    q.snapshot(&doc);
    let (ticket, cmd) = take(&mut q, &doc);
    assert_eq!(cmd, json!({"op":"list_plugin_hosts"}));
    let mut status = hosts(false);
    status["result"]["formats"] = json!({"vst3":false,"vst2":true});
    status["result"]["format_diagnostics"] = json!({"vst3":"Bridge missing"});
    q.receive(ticket, "list_plugin_hosts", &status, false)
        .unwrap();
    let (ticket, cmd) = take(&mut q, &doc);
    assert_eq!(
        cmd,
        json!({"op":"control_plugin_host","action":"start","isolated":true,"instance":"fx","revision":42})
    );
    status["result"]["hosts"] = json!([{"generation":9,"instances":[
        {"instance":"fx","format":"vst2","class_id":VST2_CID,"fingerprint":"a".repeat(64),
            "editor_supported":true,"editor_open":false}
    ]}]);
    q.receive(ticket, "control_plugin_host", &status, false)
        .unwrap();
    assert_eq!(
        take(&mut q, &doc).1,
        json!({"op":"control_plugin_editor","action":"open","instance":"fx","revision":42,"generation":9})
    );
}

#[test]
fn slow_plugin_phases_get_separate_bounded_budgets_after_leaving_the_queue() {
    let (mut q, doc) = placed(&Desktop::default());
    let now = Instant::now() + TIMEOUT + TIMEOUT;
    assert!(q.jobs[0].deadline.is_none());
    let (inspect, _) = q.next(&doc, now).unwrap();
    q.receive(inspect, "list_plugin_hosts", &hosts(false), false)
        .unwrap();
    let (start, _) = q.next(&doc, now).unwrap();
    q.receive(start, "control_plugin_host", &hosts(true), false)
        .unwrap();
    let (wait, _) = q.next(&doc, now).unwrap();
    let host_end = q.jobs[0].deadline.unwrap();
    assert!(host_end > now + velto_protocol::plugins::PLUGIN_LOAD_TIMEOUT);
    q.receive(wait, "list_plugin_hosts", &hosts(true), false)
        .unwrap();
    let (last, _) = q.next(&doc, host_end - POLL).unwrap();
    assert_eq!(q.jobs[0].deadline, Some(host_end));
    q.receive(last, "list_plugin_hosts", &running(false), false)
        .unwrap();
    let (open, _) = q.next(&doc, host_end - POLL).unwrap();
    q.receive(
        open,
        "control_plugin_editor",
        &json!({"ok":true,"result":{"revision":42,"instance":"fx","generation":9,"pending":true}}),
        false,
    )
    .unwrap();
    let (check, _) = q.next(&doc, host_end).unwrap();
    let view_end = q.jobs[0].deadline.unwrap();
    assert!(view_end > host_end + velto_protocol::plugins::PLUGIN_LOAD_TIMEOUT);
    q.receive(check, "list_plugin_devices",
        &json!({"ok":true,"result":{"revision":42,"project_id":"project","editors":{"fx":{"generation":9,"pending":true}}}}), false).unwrap();
    q.next(&doc, view_end - POLL).unwrap();
    assert_eq!(q.jobs[0].deadline, Some(view_end));
}

#[test]
fn double_click_is_consumed_once_and_focuses_an_existing_editor_with_auto_start_off() {
    let ctx = Context::default();
    let mut studio = Studio::default();
    studio.desktop.auto_start_plugins = false;
    let doc = document(42, "fx");
    for rev in [41_u64, 42, 42] {
        ctx.data_mut(|d| d.insert_temp(Id::new("velto-open-plugin"), (rev, "fx".to_owned())));
        studio.open_plugin_from_panel(&ctx, &doc);
        assert_eq!(studio.plugin_launches.jobs.len(), usize::from(rev == 42));
    }
    let q = &mut studio.plugin_launches;
    let (ticket, _) = take(q, &doc);
    q.receive(ticket, "list_plugin_hosts", &running(true), false)
        .unwrap();
    let (_, cmd) = take(q, &doc);
    assert_eq!(
        cmd,
        json!({"op":"control_plugin_editor","revision":42,"generation":9,"instance":"fx","action":"focus"})
    );
}

#[test]
fn wait_for_an_existing_start_and_ignore_late_replies_after_manual_close() {
    let desktop = Desktop::default();
    let (mut q, doc) = placed(&desktop);
    let (inspect, _) = take(&mut q, &doc);
    q.receive(inspect, "list_plugin_hosts", &hosts(true), false)
        .unwrap();
    let (poll, cmd) = take(&mut q, &doc);
    assert_eq!(cmd, json!({"op":"list_plugin_hosts"}));
    q.receive(poll, "list_plugin_hosts", &running(false), false)
        .unwrap();
    let close = json!({"op":"control_plugin_editor","action":"close","revision":42,"instance":"fx","generation":9});
    assert!(q.track(&close, &desktop).is_none());
    assert!(q.next(&doc, Instant::now()).is_none());
    assert!(
        !q.receive(poll, "list_plugin_hosts", &running(false), false)
            .unwrap()
    );
}

#[test]
fn project_change_before_edit_reply_and_a_mismatched_ready_host_cancel_the_intent() {
    let mut q = Launches::default();
    let desktop = Desktop::default();
    q.panel_request(Some(Panel::Browser), Some(&edit()));
    let ticket = q.track(&edit(), &desktop).unwrap();
    let mut other = document(41, "old");
    other.file = "copy.velto".into();
    q.snapshot(&other);
    q.edited(ticket, Some(&other), &success());
    assert!(q.jobs.is_empty());
    let (mut q, doc) = placed(&desktop);
    let (ticket, _) = take(&mut q, &doc);
    let mut reply = running(false);
    reply["result"]["hosts"][0]["instances"][1]["fingerprint"] = json!("b".repeat(64));
    q.receive(ticket, "list_plugin_hosts", &reply, false)
        .unwrap();
    assert!(q.jobs.is_empty());
}

#[test]
fn stale_host_replies_cannot_open_after_deletion_undo_switch_or_disconnect() {
    for case in [
        "delete",
        "undo",
        "file",
        "project",
        "fingerprint",
        "disconnect",
    ] {
        let (mut q, mut doc) = placed(&Desktop::default());
        let (inspect, _) = take(&mut q, &doc);
        q.receive(inspect, "list_plugin_hosts", &hosts(false), false)
            .unwrap();
        let (start, _) = take(&mut q, &doc);
        q.receive(start, "control_plugin_host", &hosts(true), false)
            .unwrap();
        let (poll, _) = take(&mut q, &doc);
        match case {
            "delete" => doc.project.as_mut().unwrap().tracks[0].inserts.clear(),
            "undo" => doc.revision += 1,
            "file" => doc.file = "other.velto".into(),
            "project" => doc.project.as_mut().unwrap().id = "copy".into(),
            "fingerprint" => {
                doc.project.as_mut().unwrap().tracks[0].inserts[0]
                    .device
                    .as_mut()
                    .unwrap()
                    .fingerprint = Some("b".repeat(64))
            }
            _ => q.clear(),
        }
        q.snapshot(&doc);
        assert!(
            !q.receive(poll, "list_plugin_hosts", &running(false), false)
                .unwrap()
        );
        assert!(q.jobs.is_empty());
    }
}

#[test]
fn missing_bridge_unsupported_view_and_failed_group_stop_with_guidance() {
    let mut bridge = hosts(false);
    bridge["result"]["formats"]["vst3"] = json!(false);
    bridge["result"]["format_diagnostics"] = json!({"vst3":"Bridge missing"});
    let mut no_view = running(false);
    no_view["result"]["hosts"][0]["instances"][1]["editor_supported"] = json!(false);
    let mut failed = hosts(false);
    failed["result"]["failed"] = json!([{"instances":["fx"],"generation":7,"restartable":true}]);
    for (reply, reason) in [
        (bridge, "Bridge missing"),
        (no_view, NO_EDITOR),
        (failed, FAILED),
    ] {
        let (mut q, doc) = placed(&Desktop::default());
        let (ticket, _) = take(&mut q, &doc);
        assert!(
            q.receive(ticket, "list_plugin_hosts", &reply, false)
                .unwrap_err()
                .contains(reason)
        );
        assert!(q.jobs.is_empty());
    }
}

#[test]
fn old_preferences_default_on_and_explicit_opt_outs_and_empty_bindings_survive() {
    let mut desktop = Desktop::load(json!({"keys":[],"mouse_bindings":[],"future":123})).unwrap();
    assert!(desktop.auto_start_plugins && desktop.auto_open_plugin_editors);
    desktop.auto_open_plugin_editors = false;
    let (mut q, doc) = placed(&desktop);
    let (ticket, _) = take(&mut q, &doc);
    q.receive(ticket, "list_plugin_hosts", &running(false), false)
        .unwrap();
    assert!(q.jobs.is_empty());
    desktop.auto_start_plugins = false;
    let saved = Desktop::load(json!(desktop)).unwrap();
    assert!(!saved.auto_start_plugins && !saved.auto_open_plugin_editors);
    assert!(saved.keys.is_empty() && saved.mouse_bindings.is_empty());
    assert_eq!(saved.extra["future"], 123);
    q.panel_request(Some(Panel::Inspector), Some(&edit()));
    assert!(q.track(&edit(), &saved).is_none());
}

#[test]
fn explicit_open_rebuilds_a_cold_catalog_once_and_checks_the_pinned_class() {
    check_cold_catalog(PluginFormat::Vst3, CID, "FEDCBA9876543210FEDCBA9876543210");
    check_cold_catalog(PluginFormat::Vst2, VST2_CID, "1234ABCE");
}

fn check_cold_catalog(format: PluginFormat, cid: &str, other: &str) {
    for (class, hash, matches) in [(cid, "a", true), (cid, "b", false), (other, "a", false)] {
        let mut q = Launches::default();
        let mut doc = document(42, "fx");
        doc.project.as_mut().unwrap().tracks[0].inserts[0].device = Some(
            PluginDevice::new(format, "fx".into(), cid, Some(&"a".repeat(64)), false).unwrap(),
        );
        q.snapshot(&doc);
        assert!(q.next(&doc, Instant::now()).is_none());
        q.enqueue(&doc, 42, device(&doc, "fx").unwrap().clone(), true);
        let (inspect, _) = take(&mut q, &doc);
        let mut status = hosts(false);
        status["result"]["formats"][format.key()] = json!(true);
        q.receive(inspect, "list_plugin_hosts", &status, false)
            .unwrap();
        for (operation, busy) in [
            ("list_plugins", false),
            ("discover_plugins", true),
            ("list_plugins", true),
        ] {
            let (ticket, cmd) = take(&mut q, &doc);
            assert_eq!(cmd, json!({"op":operation}));
            q.receive(
                ticket,
                operation,
                &json!({"ok":true,"result":{"discovered":false,"busy":busy,"modules":[]}}),
                false,
            )
            .unwrap();
        }
        let (ticket, cmd) = take(&mut q, &doc);
        assert_eq!(cmd, json!({"op":"list_plugins"}));
        let page = json!({"ok":true,"result":{"discovered":true,"busy":false,"modules":[
            {"format":format.key(),"fingerprint":hash.repeat(64),"classes":[{"cid":class}]}]}});
        let result = q.receive(ticket, "list_plugins", &page, false);
        if matches {
            assert!(result.unwrap());
            let (_, cmd) = take(&mut q, &doc);
            assert_eq!(cmd["instance"], "fx");
            assert_eq!(cmd["isolated"], true);
        } else {
            assert!(result.unwrap_err().contains(NOT_FOUND));
            assert!(q.jobs.is_empty());
        }
    }
}

#[test]
fn adjacent_placements_keep_prior_jobs_only_with_matching_identity() {
    let desktop = Desktop::default();
    let (mut q, doc) = placed(&desktop);
    let (inspect, _) = take(&mut q, &doc);
    let mut cmd = edit();
    cmd["revision"] = json!(42);
    q.panel_request(Some(Panel::Mixer), Some(&cmd));
    let ticket = q.track(&cmd, &desktop).unwrap();
    let mut reply = success();
    reply["result"]["revision"] = json!(43);
    reply["result"]["instance_id"] = json!("second");
    q.edited(ticket, Some(&doc), &reply);
    let mut next = document(43, "fx");
    let slots = &mut next.project.as_mut().unwrap().tracks[0].inserts;
    let mut second = slots[0].clone();
    second.id = "other".into();
    second.device.as_mut().unwrap().instance_id = "second".into();
    slots.push(second);
    q.snapshot(&next);
    assert_eq!(q.jobs.len(), 2);
    assert!(
        !q.receive(inspect, "list_plugin_hosts", &running(false), false)
            .unwrap()
    );
    let (ticket, cmd) = take(&mut q, &next);
    assert_eq!(cmd["op"], "list_plugin_hosts");
    let mut list = running(false);
    list["result"]["revision"] = json!(43);
    q.receive(ticket, "list_plugin_hosts", &list, false)
        .unwrap();
    let (_, cmd) = take(&mut q, &next);
    assert_eq!(cmd["instance"], "fx");
    assert_eq!(cmd["revision"], 43);
    next.project.as_mut().unwrap().tracks[0].inserts.remove(0);
    q.snapshot(&next);
    assert_eq!(q.jobs.len(), 1);
    assert_eq!(q.jobs[0].device.instance_id, "second");
}

#[test]
fn worker_failures_are_reported_once_per_generation_without_the_inspector() {
    let mut q = Launches::default();
    let doc = document(42, "fx");
    let now = Instant::now();
    assert!(q.monitor_request(&doc, now).is_some());
    assert!(q.monitor_request(&doc, now).is_none());
    q.monitor = None;
    assert!(q.monitor_request(&doc, now).is_none());
    assert!(
        q.monitor_request(&doc, now + Duration::from_secs(4))
            .is_some()
    );
    let mut reply = hosts(false);
    reply["result"]["failed"] = json!([{"generation":4,"instances":["unknown","fx"]}]);
    assert_eq!(q.new_failures(&doc, &reply).as_deref(), Some("fx"));
    assert!(q.new_failures(&doc, &reply).is_none());
    reply["result"]["failed"][0]["generation"] = json!(5);
    assert_eq!(q.new_failures(&doc, &reply).as_deref(), Some("fx"));
    assert!(q.jobs.is_empty());
}

#[test]
fn busy_editor_does_not_imply_an_unsupported_view() {
    for (code, reason) in [("busy", EDITOR_BUSY), ("unsupported", NO_EDITOR)] {
        let (mut q, doc) = placed(&Desktop::default());
        let (ticket, _) = take(&mut q, &doc);
        q.receive(ticket, "list_plugin_hosts", &running(false), false)
            .unwrap();
        let (ticket, _) = take(&mut q, &doc);
        let error = q
            .receive(
                ticket,
                "control_plugin_editor",
                &json!({"ok":false,"code":code}),
                false,
            )
            .unwrap_err();
        assert!(error.contains(reason));
    }
}

#[test]
fn two_local_adds_each_start_and_open_once_across_a_revision_change() {
    let desktop = Desktop::default();
    let (mut q, first) = placed(&desktop);
    let (inspect, _) = take(&mut q, &first);
    q.receive(inspect, "list_plugin_hosts", &hosts(false), false)
        .unwrap();
    let (start, cmd) = take(&mut q, &first);
    assert_eq!(cmd["action"], "start");
    assert_eq!(cmd["instance"], "fx");
    q.receive(start, "control_plugin_host", &hosts(true), false)
        .unwrap();
    let (stale, _) = take(&mut q, &first);
    let mut second = edit();
    second["revision"] = json!(42);
    q.panel_request(Some(Panel::Browser), Some(&second));
    let ticket = q.track(&second, &desktop).unwrap();
    let mut success = success();
    success["result"]["instance_id"] = json!("second");
    success["result"]["revision"] = json!(43);
    q.edited(ticket, Some(&first), &success);
    let mut both = document(43, "fx");
    let slots = &mut both.project.as_mut().unwrap().tracks[0].inserts;
    let mut slot = slots[0].clone();
    slot.id = "slot2".into();
    slot.device.as_mut().unwrap().instance_id = "second".into();
    slots.push(slot);
    q.snapshot(&both);
    assert!(
        !q.receive(stale, "list_plugin_hosts", &running(false), false)
            .unwrap()
    );
    let mut ready = running(false);
    ready["result"]["revision"] = json!(43);
    for (instance, generation) in [("fx", 9), ("second", 10)] {
        let (poll, cmd) = take(&mut q, &both);
        assert_eq!(cmd["op"], "list_plugin_hosts");
        q.receive(poll, "list_plugin_hosts", &ready, false).unwrap();
        if instance == "second" {
            let (start, cmd) = take(&mut q, &both);
            assert_eq!(cmd["action"], "start");
            assert_eq!(cmd["instance"], instance);
            let mut second = ready["result"]["hosts"][0].clone();
            second["instances"][1]["instance"] = json!(instance);
            second["generation"] = json!(generation);
            ready["result"]["hosts"]
                .as_array_mut()
                .unwrap()
                .push(second);
            q.receive(start, "control_plugin_host", &ready, false)
                .unwrap();
        }
        let (open, cmd) = take(&mut q, &both);
        assert_eq!(
            cmd,
            json!({"op":"control_plugin_editor","revision":43,"generation":generation,"instance":instance,"action":"open"})
        );
        let opened = json!({"ok":true,"result":{"instance":instance,"generation":generation,"revision":43,"pending":false}});
        q.receive(open, "control_plugin_editor", &opened, false)
            .unwrap();
    }
    assert!(q.jobs.is_empty());
}
