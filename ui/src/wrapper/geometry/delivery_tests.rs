//! Exercise the desktop placement queue with metadata only.
use super::HIDDEN;
use crate::wrapper::{Mode, Operation, View, Wrapper};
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
    assert!(send(view, 4, visible(40)).is_none());
    view.acknowledge("fx", 3, &accepted());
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

#[test]
fn stale_poll_before_ack_and_old_revision_failure_cannot_close_or_detach_a_new_position() {
    let mut wrapper = Wrapper::default();
    let mut manager = plugins::Manager::default();
    let mut doc: Document = serde_json::from_value(json!({
        "file":"mock.velto","revision":10,"source":"",
        "project":{"id":"project","id_persisted":true,"title":"Mock","tempo":120.,
            "meter":[4,4],"bars":1,"sections":[],"tracks":[]}
    }))
    .unwrap();
    wrapper.open("fx", 7, true);
    wrapper.open("other", 8, true);
    let other = wrapper.views.get_mut("other").unwrap();
    other.dispatch("other", 10, Some(visible(360)), |_| Ok(1));
    let mut reply = accepted();
    reply["result"]["instance"] = json!("other");
    reply["result"]["generation"] = json!(8);
    other.acknowledge("other", 1, &reply);
    wrapper.poll = Some((2, 10, false));
    send(wrapper.views.get_mut("fx").unwrap(), 3, visible(20)).unwrap();
    let older = json!({"ok":true,"result":{"revision":10,"project_id":"project",
        "editors":{"fx":{"generation":7,"editor_open":false,"pending":false},
            "other":{"generation":8,"editor_open":true,"pending":false,
                "placement_pending":false,"placement_error":null}}}});
    wrapper.receive(2, &older, Some(&doc), &mut manager);
    assert!(wrapper.views["fx"].open);
    assert!(wrapper.views["other"].can_focus(10, Some(visible(360))));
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
