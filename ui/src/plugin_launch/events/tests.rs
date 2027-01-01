use super::*;
use crate::plugin_launch::{Progress, TIMEOUT, device};
use serde_json::json;

fn launch(step: Step) -> (Launches, Document, Instant, Value) {
    let doc: Document = serde_json::from_value(json!({
        "file":"mock.velto","revision":42,"source":"",
        "project":{"id":"project","id_persisted":true,"title":"Mock","tempo":120.,"meter":[4,4],
            "bars":1,"sections":[],"tracks":[{"id":"keys","name":"Keys","sound":"sine","color":[0,0,0],"line":1,
            "gain_db":0,"pan":0,"mute":false,"solo":false,"clips":[],
            "inserts":[{"id":"slot","latency_frames":0,"device":{
                "instance_id":"fx","format":"vst3","class_id":"0123456789ABCDEF0123456789ABCDEF",
                "fingerprint":"a".repeat(64),"bypassed":false
            }}]}]}
    })).unwrap();
    let mut q = Launches::default();
    q.manual(&doc, device(&doc, "fx").unwrap().clone(), false);
    q.jobs[0].step = step;
    let now = Instant::now();
    let (ticket, request) = q.next(&doc, now).unwrap();
    let (ack, phase) = if step == Step::Start {
        (
            json!({"revision":42,"editor_watch":11,"hosts":[],"busy":true}),
            "host_ready",
        )
    } else {
        q.jobs[0].generation = Some(9);
        (
            json!({"revision":42,"editor_watch":11,"instance":"fx","generation":9,"pending":true}),
            "window_created",
        )
    };
    let event = json!({"watch":11,"revision":42,"project_id":"project","instance":"fx",
        "generation":9,"embed_ticket":request["embed_ticket"],"phases":[phase]});
    q.notify(&event, &doc, now);
    assert_eq!(q.jobs[0].ticket, Some(ticket));
    let reply = json!({"ok":true,"result":ack});
    assert!(matches!(
        q.receive_at(ticket, step.op(), &reply, false, now),
        Ok(Progress::Next(_))
    ));
    (q, doc, now, event)
}

fn pending() -> Value {
    json!({"ok":true,"result":{"revision":42,"project_id":"project","busy":true,
        "editors":{"fx":{"generation":9,"editor_open":false,"pending":true}}}})
}

#[test]
fn editor_events_virtual_clock_cuts_backoff_without_changing_the_missing_event_path() {
    let ms = Duration::from_millis;
    for delivered in [false, true] {
        let (mut q, doc, start, event) = launch(Step::Show { generation: 9 });
        let watch = q.jobs[0].watch.as_ref().unwrap();
        assert_eq!(watch.delay_ms(start, 100), 16);
        assert_eq!(watch.delay_ms(start + ms(320), 100), 50);
        assert_eq!(watch.delay_ms(start + ms(320), 33), 33);
        assert_eq!(watch.delay_ms(start + ms(3000), 100), 100);
        let mut now = start;
        for interval in [16, 32, 64] {
            now += ms(interval);
            let (ticket, request) = q.next(&doc, now).unwrap();
            assert_eq!(request["op"], "list_plugin_editors");
            q.receive_at(ticket, "list_plugin_editors", &pending(), false, now)
                .unwrap();
        }
        let due = now + ms(100);
        assert_eq!(q.jobs[0].due, due);
        let deadline = q.jobs[0].deadline;
        let arrived = now + ms(16);
        if delivered {
            q.notify(&event, &doc, arrived);
        }
        let observed = if delivered { arrived } else { due };
        assert!(q.next(&doc, observed - ms(1)).is_none());
        let (ticket, request) = q.next(&doc, observed).unwrap();
        assert_eq!(request, json!({"op":"list_plugin_editors"}));
        assert_eq!(q.jobs[0].deadline, deadline);
        assert_eq!(due - observed, ms(if delivered { 84 } else { 0 }));
        let mut reply = pending();
        reply["result"]["editors"]["fx"] = json!({"generation":9,"pending":false,"editor_open":true,
            "placement_pending":false,"editor_metrics":{"width":800,"height":500,
            "dpi":144,"scale":1.0,"scale_status":"unrequested"}});
        assert!(matches!(
            q.receive_at(ticket, "list_plugin_editors", &reply, false, observed),
            Ok(Progress::Open {
                native: true,
                generation: 9,
                ..
            })
        ));
        assert!(q.jobs.is_empty() && q.ready.len() == 1);
    }
}

#[test]
fn editor_events_never_replace_the_host_read_or_create_a_window() {
    let (mut q, doc, now, event) = launch(Step::Start);
    q.notify(&event, &doc, now);
    let (ticket, request) = q.next(&doc, now).unwrap();
    assert_eq!(request, json!({"op":"list_plugin_editors"}));
    let idle = json!({"ok":true,"result":{"project_id":"project","revision":42,"busy":false,"editors":{}}});
    q.receive_at(ticket, "list_plugin_editors", &idle, false, now)
        .unwrap();
    let (ticket, request) = q.next(&doc, now).unwrap();
    assert_eq!(request, json!({"op":"list_plugin_hosts"}));
    let wrong = json!({"ok":true,"result":{"revision":42,"available":true,"hosts":[{
        "generation":9,"instances":[{"instance":"fx","format":"vst3",
        "class_id":"0123456789ABCDEF0123456789ABCDEF","fingerprint":"b".repeat(64),
        "editor_supported":true,"editor_open":false}]
    }]}});
    assert!(matches!(
        q.receive_at(ticket, "list_plugin_hosts", &wrong, false, now),
        Ok(Progress::Done)
    ));
    assert!(q.jobs.is_empty() && q.ready.is_empty());
}

#[test]
fn editor_events_ignore_stale_or_unknown_changes_and_coalesce_an_in_flight_wake() {
    let (mut q, doc, now, event) = launch(Step::Show { generation: 9 });
    for (field, value) in [
        ("revision", json!(41)),
        ("project_id", json!("other")),
        ("watch", json!(10)),
        ("instance", json!("other")),
        ("generation", json!(8)),
        ("embed_ticket", json!(999)),
        ("embed_ticket", Value::Null),
        ("phases", json!(["host_ready"])),
        ("phases", json!(["interactive"])),
    ] {
        let mut stale = event.clone();
        stale[field] = value;
        q.notify(&stale, &doc, now);
        assert!(q.next(&doc, now).is_none(), "{field}");
    }
    let now = q.jobs[0].due;
    let (ticket, _) = q.next(&doc, now).unwrap();
    let mut measured = event.clone();
    measured["phases"] = json!(["client_measured"]);
    for change in [&measured, &event, &measured] {
        q.notify(change, &doc, now);
        assert!(q.next(&doc, now).is_none());
    }
    q.receive_at(ticket, "list_plugin_editors", &pending(), false, now)
        .unwrap();
    let (retry, request) = q.next(&doc, now).unwrap();
    assert_ne!(retry, ticket);
    assert_eq!(request["op"], "list_plugin_editors");
    q.receive_at(retry, "list_plugin_editors", &pending(), false, now)
        .unwrap();
    for change in [&event, &measured] {
        q.notify(change, &doc, now);
        assert!(q.next(&doc, now).is_none());
    }
    assert!(q.ready.is_empty());
}

#[test]
fn editor_events_end_only_the_matching_watch_and_cannot_certify_input() {
    let (mut q, doc, start, mut event) = launch(Step::Show { generation: 9 });
    let watch = q.jobs[0].watch.as_ref().unwrap();
    assert!(watch.current(Some(42), start));
    assert!(!watch.current(Some(43), start));
    assert!(!watch.current(Some(42), start + TIMEOUT));
    let mut close = json!({"op":"control_plugin_editor","action":"close","instance":"fx",
        "generation":9,"embed_ticket":event["embed_ticket"]});
    assert!(watch.cancelled_by(&close));
    close["embed_ticket"] = json!(999);
    assert!(!watch.cancelled_by(&close));
    event["phases"] = json!(["window_created", "client_measured"]);
    q.notify(&event, &doc, start);
    assert!(!q.jobs[0].watch.as_ref().unwrap().current(Some(42), start));
    let (ticket, _) = q.next(&doc, start).unwrap();
    let mut reply = pending();
    reply["result"]["editors"]["fx"] = json!({
        "generation":9,"editor_open":true,"pending":false,"placement_pending":false,
        "editor_metrics":{"width":0,"height":500,"dpi":144,"scale":1.,"scale_status":"unrequested"}
    });
    assert!(matches!(
        q.receive_at(ticket, "list_plugin_editors", &reply, false, start),
        Ok(Progress::Next(Step::Preparing { generation: 9 }))
    ));
    assert!(q.ready.is_empty());
}

#[test]
fn editor_events_do_not_extend_deadlines_or_revive_cancelled_or_disconnected_jobs() {
    for outcome in ["cancel", "disconnect", "timeout"] {
        let (mut q, doc, _, event) = launch(Step::Show { generation: 9 });
        let sent = q.jobs[0].due;
        let (ticket, _) = q.next(&doc, sent).unwrap();
        let end = sent + TIMEOUT;
        match outcome {
            "cancel" => q.cancel_editor("fx"),
            "disconnect" => q.clear(),
            _ => {
                q.notify(&event, &doc, end);
                assert!(q.expired(end));
                assert!(
                    q.receive_at(ticket, "list_plugin_editors", &pending(), false, end)
                        .is_err()
                );
            }
        }
        q.notify(&event, &doc, end);
        assert!(q.jobs.is_empty() && q.ready.is_empty());
        assert!(q.next(&doc, end).is_none());
        if outcome == "disconnect" {
            assert!(q.cancellation(&doc).is_none());
        } else {
            assert_eq!(
                q.cancellation(&doc).unwrap()["embed_ticket"],
                event["embed_ticket"]
            );
        }
    }
}

#[test]
fn editor_timeline_attaching_to_a_background_start_does_not_claim_it() {
    let (mut q, doc, _, _) = launch(Step::Start);
    let plugin = device(&doc, "fx").unwrap().clone();
    let job = &mut q.jobs[0];
    job.window = None;
    job.step = Step::Start;
    job.ticket = Some(71);
    job.queued(71);
    assert!(job.traced_start);
    q.manual(&doc, plugin, false);
    assert_eq!(q.jobs.len(), 1);
    assert_eq!(q.jobs[0].ticket, Some(71));
    assert!(!q.jobs[0].traced_start);
}

#[test]
fn editor_events_external_ticket_cannot_cancel_an_embedded_open() {
    let now = Instant::now();
    let cmd = json!({"op":"control_plugin_editor","instance":"fx","action":"open",
        "revision":42,"generation":9,"external_ticket":17});
    let reply = json!({"ok":true,"result":{"revision":42,"generation":9,
        "instance":"fx","pending":true,"editor_watch":11}});
    let mut watch = Watch::request(&cmd, now)
        .unwrap()
        .acknowledge(&reply)
        .unwrap();
    let mut close = cmd.clone();
    close["action"] = json!("close");
    assert!(watch.cancelled_by(&close));
    close["external_ticket"] = Value::Null;
    close["embed_ticket"] = json!(17);
    assert!(!watch.cancelled_by(&close));
    let mut event = json!({"watch":11,"revision":42,"instance":"fx","project_id":"project",
        "generation":9,"embed_ticket":17,"phases":["window_created"]});
    assert!(!watch.accept(&event, Some(42), now));
    event["embed_ticket"] = Value::Null;
    event["external_ticket"] = json!(17);
    assert!(watch.accept(&event, Some(42), now));
    assert!(!watch.current(Some(42), now));
}
