use super::*;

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
                assert!(outcome.unwrap_err().contains(NOT_FOUND));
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
    use crate::wrapper::loading::Action;

    let (mut q, doc) = placed(&Desktop::default());
    let window = q.jobs[0].window.as_ref().unwrap().ticket;
    answer(&mut q, &doc, "list_plugin_hosts", &hosts(false)).unwrap();
    let failure =
        json!({"ok":false,"code":"denied","error":"Discover the pinned plugin processor first"});
    assert!(answer(&mut q, &doc, "control_plugin_host", &failure).is_err());
    assert!(q.jobs.is_empty());
    q.act(window, Action::Retry, &doc);
    answer(&mut q, &doc, "list_plugin_hosts", &hosts(false)).unwrap();
    let cold = json!({"ok":true,"result":{"discovered":false,"busy":false,"modules":[]}});
    answer(&mut q, &doc, "list_plugins", &cold).unwrap();
    let busy = json!({"ok":true,"result":{"busy":true}});
    answer(&mut q, &doc, "discover_plugins", &busy).unwrap();
    answer(&mut q, &doc, "list_plugins", &catalog("a")).unwrap();
    let (_, start) = take(&mut q, &doc);
    assert_eq!(start["op"], "control_plugin_host");
    assert_eq!(start["instance"], "fx");
    assert!(q.edits.is_empty());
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
