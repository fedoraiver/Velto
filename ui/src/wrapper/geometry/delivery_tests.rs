//! Exercise the desktop placement queue with metadata only.
use super::HIDDEN;
use crate::wrapper::{Mode, Operation, Poll, View, Wrapper};
use crate::{Document, plugins};
use serde_json::{Value, json};
use velto_protocol::editor_surface::EditorSurface;

fn visible(x: i32) -> EditorSurface {
    EditorSurface {
        x,
        y: 50,
        width: 300,
        height: 220,
        visible: true,
        stream: Some(velto_protocol::editor_surface::EditorStream {
            nonce: [7; 16],
            width: 640,
            height: 480,
        }),
        ..HIDDEN
    }
}

fn send(view: &mut View, ticket: u64, surface: EditorSurface) -> Option<Value> {
    let mut sent = None;
    view.dispatch("fx", 10, Some(surface), |cmd| {
        assert_eq!(cmd["instance"], "fx");
        assert_eq!(cmd["revision"], 10);
        assert_eq!(cmd["generation"], 7);
        sent = Some(cmd);
        Ok(ticket)
    });
    sent
}

fn accepted() -> Value {
    json!({"ok":true,"result":{"instance":"fx","generation":7,"revision":10,"pending":true}})
}

fn status(pending: bool) -> Value {
    json!({"editor_open":true,"generation":7,"pending":false,
        "placement_pending":pending,"placement_error":null})
}

#[test]
fn uncover_supersedes_a_queued_hide_and_only_the_latest_position_can_receive_focus() {
    let mut wrapper = Wrapper::default();
    wrapper.open("fx", 7, true);
    let view = wrapper.views.get_mut("fx").unwrap();
    let first = visible(20);
    let last = visible(70);
    assert_eq!(send(view, 1, first).unwrap()["surface"], json!(first));
    view.acknowledge("fx", 1, &accepted());
    assert!(view.applied.is_none());
    assert!(send(view, 2, first).is_none());
    view.observe(&status(false));
    assert_eq!(view.applied.unwrap().surface, Some(first));
    assert_eq!(send(view, 3, HIDDEN).unwrap()["surface"], json!(HIDDEN));
    assert_eq!(
        send(view, 4, visible(40)).unwrap()["surface"],
        json!(visible(40))
    );
    view.acknowledge("fx", 3, &accepted());
    assert_eq!(view.pending.unwrap().0, 4);
    view.begin(Operation::Focus, 10);
    assert_eq!(send(view, 5, last).unwrap()["surface"], json!(last));
    view.acknowledge("fx", 3, &accepted());
    assert_eq!(view.pending.unwrap().0, 5);
    view.acknowledge("fx", 5, &accepted());
    view.observe(&status(true));
    assert_eq!(view.applied.unwrap().surface, Some(first));
    assert!(send(view, 6, last).is_none());
    view.observe(&status(false));
    assert_eq!(view.applied.unwrap().surface, Some(last));
    assert_eq!(send(view, 7, last).unwrap()["action"], "focus");
    assert!(send(view, 8, last).is_none());
}

#[test]
fn drag_release_supersedes_late_moves_even_when_returning_to_the_applied_position() {
    let mut wrapper = Wrapper::default();
    wrapper.open("fx", 7, true);
    let view = wrapper.views.get_mut("fx").unwrap();
    let home = visible(1);
    send(view, 1, home).unwrap();
    view.acknowledge("fx", 1, &accepted());
    view.observe(&status(false));
    for ticket in 2..=4096 {
        let position = visible(ticket as i32);
        assert_eq!(
            send(view, ticket, position).unwrap()["surface"],
            json!(position)
        );
        assert!(send(view, ticket + 1, position).is_none());
    }
    view.begin(Operation::Focus, 10);
    assert_eq!(send(view, 4097, home).unwrap()["surface"], json!(home));
    view.acknowledge("fx", 4097, &accepted());
    let refused = json!({"ok":false,"code":"invalid","error":"Old move"});
    let ok = accepted();
    for ticket in (2..=4096).rev() {
        view.acknowledge("fx", ticket, if ticket % 2 == 0 { &refused } else { &ok });
    }
    assert_eq!(view.mode, Mode::Native);
    assert!(view.failure.is_none());
    assert!(!view.can_focus(10, Some(home)));
    view.observe(&status(false));
    assert_eq!(send(view, 4098, home).unwrap()["action"], "focus");
}

#[test]
fn busy_replacement_never_confirms_the_previously_queued_target() {
    let mut wrapper = Wrapper::default();
    wrapper.open("fx", 7, true);
    let view = wrapper.views.get_mut("fx").unwrap();
    let home = visible(20);
    send(view, 1, home).unwrap();
    view.acknowledge("fx", 1, &accepted());
    send(view, 2, HIDDEN).unwrap();
    send(view, 3, home).unwrap();
    view.acknowledge("fx", 3, &json!({"ok":false,"code":"busy"}));
    view.acknowledge("fx", 2, &accepted());
    view.observe(&status(false));
    assert!(!view.can_focus(10, Some(home)));
    view.retry = None;
    assert_eq!(send(view, 4, home).unwrap()["surface"], json!(home));
    view.acknowledge("fx", 4, &accepted());
    view.observe(&status(false));
    assert!(view.can_focus(10, Some(home)));
}

#[test]
fn backpressure_on_release_invalidates_the_in_flight_hide_until_resubmission() {
    let mut wrapper = Wrapper::default();
    wrapper.open("fx", 7, true);
    let view = wrapper.views.get_mut("fx").unwrap();
    let area = visible(20);
    send(view, 1, area).unwrap();
    view.acknowledge("fx", 1, &accepted());
    view.observe(&status(false));
    send(view, 2, HIDDEN).unwrap();
    view.dispatch("fx", 10, Some(area), |_| Err("Queue full".into()));
    view.acknowledge("fx", 2, &json!({"ok":false,"code":"invalid"}));
    assert_eq!(view.mode, Mode::Native);
    assert!(!view.can_focus(10, Some(area)));
    assert_eq!(send(view, 4, area).unwrap()["surface"], json!(area));
}

#[test]
fn closing_a_menu_restores_unchanged_bounds_even_after_queue_backpressure() {
    let mut wrapper = Wrapper::default();
    wrapper.open("fx", 7, true);
    let view = wrapper.views.get_mut("fx").unwrap();
    let area = visible(20);
    send(view, 1, area).unwrap();
    view.acknowledge("fx", 1, &accepted());
    view.observe(&status(false));
    send(view, 2, HIDDEN).unwrap();
    view.acknowledge("fx", 2, &accepted());
    view.dispatch("fx", 10, Some(area), |_| Err("Queue full".into()));
    assert_eq!(send(view, 3, area).unwrap()["surface"], json!(area));
    view.acknowledge("fx", 3, &accepted());
    assert!(send(view, 4, area).is_none());
    view.observe(&status(false));
    assert!(view.can_focus(10, Some(area)));
    assert!(send(view, 5, area).is_none());
}

#[test]
fn failed_restore_cannot_confirm_focus_or_repeat_on_each_poll() {
    let mut wrapper = Wrapper::default();
    wrapper.open("fx", 7, true);
    let view = wrapper.views.get_mut("fx").unwrap();
    let area = visible(20);
    send(view, 1, area).unwrap();
    view.acknowledge("fx", 1, &accepted());
    view.observe(&status(false));
    view.set_mode(Mode::External);
    view.begin(Operation::Focus, 10);
    let restore = send(view, 2, area).unwrap();
    assert_eq!(restore["op"], "place_plugin_editor");
    assert!(restore["surface"].is_null());
    view.acknowledge("fx", 2, &accepted());
    let mut failed = status(false);
    failed["placement_error"] = json!("Restore failed");
    for _ in 0..2 {
        view.observe(&failed);
        assert!(!view.can_focus(10, None));
        assert!(send(view, 3, area).is_none());
    }
    assert_eq!(view.request_error.as_deref(), Some("Restore failed"));
}

#[test]
fn old_or_malformed_placement_replies_cannot_detach_a_live_view() {
    for (key, value) in [
        ("instance", json!("other")),
        ("generation", json!(6)),
        ("revision", json!(9)),
        ("pending", Value::Null),
    ] {
        let mut wrapper = Wrapper::default();
        wrapper.open("fx", 7, true);
        let view = wrapper.views.get_mut("fx").unwrap();
        send(view, 1, HIDDEN).unwrap();
        let mut stale = accepted();
        stale["result"][key] = value;
        view.acknowledge("fx", 1, &stale);
        assert_eq!(view.mode, Mode::Native);
        assert!(view.applied.is_none() && !view.confirmed && view.failure.is_none());
        assert_eq!(
            send(view, 2, visible(60)).unwrap()["surface"],
            json!(visible(60))
        );
    }
}

fn document() -> Document {
    serde_json::from_value(json!({
        "file":"mock.velto","revision":10,"source":"",
        "project":{"id":"project","id_persisted":true,"title":"Mock","tempo":120.,
            "meter":[4,4],"bars":1,"sections":[],"tracks":[]}
    }))
    .unwrap()
}

#[test]
fn editor_launch_probes_negotiated_size_before_the_regular_device_refresh() {
    use std::time::{Duration, Instant};
    let mut wrapper = Wrapper::default();
    let doc = document();
    let mut manager = plugins::Manager::default();
    manager.observe_wrapper_hosts(&json!({"ok":true,"result":{"revision":10,"failed":[],
        "hosts":[{"generation":7,"instances":[{"instance":"fx","editor_open":true}]}]}}));
    wrapper.open("fx", 7, true);
    let now = Instant::now();
    wrapper.next = Some(now + Duration::from_millis(500));
    let surface = visible(20);
    send(wrapper.views.get_mut("fx").unwrap(), 1, surface).unwrap();
    assert_eq!(wrapper.poll_due(now), Some(Poll::Editors));
    wrapper.serial = 2;
    wrapper.sent_poll(now, 10, Poll::Editors);
    let next = now + Duration::from_millis(16);
    assert_eq!(wrapper.poll_due(next), None);
    wrapper.receive(1, &accepted(), Some(&doc), &mut manager);
    let mut page = json!({"ok":true,"result":{"revision":10,"project_id":"project",
        "editors":{"fx":status(true)}}});
    wrapper.receive(2, &page, Some(&doc), &mut manager);
    assert_eq!(wrapper.poll_due(now), None);
    assert_eq!(wrapper.poll_due(next), Some(Poll::Editors));
    assert!(!wrapper.views["fx"].can_focus(10, Some(surface)));
    wrapper.serial = 3;
    wrapper.sent_poll(next, 10, Poll::Editors);
    let row = &mut page["result"]["editors"]["fx"];
    row["placement_pending"] = false.into();
    row["editor_metrics"] = json!({"width":960,"height":720,"dpi":144,
        "scale":1.0,"scale_status":"applied"});
    wrapper.receive(3, &page, Some(&doc), &mut manager);
    assert_eq!(
        manager.wrapper_host(10, "fx").unwrap().1["editor_metrics"]["width"],
        960
    );
    let mut replacement = surface;
    let stream = replacement.stream.as_mut().unwrap();
    stream.width = 960;
    stream.height = 720;
    stream.nonce = [8; 16];
    send(wrapper.views.get_mut("fx").unwrap(), 4, replacement).unwrap();
    assert!(!wrapper.views["fx"].can_focus(10, Some(replacement)));
    assert_eq!(
        wrapper.poll_due(now + Duration::from_millis(32)),
        Some(Poll::Editors)
    );
    assert_eq!(
        wrapper.poll_due(now + Duration::from_millis(500)),
        Some(Poll::Devices)
    );
    send(wrapper.views.get_mut("fx").unwrap(), 5, HIDDEN).unwrap();
    assert_eq!(
        wrapper.poll_due(now + Duration::from_millis(501)),
        Some(Poll::Devices)
    );
    assert!(wrapper.handoff.is_none());
}

#[test]
fn poll_overtaken_by_a_replacement_ack_still_settles_the_other_instance() {
    let doc = document();
    let mut manager = plugins::Manager::default();
    manager.observe_wrapper_hosts(&json!({"ok":true,"result":{"revision":10,"failed":[],
        "hosts":[{"generation":7,"instances":[{"instance":"fx","editor_open":true},
            {"instance":"other","editor_open":false}]}]}}));
    let mut wrapper = Wrapper::default();
    wrapper.open("fx", 7, true);
    wrapper.open("other", 7, true);
    let other = wrapper.views.get_mut("other").unwrap();
    other.dispatch("other", 10, Some(visible(400)), |_| Ok(1));
    let mut reply = accepted();
    reply["result"]["instance"] = json!("other");
    wrapper.receive(1, &reply, Some(&doc), &mut manager);
    send(wrapper.views.get_mut("fx").unwrap(), 2, HIDDEN).unwrap();
    wrapper.poll = Some((3, 10, Poll::Devices));
    send(wrapper.views.get_mut("fx").unwrap(), 4, visible(20)).unwrap();
    wrapper.receive(4, &accepted(), Some(&doc), &mut manager);
    let older = json!({"ok":true,"result":{"revision":10,"project_id":"project",
        "editors":{"fx":{"generation":7,"editor_open":false,"pending":false},
            "other":status(false)}}});
    wrapper.receive(3, &older, Some(&doc), &mut manager);
    assert!(wrapper.views["fx"].open);
    assert!(!wrapper.views["fx"].can_focus(10, Some(visible(20))));
    assert!(wrapper.views["other"].can_focus(10, Some(visible(400))));
    for id in ["fx", "other"] {
        assert_eq!(manager.wrapper_host(10, id).unwrap().1["editor_open"], true);
    }
    wrapper.poll = Some((5, 10, Poll::Devices));
    let mut latest = older;
    latest["result"]["editors"]["fx"] = status(false);
    wrapper.receive(5, &latest, Some(&doc), &mut manager);
    assert!(wrapper.views["fx"].can_focus(10, Some(visible(20))));
}

#[test]
fn old_generation_and_missing_document_replies_cannot_authorize_focus() {
    let doc = document();
    let mut wrapper = Wrapper::default();
    let mut manager = plugins::Manager::default();
    wrapper.open("fx", 7, true);
    send(wrapper.views.get_mut("fx").unwrap(), 1, HIDDEN).unwrap();
    wrapper.open("fx", 8, true);
    let view = wrapper.views.get_mut("fx").unwrap();
    view.dispatch("fx", 10, Some(visible(20)), |_| Ok(2));
    wrapper.receive(
        1,
        &json!({"ok":false,"code":"invalid"}),
        Some(&doc),
        &mut manager,
    );
    assert_eq!(wrapper.views["fx"].pending.unwrap().0, 2);
    let mut latest = accepted();
    latest["result"]["generation"] = json!(8);
    wrapper.receive(2, &latest, None, &mut manager);
    let view = &wrapper.views["fx"];
    assert!(view.pending.is_none() && view.queued.is_none());
    assert!(!view.can_focus(10, Some(visible(20))));
    assert_eq!(view.mode, Mode::Native);
}

#[test]
fn stale_poll_before_ack_and_old_revision_failure_cannot_close_or_detach_a_new_position() {
    let mut wrapper = Wrapper::default();
    let mut manager = plugins::Manager::default();
    let mut doc = document();
    wrapper.open("fx", 7, true);
    wrapper.open("other", 8, true);
    let other = wrapper.views.get_mut("other").unwrap();
    other.dispatch("other", 10, Some(visible(360)), |_| Ok(1));
    let mut reply = accepted();
    reply["result"]["instance"] = json!("other");
    reply["result"]["generation"] = json!(8);
    other.acknowledge("other", 1, &reply);
    wrapper.poll = Some((2, 10, Poll::Devices));
    send(wrapper.views.get_mut("fx").unwrap(), 3, visible(20)).unwrap();
    let older = json!({"ok":true,"result":{"revision":10,"project_id":"project",
        "editors":{"fx":{"generation":7,"editor_open":false,"pending":false},
            "other":{"generation":8,"editor_open":true,"pending":false,
                "placement_pending":false,"placement_error":null}}}});
    wrapper.receive(2, &older, Some(&doc), &mut manager);
    assert!(wrapper.views["fx"].open);
    assert!(wrapper.views["other"].can_focus(10, Some(visible(360))));
    // A poll with a newer ticket may also arrive before the placement reply.
    wrapper.poll = Some((4, 10, Poll::Devices));
    wrapper.receive(4, &older, Some(&doc), &mut manager);
    assert!(wrapper.views["fx"].open);
    assert_eq!(wrapper.views["fx"].pending.unwrap().0, 3);
    doc.revision = 11;
    wrapper.receive(
        3,
        &json!({"ok":false,"code":"invalid"}),
        Some(&doc),
        &mut manager,
    );
    let view = &wrapper.views["fx"];
    assert_eq!(view.mode, Mode::Native);
    assert_eq!(view.desired(11, Some(visible(50))).unwrap().revision, 11);
}
