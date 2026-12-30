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
fn explicit_empty_undo_shortcuts_repeat_at_the_origin_without_writes() {
    use crate::{Action, arrangement::tests::document, remote::Event as Reply};

    let (doc, mut state) = document();
    state.can_undo = true;
    state.undo_id = Some(doc.revision);
    let mut s = Studio {
        doc: Some(Box::new(doc)),
        state,
        ..Default::default()
    };
    s.saved = Some(s.desktop.clone());
    let ctx = Context::default();
    let pointer = pos2(110., 90.);
    let origin = Origin {
        viewport: ViewportId::ROOT,
        pointer: Some(pointer),
    };
    let press = |s: &mut Studio| {
        let doc = s.doc.take().unwrap();
        let mut request = None;
        let mut events = vec![Event::PointerMoved(pointer)];
        events.extend([true, false].map(|pressed| Event::Key {
            key: Key::Z,
            physical_key: Some(Key::Z),
            pressed,
            repeat: false,
            modifiers: Modifiers::CTRL,
        }));
        let mut out = ctx.run_ui(
            RawInput {
                focused: true,
                events,
                ..Default::default()
            },
            |ui| {
                s.views.clear();
                if let Some(action) = s.shortcut(ui.ctx(), &doc, Panel::Arrangement, "main") {
                    assert_eq!(action, Action::Undo);
                    request = s.execute(action, &doc, ui.ctx());
                }
            },
        );
        out.textures_delta.clear();
        s.doc = Some(doc);
        request
    };
    assert_eq!(press(&mut s), Some(json!({"op":"undo","revision":3})));
    s.grid_history.sent();
    assert_eq!(press(&mut s), None);
    assert!(s.notifications.history.is_empty());
    let mut doc = s.doc.clone().unwrap();
    doc.revision = 4;
    let state = Status {
        can_redo: true,
        redo_id: Some(3),
        can_undo: false,
        undo_id: None,
        ..s.state.clone()
    };
    let reply = json!({"ok":true,"result":{"history":{
        "id":3,"redo":false,"edit":{"operation":"set_tempo"}
    }}});
    s.receive_events([
        Reply::Response("undo".into(), reply, Some(origin), None),
        Reply::Snapshot(Instant::now(), Some(doc), Box::new(state), None),
    ]);
    s.notifications
        .advance(origin, true, Instant::now(), DEFAULT);
    assert_eq!(s.notifications.history[0].text, "Undid · Set tempo");

    let empty = "No history available.";
    for count in [2, 3] {
        assert_eq!(press(&mut s), None);
        assert!(s.error && s.notice == empty);
        assert!(s.extensions.pending.is_none());
        assert!(!s.can_save() && s.in_flight.is_none());
        assert_eq!(s.doc.as_ref().unwrap().revision, 4);
        assert_eq!(s.state.redo_id, Some(3));
        let n = &mut s.notifications;
        assert_eq!(n.history.len(), count);
        assert!(n.history[0].warning && n.history[0].text == empty);
        assert_eq!(n.pending.len(), 1);
        assert_eq!(n.pending[0].0, Some(origin));
        n.advance(origin, true, Instant::now(), DEFAULT);
        assert_eq!(n.visible[&origin.viewport].message.text, empty);
    }
    let duplicate = json!({"ok":false,"error":empty,"revision":4});
    for source in [Some(origin), None] {
        assert!(s.history_response("undo", &duplicate, source));
    }
    assert_eq!(s.notifications.history.len(), 3);
    assert!(s.notifications.pending.is_empty());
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
        (-2., 0.),
        (0., 0.),
        (0.04, 0.),
        (0.05, 0.1),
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
fn zero_duration_can_be_set_in_preferences_and_reopened() {
    let mut s = Studio::default();
    s.settings.open = true;
    s.saved = Some(s.desktop.clone());
    let ctx = Context::default();
    let mut frame = |events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1024., 768.))),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let request = s.settings.draw(
                ui.ctx(),
                &mut s.desktop,
                &mut s.extensions,
                &s.state,
                None,
                true,
            );
            assert!(request.is_none());
        });
        output.textures_delta.clear();
        output
    };
    for _ in 0..4 {
        frame(vec![]);
    }
    let output = frame(vec![]);
    let label = |value: &str| {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            Shape::Text(text) if text.galley.text() == value => {
                Some(text.pos + text.galley.rect.center().to_vec2())
            }
            _ => None,
        })
    };
    assert!(label("Set to 0 to hide message bubbles.").is_some());
    let start = label("0.5").unwrap();
    let end = start - vec2(30., 0.);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(vec![Event::PointerMoved(start), button(start, true)]);
    frame(vec![Event::PointerMoved(end)]);
    frame(vec![button(end, false)]);
    assert_eq!(s.desktop.notification_seconds, 0.);
    assert!(s.can_save());
    let wire = serde_json::to_value(&s.desktop).unwrap();
    assert_eq!(wire["notification_seconds"], 0.);
    assert_eq!(Desktop::load(wire).unwrap().notification_seconds, 0.);
}

#[test]
fn zero_duration_clears_every_window_without_a_flash_or_repaint() {
    let root = Origin::default();
    let detached = Origin {
        viewport: Panel::Piano.viewport(),
        pointer: None,
    };
    for first in [root, detached] {
        let mut n = Notifications::default();
        let now = Instant::now();
        for window in [detached, root] {
            n.post("Visible", false, Some(window));
            n.advance(window, true, now, DEFAULT);
        }
        assert_eq!(n.visible.len(), 2);
        n.post("Pending main", false, Some(root));
        n.post("Pending detached", true, Some(detached));

        let ctx = Context::default();
        let mut input = RawInput {
            viewport_id: first.viewport,
            focused: true,
            ..Default::default()
        };
        input.viewports.entry(first.viewport).or_default();
        // Let egui finish its startup repaints before measuring the disabled frame.
        for _ in 0..3 {
            ctx.run_ui(input.clone(), |_| {})
                .drop_without_applying_deltas();
        }
        let mut output = ctx.run_ui(input, |ui| {
            let here = Origin::capture(ui.ctx());
            assert_eq!(here.viewport, first.viewport);
            assert!(!ui.ctx().has_requested_repaint());
            n.paint(ui.ctx(), here, &theme::Theme::default(), 0., 24.);
            assert!(!ui.ctx().has_requested_repaint());
        });
        output.textures_delta.clear();
        assert!(output.shapes.is_empty());
        assert!(n.visible.is_empty() && n.pending.is_empty());
        assert_eq!(n.history.len(), 4);

        // A reply can arrive after painting and before the setting changes back.
        n.post("While disabled", true, Some(first));
        assert!(n.pending.is_empty());
        for window in [detached, root] {
            n.advance(window, true, now, DEFAULT);
        }
        assert!(n.visible.is_empty());
        assert_eq!(n.history[0].text, "While disabled");
        n.post("New", false, Some(first));
        n.advance(first, true, now, DEFAULT);
        assert_eq!(n.visible[&first.viewport].message.text, "New");
    }
}

#[test]
fn zero_duration_keeps_diagnostics_and_deduplicates_only_the_current_batch() {
    let mut n = Notifications::default();
    let now = Instant::now();
    let error = "Settings write failed".to_owned();
    n.advance(Origin::default(), true, now, Duration::ZERO);
    n.post(&error, true, None);
    n.diagnostic(Diagnostic::Settings, Some(&error));
    assert_eq!(n.history.len(), 1);
    assert!(n.history[0].warning);
    assert_eq!(n.current[&Diagnostic::Settings], error);
    n.advance(Origin::default(), true, now, Duration::ZERO);
    n.diagnostic(Diagnostic::Settings, None);
    n.diagnostic(Diagnostic::Settings, Some(&error));
    assert_eq!(n.history.len(), 2);
    assert!(n.pending.is_empty() && n.visible.is_empty());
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
fn ui_path_export_and_recovery_use_friendly_history_and_bubbles_but_raw_identity() {
    use crate::remote::Event as Reply;
    let mut studio = Studio::default();
    let raw = r"\\?\UNC\studio\exports\mix.wav";
    let normal = r"\\studio\exports\mix.wav";
    let displayed = if cfg!(windows) { normal } else { raw };
    let mut state = Status {
        export: Some(velto_protocol::ExportStatus {
            path: raw.into(),
            frames: 1,
            written: 1,
            done: true,
            error: None,
        }),
        ..Default::default()
    };
    let n = &mut studio.notifications;
    n.export(&state, false);
    n.export(&state, false);
    assert_eq!(n.history.len(), 1);
    assert_eq!(n.history[0].text, format!("Exported  ·  {displayed}"));
    assert_eq!(n.last_export.as_ref().unwrap().0, raw);
    let origin = Origin {
        viewport: ViewportId::ROOT,
        pointer: None,
    };
    n.advance(origin, true, Instant::now(), DEFAULT);
    assert_eq!(n.visible[&origin.viewport].message.text, n.history[0].text);
    state.export.as_mut().unwrap().path = normal.into();
    n.export(&state, false);
    assert_eq!(n.history.len(), 2);
    n.advance(origin, true, Instant::now(), DEFAULT);

    let recovered = r"\\?\C:\Projects\Recovered.veltopack";
    let expected = if cfg!(windows) {
        r"C:\Projects\Recovered.veltopack"
    } else {
        recovered
    };
    studio.receive_events([Reply::Response(
        "recover_backup".into(),
        json!({"ok":true,"result":{"path":recovered}}),
        Some(origin),
        None,
    )]);
    assert_eq!(studio.notice, format!("Recovered copy saved  {expected}"));
    let n = &mut studio.notifications;
    n.advance(origin, true, Instant::now(), DEFAULT);
    assert_eq!(n.history[0].text, studio.notice);
    assert_eq!(n.visible[&origin.viewport].message.text, studio.notice);
    let literal = r"Unknown command: \\?\C:\not-a-path";
    n.post(literal, true, None);
    assert_eq!(n.history[0].text, literal);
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
