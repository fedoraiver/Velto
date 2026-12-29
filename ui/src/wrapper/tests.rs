use super::*;

fn area(x: i32) -> EditorSurface {
    EditorSurface {
        x,
        y: 8,
        width: 320,
        height: 240,
        visible: true,
        scale: 1.0,
    }
}

#[test]
fn coalesced_positions_are_scoped_to_the_revision_and_worker() {
    let mut v = View {
        open: true,
        mode: Mode::Native,
        generation: 7,
        ..Default::default()
    };
    let first = v.desired(10, Some(area(1))).unwrap();
    v.pending = Some((3, first));
    assert!(v.desired(10, Some(area(8))).is_none());
    let ok = ack(10, true);
    v.acknowledge("fx", 2, &ok);
    assert!(v.pending.is_some());
    v.acknowledge("fx", 3, &ok);
    assert!(v.desired(10, Some(area(1))).is_none());
    assert!(v.desired(11, Some(area(1))).is_some());
    assert_eq!(v.desired(10, Some(area(9))).unwrap().surface, Some(area(9)));
    assert!(!v.desired(10, None).unwrap().surface.unwrap().visible);
}

#[test]
fn native_failure_falls_back_without_reopening_or_repeating_a_rejection() {
    let mut v = View {
        open: true,
        mode: Mode::Native,
        generation: 7,
        ..Default::default()
    };
    let first = v.desired(10, Some(area(1))).unwrap();
    v.pending = Some((3, first));
    v.acknowledge(
        "fx",
        3,
        &json!({"ok":false,"code":"unsupported","error":"standalone"}),
    );
    assert_eq!(v.mode, Mode::External);
    assert_eq!(v.failure.as_deref(), Some("standalone"));
    assert!(v.desired(10, Some(area(3))).is_none());
    v.open = false;
    assert!(v.desired(11, None).is_none());
}

fn ack(revision: u64, pending: bool) -> Value {
    json!({"ok":true,"result":{"instance":"fx","revision":revision,"generation":7,"pending":pending}})
}

fn status(pending: bool) -> Value {
    json!({"generation":7,"editor_open":true,"pending":false,
        "placement_pending":pending,"placement_error":null})
}

fn opened() -> Wrapper {
    let mut wrappers = Wrapper::default();
    wrappers.open("fx", 7, true);
    wrappers.views.get_mut("fx").unwrap().title = "Echo · Keys".into();
    wrappers.open("fx", 7, true);
    wrappers.open("other", 8, false);
    wrappers
}

fn send(view: &mut View, ticket: u64, surface: Option<EditorSurface>) -> Option<Value> {
    let mut cmd = None;
    view.dispatch("fx", 10, surface, |request| {
        cmd = Some(request);
        Ok(ticket)
    });
    cmd
}

#[test]
fn close_survives_queue_conflict_and_save_errors_until_the_matching_commit() {
    let mut wrappers = opened();
    let mut manager = plugins::Manager::default();
    wrappers.frames.close("fx");
    wrappers.dismiss("fx", 10, Operation::Close);
    let v = wrappers.views.get_mut("fx").unwrap();
    v.dispatch("fx", 10, None, |_| Err("Queue full".into()));
    assert!(v.open && !v.dismissing());
    assert_eq!(v.request_error.as_deref(), Some("Queue full"));
    for (ticket, reply) in [
        (
            2,
            json!({"ok":false,"code":"conflict","error":"Revision changed"}),
        ),
        (3, json!({"ok":false,"error":"Auto-save failed"})),
        (
            4,
            json!({"ok":true,"result":{"revision":10,"instance":"fx","generation":8,"pending":false}}),
        ),
        (5, ack(12, false)),
    ] {
        wrappers.dismiss("fx", 10, Operation::Close);
        let v = wrappers.views.get_mut("fx").unwrap();
        assert_eq!(
            send(v, ticket, None).unwrap(),
            json!({"op":"control_plugin_editor",
            "instance":"fx","generation":7,"revision":10,"action":"close"})
        );
        assert!(send(v, 99, None).is_none());
        wrappers.receive(ticket, &reply, None, &mut manager);
        let v = &wrappers.views["fx"];
        assert!(v.open && !v.dismissing() && v.request_error.is_some());
        assert_eq!(v.title, "Echo · Keys");
    }
    wrappers.dismiss("fx", 10, Operation::Close);
    assert!(send(wrappers.views.get_mut("fx").unwrap(), 6, None).is_some());
    wrappers.receive(5, &ack(10, false), None, &mut manager);
    assert!(wrappers.views["fx"].dismissing());
    wrappers.receive(6, &ack(11, false), None, &mut manager);
    assert!(!wrappers.views.contains_key("fx"));
    assert!(wrappers.views.contains_key("other"));
}

#[test]
fn deferred_close_waits_for_the_original_generation_to_close() {
    let mut wrappers = opened();
    wrappers.dismiss("fx", 10, Operation::Close);
    let v = wrappers.views.get_mut("fx").unwrap();
    assert!(send(v, 1, None).is_some());
    assert!(!v.complete("fx", 1, &ack(10, true)));
    assert!(!v.observe(&json!({"generation":8,"editor_open":false,"pending":false})));
    assert!(!v.observe(&json!({"generation":7,"editor_open":false,"pending":true})));
    assert!(v.dismissing());
    assert!(v.observe(&json!({"generation":7,"editor_open":false,"pending":false})));
}

#[test]
fn workspace_detach_waits_for_the_worker_and_recovers_on_failure() {
    let mut wrappers = opened();
    wrappers.dismiss("other", 10, Operation::Detach);
    assert!(!wrappers.views.contains_key("other"));
    wrappers.dismiss("fx", 10, Operation::Detach);
    let v = wrappers.views.get_mut("fx").unwrap();
    assert_eq!(
        send(v, 1, None).unwrap(),
        json!({"op":"place_plugin_editor",
        "instance":"fx","generation":7,"revision":10,"surface":null})
    );
    assert!(!v.complete("fx", 1, &json!({"ok":false,"code":"conflict"})));
    assert!(v.open && !v.dismissing());
    v.begin(Operation::Detach, 10);
    assert!(send(v, 2, None).is_some());
    assert!(!v.complete("fx", 2, &ack(10, true)));
    assert!(!v.observe(&status(true)));
    assert!(send(v, 3, Some(area(1))).is_none());
    let mut failed = status(false);
    failed["placement_error"] = json!("Detach failed");
    assert!(!v.observe(&failed));
    assert_eq!(v.request_error.as_deref(), Some("Detach failed"));
    assert!(v.open && !v.dismissing());
    assert!(v.desired(10, Some(area(1))).is_some());
    v.begin(Operation::Detach, 10);
    assert!(send(v, 4, None).is_some());
    assert!(!v.complete("fx", 4, &ack(10, true)));
    assert!(v.observe(&status(false)));
    wrappers.clear();
    assert!(wrappers.views.is_empty());
}

#[test]
fn stale_detach_poll_and_revision_change_cannot_forget_the_editor() {
    let mut wrappers = opened();
    wrappers.dismiss("fx", 10, Operation::Detach);
    wrappers.poll = Some((1, 10, false));
    assert!(send(wrappers.views.get_mut("fx").unwrap(), 2, None).is_some());
    wrappers.receive(2, &ack(10, true), None, &mut plugins::Manager::default());
    assert!(wrappers.poll.is_none());
    let v = wrappers.views.get_mut("fx").unwrap();
    assert!(v.dismissing());
    v.dispatch("fx", 11, Some(area(1)), |cmd| {
        assert_eq!(cmd["revision"], 11);
        assert_eq!(cmd["surface"]["visible"], true);
        Ok(3)
    });
    assert!(v.open && !v.dismissing() && v.pending.is_some());
}

#[test]
fn focus_waits_for_a_visible_confirmed_surface_and_keeps_the_original_title() {
    let mut wrappers = opened();
    let v = wrappers.views.get_mut("fx").unwrap();
    v.mode = Mode::Parameters;
    let hidden = v.target(10, None);
    v.applied = Some(hidden);
    v.confirmed = true;
    wrappers.focus("fx", 7, 10);
    wrappers.focus("fx", 7, 10);
    let v = wrappers.views.get_mut("fx").unwrap();
    assert_eq!(v.mode, Mode::Native);
    assert_eq!(v.title, "Echo · Keys");
    assert!(send(v, 1, None).is_none());
    assert!(send(v, 2, hidden.surface).is_none());
    let visible = Some(area(1));
    assert_eq!(send(v, 3, visible).unwrap()["surface"]["visible"], true);
    assert!(send(v, 4, visible).is_none());
    v.acknowledge("fx", 3, &ack(10, true));
    assert!(send(v, 5, visible).is_none());
    v.observe(&status(true));
    assert!(send(v, 6, visible).is_none());
    v.observe(&status(false));
    // A popup can cover the target again between the reply and this frame.
    assert_eq!(send(v, 7, None).unwrap()["surface"]["visible"], false);
    v.acknowledge("fx", 7, &ack(10, true));
    assert_eq!(send(v, 8, visible).unwrap()["surface"]["visible"], true);
    v.acknowledge("fx", 8, &ack(10, true));
    v.observe(&status(false));
    assert_eq!(
        send(v, 9, visible).unwrap(),
        json!({"op":"control_plugin_editor",
        "revision":10,"generation":7,"instance":"fx","action":"focus"})
    );
    assert!(send(v, 10, visible).is_none());
    assert!(!v.complete("fx", 9, &ack(10, false)));
    assert!(send(v, 11, visible).is_none());
}

#[test]
fn wrapper_zoom_defers_focus_until_the_separate_window_is_ready() {
    let mut wrappers = opened();
    wrappers.focus("fx", 7, 10);
    let v = wrappers.views.get_mut("fx").unwrap();
    assert!(!v.check_zoom(1.0));
    assert!(v.check_zoom(1.25));
    assert_eq!(v.mode, Mode::External);
    v.failure = Some("Unable to restore editor".into());
    assert!(!v.check_zoom(1.25));
    assert_eq!(v.failure.as_deref(), Some("Unable to restore editor"));
    v.failure = None;
    let detach = send(v, 1, None).unwrap();
    assert_eq!(detach["op"], "place_plugin_editor");
    assert!(detach["surface"].is_null());
    v.acknowledge("fx", 1, &ack(10, true));
    v.observe(&status(true));
    assert!(send(v, 2, None).is_none());
    v.observe(&status(false));
    assert_eq!(send(v, 3, None).unwrap()["action"], "focus");
    v.set_mode(Mode::Parameters);
    assert!(!v.check_zoom(0.75));
    assert_eq!(v.mode, Mode::Parameters);
}

#[test]
fn reactivation_selects_the_original_docked_tab() {
    let mut wrappers = opened();
    let mut layout: frame::Layout = serde_json::from_value(json!({"windows":{
        "fx":{"dock":"bottom"}, "other":{"dock":"bottom"}
    }}))
    .unwrap();
    let ctx = Context::default();
    for expected in ["other", "fx"] {
        if expected == "fx" {
            wrappers.focus("fx", 7, 10);
        }
        let mut selected = String::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            wrappers.frames.show(ui, &mut layout, false, |_, id, _| {
                id.clone_into(&mut selected);
            });
        });
        output.textures_delta.clear();
        assert_eq!(selected, expected);
    }
}

#[test]
fn parameter_zoom_is_local_to_one_wrapper_and_uses_the_base_style_each_pass() {
    let ctx = Context::default();
    for scale in [0.5, 1., 1.5, 2., 1.] {
        let mut output = ctx.run_ui(Default::default(), |ui| {
            let base = ui.style().clone();
            let dpi = ui.ctx().pixels_per_point();
            let text = egui::TextStyle::Body;
            ui.scope(|ui| {
                parameter_zoom(ui, scale);
                assert_eq!(
                    ui.style().text_styles[&text].size,
                    base.text_styles[&text].size * scale
                );
                assert_eq!(
                    ui.spacing().interact_size,
                    base.spacing.interact_size * scale
                );
                assert_eq!(ui.ctx().pixels_per_point(), dpi);
            });
            assert_eq!(ui.style().text_styles[&text], base.text_styles[&text]);
            assert_eq!(ui.spacing().interact_size, base.spacing.interact_size);
        });
        output.textures_delta.clear();
    }
}
