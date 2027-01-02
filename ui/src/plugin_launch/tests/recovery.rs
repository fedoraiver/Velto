use super::*;
use crate::wrapper::loading::Action;

fn catalog(pin: &str) -> Value {
    json!({"ok":true,"result":{"discovered":true,"busy":false,"modules":[
        {"format":"vst3","fingerprint":pin.repeat(64),"classes":[{"cid":CID}]}
    ]}})
}

fn answer(q: &mut Launches, doc: &Document, op: &str, reply: &Value) -> Result<Progress, String> {
    let (ticket, request) = take(q, doc);
    assert_eq!(request["op"], op);
    q.receive(ticket, op, reply, false)
}

#[test]
fn refresh_between_lookup_and_start_rechecks_the_pin_before_admission() {
    for manual in [false, true] {
        for pin in ["a", "b"] {
            let (mut q, doc) = placed(&Desktop::default());
            if manual {
                q.clear();
                q.snapshot(&doc);
                assert!(q.jobs.is_empty());
                q.manual(&doc, device(&doc, "fx").unwrap().clone(), false);
            }
            answer(&mut q, &doc, "list_plugin_hosts", &hosts(false)).unwrap();
            if manual {
                answer(&mut q, &doc, "list_plugins", &catalog("a")).unwrap();
            }
            let deadline = q.jobs[0].deadline;
            answer(
                &mut q,
                &doc,
                "control_plugin_host",
                &json!({"ok":false,"code":"busy","error":"A plug-in discovery job is already running"}),
            )
            .unwrap();
            answer(&mut q, &doc, "list_plugin_editors", &starting(false)).unwrap();
            answer(&mut q, &doc, "list_plugin_hosts", &hosts(false)).unwrap();
            for _ in 0..2 {
                answer(
                    &mut q,
                    &doc,
                    "list_plugins",
                    &json!({"ok":true,"result":{"busy":true,"modules":[]}}),
                )
                .unwrap();
                assert_eq!(q.jobs[0].deadline, deadline);
            }
            let outcome = answer(&mut q, &doc, "list_plugins", &catalog(pin));
            if pin == "a" {
                outcome.unwrap();
                let (_, request) = take(&mut q, &doc);
                assert_eq!(
                    request,
                    json!({"op":"control_plugin_host","action":"start","isolated":true,
                        "instance":"fx","revision":42})
                );
            } else {
                let reason = outcome.unwrap_err();
                assert!(reason.contains(NOT_FOUND));
                #[cfg(all(windows, target_arch = "x86_64"))]
                assert!(reason.contains("Discover plug-ins"));
                assert!(q.jobs.is_empty());
            }
        }
    }
}

#[test]
fn concurrent_start_reuses_the_verified_generation_but_denial_stops_the_job() {
    for (code, reason) in [
        ("busy", "Plugin instance already hosted"),
        ("denied", "Local plugin permission was not granted"),
    ] {
        let doc = document(42, "fx");
        let mut q = Launches::default();
        q.manual(&doc, device(&doc, "fx").unwrap().clone(), false);
        answer(&mut q, &doc, "list_plugin_hosts", &hosts(false)).unwrap();
        answer(&mut q, &doc, "list_plugins", &catalog("a")).unwrap();
        let result = answer(
            &mut q,
            &doc,
            "control_plugin_host",
            &json!({"ok":false,"code":code,"error":reason}),
        );
        if code == "denied" {
            assert!(result.unwrap_err().contains(reason));
            assert!(q.jobs.is_empty());
            continue;
        }
        result.unwrap();
        answer(&mut q, &doc, "list_plugin_editors", &starting(false)).unwrap();
        answer(&mut q, &doc, "list_plugin_hosts", &running(false)).unwrap();
        let (ticket, request) = take(&mut q, &doc);
        assert_eq!(
            request,
            json!({"op":"control_plugin_editor","action":"open","instance":"fx",
                "generation":9,"revision":42,"embed_ticket":ticket})
        );
    }
}

#[test]
fn retry_after_placement_can_rebuild_an_empty_catalog_without_placing_again() {
    let (mut q, doc) = placed(&Desktop::default());
    let window = q.jobs[0].window.as_ref().unwrap().ticket;
    answer(&mut q, &doc, "list_plugin_hosts", &hosts(false)).unwrap();
    let failure =
        json!({"ok":false,"code":"denied","error":"Discover the pinned plugin processor first"});
    assert!(answer(&mut q, &doc, "control_plugin_host", &failure).is_err());
    assert!(q.jobs.is_empty());
    q.act(window, Action::Retry, &doc);
    answer(&mut q, &doc, "list_plugin_hosts", &hosts(false)).unwrap();
    answer(&mut q, &doc, "list_plugins", &cold_catalog()).unwrap();
    let busy = json!({"ok":true,"result":{"busy":true}});
    answer(&mut q, &doc, "discover_plugins", &busy).unwrap();
    answer(&mut q, &doc, "list_plugins", &catalog("a")).unwrap();
    let (_, start) = take(&mut q, &doc);
    assert_eq!(start["op"], "control_plugin_host");
    assert_eq!(start["instance"], "fx");
    assert!(q.edits.is_empty());
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn device_and_initial_list_share_one_startup_request() {
    let tools = [
        json!({"name":"list_plugins"}),
        json!({"name":"discover_plugins"}),
    ];
    for initial_sent in [false, true] {
        let doc = document(42, "fx");
        let mut studio = Studio::default();
        let manager = &mut studio.settings.plugins;
        assert_eq!(
            manager.take_status_request(&tools),
            Some(json!({"op":"list_plugins"}))
        );
        let startup = json!({"op":"discover_plugins","startup":true,"paths_version":"v1"});
        if initial_sent {
            manager.receive("list_plugins", &cold_catalog());
            assert_eq!(manager.take_status_request(&tools), Some(startup.clone()));
        }
        let q = &mut studio.plugin_launches;
        q.manual(&doc, device(&doc, "fx").unwrap().clone(), false);
        answer(q, &doc, "list_plugin_hosts", &hosts(false)).unwrap();
        let (ticket, cmd) = take(q, &doc);
        assert_eq!(cmd, json!({"op":"list_plugins"}));
        studio.plugin_launch_reply(ticket, "list_plugins", &cold_catalog());
        let (_, cmd) = take(&mut studio.plugin_launches, &doc);
        if initial_sent {
            assert_eq!(cmd, json!({"op":"list_plugins"}));
        } else {
            assert_eq!(cmd, startup);
        }
        assert_eq!(studio.settings.plugins.take_status_request(&tools), None);
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn device_lookup_never_falls_back_to_discovery_or_scan() {
    let doc = document(42, "fx");
    let begin = || {
        let mut q = Launches::default();
        q.manual(&doc, device(&doc, "fx").unwrap().clone(), false);
        answer(&mut q, &doc, "list_plugin_hosts", &hosts(false)).unwrap();
        q
    };
    for (key, value) in [
        ("can_discover", Value::Null),
        ("can_discover", json!(false)),
        ("paths_version", json!("")),
        ("search_paths", json!([])),
        (
            "search_paths",
            json!([{"format":"clap","path":"D:/FX","enabled":false,"source":"custom"}]),
        ),
        ("discovered", json!(true)),
        ("modules", json!([{}])),
    ] {
        let mut q = begin();
        let mut page = cold_catalog();
        page["result"][key] = value;
        assert!(
            answer(&mut q, &doc, "list_plugins", &page).is_err(),
            "{page}"
        );
        assert!(q.jobs.is_empty());
    }
    for reply in [
        json!({"ok":false,"code":"conflict","error":"Folders changed"}),
        json!({"ok":false,"code":"denied","error":"Permission revoked"}),
        cold_catalog(),
    ] {
        let mut q = begin();
        answer(&mut q, &doc, "list_plugins", &cold_catalog()).unwrap();
        let (ticket, cmd) = take(&mut q, &doc);
        assert_eq!(
            cmd,
            json!({"op":"discover_plugins","startup":true,"paths_version":"v1"})
        );
        assert!(
            q.receive(ticket, "discover_plugins", &reply, false)
                .is_err()
        );
        assert!(q.jobs.is_empty());
    }
}

#[test]
fn a_catalog_refusal_is_not_an_invitation_to_discover_again() {
    let doc = document(42, "fx");
    let mut q = Launches::default();
    q.manual(&doc, device(&doc, "fx").unwrap().clone(), false);
    answer(&mut q, &doc, "list_plugin_hosts", &hosts(false)).unwrap();
    let refused = json!({"ok":true,"result":{"discovered":false,"busy":false,
        "modules":[],"error":"Local permission was not granted"}});
    let message = answer(&mut q, &doc, "list_plugins", &refused).unwrap_err();
    assert!(message.contains("Local permission was not granted"));
    assert!(q.jobs.is_empty());
}

#[test]
fn pinned_module_error_survives_unrelated_failures_but_a_valid_duplicate_wins() {
    for duplicate in [false, true] {
        let doc = document(42, "fx");
        let mut q = Launches::default();
        q.manual(&doc, device(&doc, "fx").unwrap().clone(), false);
        answer(&mut q, &doc, "list_plugin_hosts", &hosts(false)).unwrap();
        let mut page = catalog("b");
        let modules = page["result"]["modules"].as_array_mut().unwrap();
        modules[0]["error"] = json!("Other build failed");
        modules.push(json!({"format":"vst3","fingerprint":"a".repeat(64),
            "error":"Module check failed","classes":[{"cid":CID}]}));
        if duplicate {
            modules.push(json!({"format":"vst3","fingerprint":"a".repeat(64),
                "error":null,"classes":[],"duplicates":[CID]}));
        }
        let result = answer(&mut q, &doc, "list_plugins", &page);
        if duplicate {
            assert!(matches!(result, Ok(Progress::Next(Step::Start))));
        } else {
            let message = result.unwrap_err();
            assert!(message.contains("Module check failed"));
            assert!(!message.contains("Other build failed"));
            assert!(q.jobs.is_empty());
        }
    }
}

fn failed_groups() -> Value {
    let mut reply = hosts(false);
    reply["result"]["error"] = json!("Unrelated failure");
    reply["result"]["failed"] = json!([
        {"generation":8,"instances":["other"],"error":"Unrelated failure"},
        {"generation":9,"instances":["fx"],"error":"Checkpoint restore failed"}
    ]);
    reply
}

#[test]
fn inspection_and_monitor_keep_the_failed_instances_own_cause() {
    let (mut q, doc) = placed(&Desktop::default());
    let reply = failed_groups();
    let error = answer(&mut q, &doc, "list_plugin_hosts", &reply).unwrap_err();
    assert!(error.contains("Checkpoint restore failed"));
    assert!(!error.contains("Unrelated failure"));
    let notice = q.new_failures(&doc, &reply, false).unwrap();
    assert!(notice.contains("Checkpoint restore failed"));
    assert!(!notice.contains("Unrelated failure"));
    assert!(q.new_failures(&doc, &reply, false).is_none());
    assert!(q.jobs.is_empty());
}

#[test]
fn missing_editor_reads_the_original_generation_once_and_never_reopens() {
    for generation in [9, 10] {
        let (mut q, doc) = placed(&Desktop::default());
        answer(&mut q, &doc, "list_plugin_hosts", &running(false)).unwrap();
        answer(&mut q, &doc, "control_plugin_editor", &editor_ack(true)).unwrap();
        answer(&mut q, &doc, "list_plugin_editors", &starting(false)).unwrap();
        let mut reply = failed_groups();
        reply["result"]["failed"][1]["generation"] = json!(generation);
        let message = answer(&mut q, &doc, "list_plugin_hosts", &reply).unwrap_err();
        assert_eq!(
            message.contains("Checkpoint restore failed"),
            generation == 9
        );
        assert!(!message.contains("Unrelated failure"));
        assert!(q.jobs.is_empty());
        assert_eq!(q.cancellation(&doc).unwrap()["generation"], 9);
    }
}

fn crashed() -> Value {
    let mut page = hosts(false);
    page["result"]["failed"] = json!([{
        "generation":9,"track":"keys","instances":["fx"],"restartable":true,
        "error":"Plugin control transfer failed: The pipe is being closed (232)"
    }]);
    page
}

fn failed_window() -> (Launches, Document, u64) {
    let (mut q, doc) = placed(&Desktop::default());
    let window = q.jobs[0].window.as_ref().unwrap().ticket;
    let message = answer(&mut q, &doc, "list_plugin_hosts", &crashed()).unwrap_err();
    assert!(message.contains("pipe is being closed"));
    assert!(q.jobs.is_empty());
    (q, doc, window)
}

#[test]
fn failed_editor_retry_requires_a_separate_restart_and_never_opens_the_replacement() {
    let (mut q, doc) = placed(&Desktop::default());
    let window = q.jobs[0].window.as_ref().unwrap().ticket;
    answer(&mut q, &doc, "list_plugin_hosts", &running(false)).unwrap();
    answer(&mut q, &doc, "control_plugin_editor", &editor_ack(true)).unwrap();
    let mut view = editors(false, false);
    view["result"]["editors"]["fx"]["error"] = json!("Editor failed");
    assert!(answer(&mut q, &doc, "list_plugin_editors", &view).is_err());
    assert_eq!(q.cancellation(&doc).unwrap()["generation"], 9);
    q.cancellations.pop_front();
    q.act(window, Action::Retry, &doc);
    assert!(answer(&mut q, &doc, "list_plugin_hosts", &crashed()).is_err());
    q.act(window, Action::Retry, &doc);
    q.act(window, Action::Restart(8), &doc);
    assert!(q.jobs.is_empty());
    q.act(window, Action::Restart(9), &doc);
    q.act(window, Action::Restart(9), &doc);
    answer(&mut q, &doc, "list_plugin_hosts", &crashed()).unwrap();
    let (ticket, request) = take(&mut q, &doc);
    assert_eq!(
        request,
        json!({"op":"control_plugin_host","action":"restart",
        "revision":42,"instance":"fx","generation":9})
    );
    let mut pending = crashed();
    pending["result"]["busy"] = json!(true);
    q.receive(ticket, "control_plugin_host", &pending, false)
        .unwrap();
    assert!(matches!(
        q.receive(ticket, "control_plugin_host", &pending, false),
        Ok(Progress::Ignored)
    ));
    answer(&mut q, &doc, "list_plugin_hosts", &pending).unwrap();
    let mut replacement = running(false);
    replacement["result"]["hosts"][0]["generation"] = json!(10);
    replacement["result"]["hosts"][0]["track"] = json!("keys");
    replacement["result"]["hosts"][0]["instances"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    assert!(matches!(
        answer(&mut q, &doc, "list_plugin_hosts", &replacement),
        Ok(Progress::Running)
    ));
    q.act(window, Action::Restart(9), &doc);
    assert!(q.jobs.is_empty() && q.failed.is_empty() && q.ready.is_empty());
    assert!(q.edits.is_empty() && q.cancellations.is_empty());
}

#[test]
fn restart_rechecks_the_failed_group_and_never_falls_back_to_start_or_open() {
    for change in [
        "group",
        "checkpoint",
        "track",
        "generation",
        "running",
        "removed",
        "format",
        "busy",
        "stopping",
        "revision",
        "duplicate",
    ] {
        let (mut q, doc, window) = failed_window();
        q.act(window, Action::Restart(9), &doc);
        let mut page = crashed();
        let result = &mut page["result"];
        match change {
            "group" => result["failed"][0]["instances"] = json!(["fx", "aux"]),
            "checkpoint" => result["failed"][0]["restartable"] = json!(false),
            "track" => result["failed"][0]["track"] = json!("other"),
            "generation" => result["failed"][0]["generation"] = json!(10),
            "running" => result["hosts"] = running(false)["result"]["hosts"].clone(),
            "removed" => result["failed"] = json!([]),
            "format" => result["formats"]["vst3"] = json!(false),
            "busy" => result["busy"] = json!(true),
            "stopping" => result["stopping"] = json!([{"generation":8,"instances":["fx"]}]),
            "revision" => result["revision"] = json!(43),
            "duplicate" => result["failed"] = json!([result["failed"][0], result["failed"][0]]),
            _ => unreachable!(),
        }
        let _ = answer(&mut q, &doc, "list_plugin_hosts", &page);
        assert!(q.jobs.is_empty() && q.ready.is_empty(), "{change}");
    }
}

#[test]
fn restart_cannot_outlive_a_close_project_change_or_denied_request() {
    for change in [
        "close", "project", "pin", "bypass", "revision", "denied", "busy", "timeout",
    ] {
        let (mut q, mut doc, window) = failed_window();
        q.act(window, Action::Restart(9), &doc);
        answer(&mut q, &doc, "list_plugin_hosts", &crashed()).unwrap();
        match change {
            "close" => q.act(window, Action::Close, &doc),
            "project" => doc.project.as_mut().unwrap().id = "another".into(),
            "pin" | "bypass" => {
                let device = doc.project.as_mut().unwrap().tracks[0].inserts[0]
                    .device
                    .as_mut()
                    .unwrap();
                if change == "pin" {
                    device.fingerprint = Some("b".repeat(64));
                } else {
                    device.bypassed = true;
                }
            }
            "revision" => doc.revision += 1,
            "denied" | "busy" | "timeout" => {
                let (ticket, request) = take(&mut q, &doc);
                assert_eq!(request["action"], "restart");
                if change == "timeout" {
                    q.jobs[0].deadline = Some(Instant::now());
                }
                let reply = json!({"ok":false,"code":change,"error":"Restart refused"});
                assert!(
                    q.receive(ticket, "control_plugin_host", &reply, false)
                        .is_err()
                );
                q.act(window, Action::Restart(9), &doc);
                assert!(matches!(
                    q.receive(ticket, "control_plugin_host", &hosts(true), false),
                    Ok(Progress::Ignored)
                ));
            }
            _ => unreachable!(),
        }
        assert!(q.next(&doc, Instant::now() + POLL).is_none(), "{change}");
        assert!(q.ready.is_empty());
    }
}

#[test]
fn inspection_and_background_monitor_cannot_authorize_a_restart() {
    for change in ["busy", "stopping", "shared", "no checkpoint"] {
        let (mut q, doc) = placed(&Desktop::default());
        let window = q.jobs[0].window.as_ref().unwrap().ticket;
        let mut page = crashed();
        match change {
            "busy" => page["result"]["busy"] = json!(true),
            "stopping" => page["result"]["stopping"] = json!([{"generation":9,"instances":["fx"]}]),
            "shared" => page["result"]["failed"][0]["instances"] = json!(["other", "fx"]),
            _ => page["result"]["failed"][0]["restartable"] = json!(false),
        }
        assert!(answer(&mut q, &doc, "list_plugin_hosts", &page).is_err());
        assert!(q.new_failures(&doc, &crashed(), false).is_some());
        q.act(window, Action::Restart(9), &doc);
        assert!(q.jobs.is_empty(), "{change}");
        q.act(window, Action::Retry, &doc);
        if matches!(change, "busy" | "stopping") {
            assert!(answer(&mut q, &doc, "list_plugin_hosts", &crashed()).is_err());
            assert!(matches!(
                q.failed[0].0.recovery,
                Recovery::Restart { generation: 9, .. }
            ));
        } else {
            let Recovery::Inspector(help) = q.failed[0].0.recovery else {
                panic!("{change}")
            };
            assert!(help.contains(if change == "shared" {
                "Restart group…"
            } else {
                "Stop group"
            }));
        }
        assert!(q.jobs.is_empty());
    }
}

#[test]
fn pending_restart_is_not_replayed_after_a_late_refusal_or_an_adjacent_placement() {
    for placement in [false, true] {
        let (mut q, doc, window) = failed_window();
        q.act(window, Action::Restart(9), &doc);
        answer(&mut q, &doc, "list_plugin_hosts", &crashed()).unwrap();
        let (ticket, restart) = take(&mut q, &doc);
        assert_eq!(restart["action"], "restart");
        if placement {
            let mut request = edit();
            request["revision"] = json!(42);
            q.panel_request(Some(Panel::Browser), Some(&request));
            let edit = q.track(&request, &Desktop::default()).unwrap();
            let mut reply = success();
            reply["result"]["revision"] = json!(43);
            reply["result"]["instance_id"] = json!("second");
            q.edited(edit, Some(&doc), &reply);
            assert!(q.jobs.iter().all(|j| j.device.instance_id != "fx"));
            q.snapshot(&document(43, "fx"));
            assert!(matches!(
                q.receive(ticket, "control_plugin_host", &hosts(true), false),
                Ok(Progress::Ignored)
            ));
        } else {
            q.receive(ticket, "control_plugin_host", &hosts(true), false)
                .unwrap();
            let mut refused = crashed();
            refused["result"]["error_kind"] = json!("approval_denied");
            let error = answer(&mut q, &doc, "list_plugin_hosts", &refused).unwrap_err();
            assert!(error.contains("permission was not granted"));
        }
        assert!(q.jobs.is_empty() && q.ready.is_empty());
    }
}
