use super::*;
use crate::{Desktop, Panel};
use serde_json::json;

const DEFAULT: Duration = Duration::from_millis(500);

#[test]
fn confirmed_history_reaches_messages_and_origin_bubble_once() {
    let mut s = Studio::default();
    let origin = Origin {
        viewport: Panel::Piano.viewport(),
        pointer: None,
    };
    let mut response = json!({"ok":true,"result":{"history":{
        "id":5,"redo":false,"edit":{"operation":"split_note","targets":["track:keys","clip:lead"],
        "start":2.25,"end":4.5,"count":2,"credential":"private"},"actor":"private_actor"
    },"credential":"private"}});
    assert!(s.history_response("undo", &response, Some(origin)));
    let expected = "Undid · Split notes · Edits in batch 2 · Project beats [2.25, 4.5) · track:keys · clip:lead";
    assert_eq!(s.notice, expected);
    assert!(!s.error);
    let n = &mut s.notifications;
    assert_eq!(n.history.len(), 1);
    assert_eq!(n.history[0].text, expected);
    assert!(!n.history[0].warning);
    n.advance(origin, false, Instant::now(), DEFAULT);
    assert_eq!(n.visible[&origin.viewport].message.text, expected);
    assert!(n.pending.is_empty());
    response["result"]["history"]["redo"] = json!(true);
    s.settings.zh = true;
    assert!(s.history_response("redo", &response, None));
    assert!(s.notice.starts_with(&tr(true, "Redid")));
    assert!(s.notice.contains(&tr(true, "Split notes")));
    assert!(s.notice.contains("clip:lead"));
    assert!(!s.notice.contains("private"));
    assert_eq!(s.notifications.history.len(), 2);
    assert!(!s.history_response("undo", &response, None));
    assert!(!s.history_response(
        "redo",
        &json!({"ok":true,"result":{"status":{"track":"wrong"}}}),
        None
    ));
    assert_eq!(s.notifications.history.len(), 2);
}

#[test]
fn empty_history_is_quiet_until_progress_and_other_errors_still_surface() {
    let mut s = Studio::default();
    let mut empty =
        json!({"ok":false,"code":"invalid","error":"No history available.","revision":11});
    for _ in 0..32 {
        for op in ["undo", "redo", "execute_action"] {
            assert!(s.history_response(op, &empty, None));
        }
    }
    assert_eq!(s.notifications.history.len(), 1);
    assert_eq!(s.notifications.pending.len(), 1);
    let diagnostic = "Project changed. Read the latest source and revision, then merge your edits.";
    let failure = json!({"ok":false,"code":"conflict","error":diagnostic,"revision":11,
        "result":{"history":{"id":3,"redo":false,"edit":{"operation":"set_tempo","tempo":150.0}}}});
    assert!(s.history_response("undo", &failure, None));
    assert!(s.history_response("undo", &empty, None));
    assert!(s.error);
    assert_eq!(s.notice, diagnostic);
    assert_eq!(s.notifications.history.len(), 2);
    assert_eq!(s.notifications.history[0].text, diagnostic);
    assert!(s.notifications.history[0].warning);
    empty["revision"] = json!(12);
    assert!(s.history_response("undo", &empty, None));
    assert_eq!(s.notifications.history.len(), 3);
    s.history_success(true, "Grid spacing", None);
    assert!(!s.error);
    assert_eq!(s.notice, "Redid · Grid spacing");
    assert!(s.history_response("undo", &empty, None));
    assert_eq!(s.notifications.history.len(), 5);
}

#[test]
fn history_failure_retains_public_conflict_and_masks_managed_secrets() {
    let mut s = Studio::default();
    let tx = format!("tx_{}", "a".repeat(32));
    let actor = format!("actor_{}", "b".repeat(32));
    let secret = "f".repeat(64);
    let message = format!("Later transaction {tx} depends on track:a:gain. {actor} {secret}");
    let reply = json!({"ok":false,"code":"conflict","error":message});
    assert!(s.history_response("undo_change", &reply, None));
    assert!(s.notice.contains(&tx));
    assert!(s.notice.contains("track:a:gain"));
    assert!(!s.notice.contains(&actor));
    assert!(!s.notice.contains(&secret));
    assert_eq!(s.notifications.history[0].text, s.notice);
}

#[test]
fn selective_and_native_history_use_the_same_confirmed_receipt() {
    let mut s = Studio::default();
    let receipt = json!({"ok":true,"result":{"history":{
        "id":6, "redo":false, "edit":{"operation":"set_track","targets":["track:keys:gain"]}
    }}});
    for op in ["undo_change", "editor_history", "execute_action"] {
        assert!(s.history_response(op, &receipt, None));
        assert_eq!(s.notice, "Undid · Set track mix · track:keys:gain");
    }
    assert_eq!(s.notifications.history.len(), 3);
    assert_eq!(s.notifications.pending.len(), 3);
}

fn invalid_document() -> Document {
    Document {
        file: "first.velto".into(),
        revision: 1,
        project: None,
        source: String::new(),
        error: Some("Line 4: The time signature denominator must be 1, 2, 4, 8 or 16.".into()),
    }
}

#[test]
fn old_preferences_default_to_half_a_second_and_custom_duration_reopens() {
    assert_eq!(
        Desktop::default().notification_seconds,
        DEFAULT.as_secs_f32()
    );
    let mut studio = Studio::default();
    studio.desktop = Desktop::load(json!({"future": 7, "keys": []})).unwrap();
    assert_eq!(studio.desktop.notification_seconds, 0.5);
    studio.saved = Some(studio.desktop.clone());
    assert!(!studio.can_save());
    studio.desktop.notification_seconds = 1.5;
    assert!(studio.can_save());
    let wire = serde_json::to_value(&studio.desktop).unwrap();
    assert_eq!(wire["notification_seconds"], 1.5);
    assert_eq!(wire["future"], 7);
    assert_eq!(wire["keys"], json!([]));
    assert_eq!(Desktop::load(wire).unwrap().notification_seconds, 1.5);
    for (input, expected) in [
        (-2., 0.1),
        (0.1, 0.1),
        (0.32, 0.3),
        (2., 2.),
        (5., 5.),
        (30., 5.),
    ] {
        let d = Desktop::load(json!({"notification_seconds":input})).unwrap();
        assert_eq!(d.notification_seconds, expected);
    }
}

#[test]
fn project_diagnostics_survive_expiry_without_restarting_on_revisions_or_other_errors() {
    let mut studio = Studio::default();
    let mut doc = invalid_document();
    let root = Origin::default();
    let now = Instant::now();
    studio.observe_messages(&doc);
    studio.notifications.advance(root, true, now, DEFAULT);
    doc.revision += 1;
    studio.observe_messages(&doc);
    let n = &mut studio.notifications;
    n.advance(
        root,
        true,
        now + DEFAULT - Duration::from_millis(1),
        DEFAULT,
    );
    assert_eq!(
        n.visible[&root.viewport].message.text,
        doc.error.as_deref().unwrap()
    );
    n.advance(root, true, now + DEFAULT, DEFAULT);
    assert!(n.visible.is_empty());
    assert_eq!(n.history.len(), 1);
    studio.settings.backup_error = Some("Backup failed".into());
    studio.observe_messages(&doc);
    studio.settings.backup_error = None;
    studio.observe_messages(&doc);
    assert_eq!(studio.notifications.history.len(), 2);
    for _ in 0..HISTORY {
        studio.notifications.post("Template saved", false, None);
    }
    assert_eq!(studio.notifications.history.len(), HISTORY);
    assert_eq!(
        studio.notifications.current[&Diagnostic::Project],
        doc.error.as_deref().unwrap()
    );
    let error = doc.error.take();
    studio.observe_messages(&doc);
    assert!(studio.notifications.current.is_empty());
    doc.error = error;
    studio.observe_messages(&doc);
    assert!(studio.notifications.history[0].warning);
    doc.error = Some("Line 8: Invalid tempo".into());
    studio.observe_messages(&doc);
    assert_eq!(
        studio.notifications.history[0].text,
        "Line 8: Invalid tempo"
    );
    studio
        .notifications
        .advance(root, true, now + DEFAULT, DEFAULT);
    doc.file = "second.velto".into();
    studio.observe_messages(&doc);
    assert_eq!(studio.notifications.pending.len(), 1);
}

#[test]
fn replies_keep_the_trigger_viewport_across_focus_changes_and_expire_independently() {
    let mut n = Notifications::default();
    let now = Instant::now();
    let root = Origin::default();
    let detached = Origin {
        viewport: Panel::Source.viewport(),
        pointer: Some(pos2(85., 60.)),
    };
    let moved = Origin {
        pointer: Some(pos2(220., 180.)),
        ..detached
    };
    let custom = Duration::from_millis(1500);
    n.post("Invalid source", true, Some(detached));
    n.post("Template saved", false, Some(root));
    n.advance(moved, false, now, custom);
    n.advance(root, true, now, DEFAULT);
    assert_eq!(n.visible[&root.viewport].message.text, "Template saved");
    n.advance(moved, true, now + DEFAULT, custom);
    assert_eq!(n.visible.len(), 1);
    assert_eq!(n.visible[&detached.viewport].expires, now + custom);
    n.advance(moved, true, now + custom, custom);
    assert!(n.visible.is_empty());
    n.post("Invalid source", true, Some(detached));
    n.advance(root, true, now + custom, DEFAULT);
    assert_eq!(n.visible[&root.viewport].message.text, "Invalid source");
}

#[test]
fn unprompted_diagnostics_use_the_focused_window_even_without_a_pointer() {
    let mut n = Notifications::default();
    let child = Origin {
        viewport: Panel::Piano.viewport(),
        pointer: None,
    };
    let now = Instant::now();
    n.post("Invalid source", true, None);
    n.advance(child, true, now, DEFAULT);
    n.advance(Origin::default(), false, now, DEFAULT);
    assert_eq!(n.visible.len(), 1);
    let bounds = Rect::from_min_size(pos2(5., 5.), vec2(390., 250.));
    let rect = position(bounds, None, vec2(150., 35.));
    assert_eq!(rect.center_top(), bounds.center_top());
}

#[test]
fn bubble_follows_the_pointer_without_extending_lifetime_or_blocking_clicks() {
    let ctx = Context::default();
    let mut n = Notifications::default();
    let start = pos2(70., 40.);
    let click = pos2(90., 78.);
    let mut clicked = false;
    let mut expiry = None;
    let mut previous = None;
    n.post(
        "Template saved",
        false,
        Some(Origin {
            pointer: Some(start),
            ..Default::default()
        }),
    );
    for (step, event) in [
        Event::PointerMoved(start),
        Event::PointerMoved(click),
        Event::PointerButton {
            pos: click,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        },
        Event::PointerButton {
            pos: click,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        },
        Event::PointerGone,
    ]
    .into_iter()
    .enumerate()
    {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 250.))),
            events: vec![event],
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let rect = Rect::from_center_size(click, vec2(100., 28.));
            clicked |= ui.put(rect, Button::new("Target")).clicked();
            n.paint(
                ui.ctx(),
                Origin::capture(ui.ctx()),
                &theme::Theme::default(),
                5.,
                24.,
            );
        });
        out.textures_delta.clear();
        let expires = n.visible[&ViewportId::ROOT].expires;
        assert_eq!(*expiry.get_or_insert(expires), expires);
        let bubble = out.shapes.iter().find(|shape| {
            matches!(&shape.shape, Shape::Text(text) if text.galley.text() == "Template saved")
        }).unwrap().clip_rect;
        assert!(ctx.content_rect().contains_rect(bubble));
        if step == 0 {
            assert!(bubble.contains(click));
        } else if step == 4 {
            assert_eq!(bubble.center_top(), pos2(200., 5.));
        } else {
            assert!(!bubble.expand(23.).contains(click));
            if step == 1 {
                assert_ne!(previous, Some(bubble));
            }
        }
        previous = Some(bubble);
    }
    assert!(clicked);
}

#[test]
fn long_messages_flip_at_edges_and_clear_the_cursor_in_short_windows() {
    for size in [vec2(780., 540.), vec2(245., 86.), vec2(245., 168.)] {
        let bounds = Rect::from_min_size(Pos2::ZERO, size).shrink(5.);
        for p in [
            bounds.left_top(),
            bounds.right_top(),
            bounds.left_bottom(),
            bounds.right_bottom(),
            bounds.center(),
        ] {
            for gap in [24., 52.] {
                let area = available(bounds, Some(p), gap, 51.);
                let rect = position(area, Some(p), vec2(380., 90.));
                assert!(bounds.contains_rect(rect));
                assert!(rect.is_positive());
                assert!(!rect.expand(gap - 1.).contains(p));
                if p == bounds.right_bottom() {
                    assert!(rect.max.y <= p.y - gap || rect.max.x <= p.x - gap);
                }
            }
        }
    }
}

#[test]
fn progress_is_quiet_and_each_completion_is_reported_once() {
    let mut n = Notifications::default();
    let mut state = Status {
        export: Some(velto_protocol::ExportStatus {
            path: "example.wav".into(),
            frames: 200,
            written: 100,
            done: false,
            error: None,
        }),
        ..Default::default()
    };
    n.export(&state, false);
    assert!(n.history.is_empty());
    state.export.as_mut().unwrap().done = true;
    n.export(&state, false);
    n.export(&state, false);
    assert_eq!(n.history.len(), 1);
    assert!(!n.history[0].warning);
    state.export.as_mut().unwrap().error = Some("Write failed".into());
    n.export(&state, false);
    n.export(&state, false);
    assert_eq!(n.history.len(), 2);
    assert!(n.history[0].warning);
}
