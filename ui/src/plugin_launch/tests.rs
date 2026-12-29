use super::*;

const CID: &str = "0123456789ABCDEF0123456789ABCDEF";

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
