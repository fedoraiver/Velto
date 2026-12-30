//! Keep the engine snapshot unchanged while advancing individual input frames.
use super::*;
use crate::preview;

fn bodies(h: &Harness) -> Vec<Rect> {
    h.rectangles
        .iter()
        .filter_map(|&(r, fill)| {
            (r.left() >= h.point(0., 0.).x
                && r.bottom() <= h.viewport.top() + 2. * h.middle_c() - 22. + 0.1
                && (r.height() - (h.theme.piano_row - h.theme.canvas.note_gap)).abs() < 0.1
                && fill != Color32::TRANSPARENT
                && fill != h.theme.feedback().gamma_multiply(0.14))
            .then_some(r)
        })
        .collect()
}

fn settled(h: &Harness, positions: &[Pos2]) {
    let notes = bodies(h);
    assert_eq!(notes.len(), positions.len(), "{notes:?}");
    for &pos in positions {
        assert!(
            notes.iter().any(|r| r.contains(pos)),
            "{pos:?} in {notes:?}"
        );
    }
    for shape in &h.shapes {
        match &shape.shape {
            Shape::Rect(r) => {
                assert_ne!(r.fill, h.theme.feedback().gamma_multiply(0.14));
                assert_ne!(r.stroke, Stroke::new(2.5, h.theme.bg));
            }
            Shape::LineSegment { stroke, .. } => {
                assert_ne!(stroke.color, h.theme.feedback().gamma_multiply(0.6));
            }
            _ => (),
        }
    }
    assert!(!h.labels.iter().any(|(text, _)| {
        text.starts_with("Start beat ") || text.contains('…') || text.ends_with(" ×")
    }));
}

fn pending(h: &Harness) -> Option<std::sync::Arc<Clip>> {
    let (_, clip) = selected(&h.doc, &h.status).unwrap();
    Canvas::pending_notes(&h.ctx, &h.doc, clip)
}

fn ghost_at(h: &Harness, pos: Pos2) {
    assert!(
        h.rectangles.iter().any(|(r, fill)| {
            r.contains(pos) && *fill == h.theme.feedback().gamma_multiply(0.14)
        })
    );
}

#[test]
fn move_uses_the_release_point_for_paint_hover_and_pre_panel_shortcuts_until_sync() {
    for detached in [false, true] {
        let mut h = Harness::in_window(true, detached);
        h.theme.interface_animations = !detached;
        h.canvas.gestures.note_drag.show_guides = true;
        let y = h.middle_c();
        let a = h.point(0.2, y);
        let original = h.point(1.2, y);
        let last = h.point(2.2, y);
        let to = h.point(3.2, y - h.theme.piano_row);
        let before = note_paint(&h, original);
        assert_eq!(h.button(original, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(last)]), None);
        ghost_at(&h, last);
        let cmd = h.button(to, false).unwrap();
        assert_eq!(
            cmd,
            json!({"op":"edit_note","action":"update","track":"keys","clip":"a",
            "revision":3,"note_id":"note-1","start":3.0,"midi":61})
        );
        settled(&h, &[a, to]);
        assert_eq!(note_paint(&h, to), before);
        let ticket = preview::dispatch(&h.ctx, Some(&cmd)).unwrap();
        for frame in 0..12 {
            if frame == 2 {
                preview::reply(&h.ctx, ticket + 1, &json!({"ok":false}));
            }
            if frame == 5 {
                preview::reply(
                    &h.ctx,
                    ticket,
                    &json!({"ok":true,"result":{"changed":true,"revision":4}}),
                );
            }
            let pos = if frame % 2 == 0 { original } else { to };
            assert_eq!(h.frame(vec![Event::PointerMoved(pos)]), None);
            settled(&h, &[a, to]);
            assert_eq!(note_paint(&h, to), before);
            assert_eq!(pending(&h).unwrap().notes[1].start, 3.);
            assert_eq!(selected(&h.doc, &h.status).unwrap().1.notes[1].start, 1.);
            assert_eq!(h.canvas.selected_note(&h.doc, &h.status), None);
            let expected = if pos == to {
                json!(["note-1"])
            } else {
                json!([])
            };
            assert_eq!(h.canvas.context(&h.doc, &h.status)["note_ids"], expected);
        }
        // The shortcut pass runs before Canvas::piano and uses the current pointer.
        for pos in [original, to] {
            let mut input = RawInput {
                screen_rect: Some(h.viewport),
                events: vec![Event::PointerMoved(pos)],
                ..Default::default()
            };
            if detached {
                input.viewport_id = Panel::Piano.viewport();
                input
                    .viewports
                    .insert(input.viewport_id, Default::default());
            }
            let mut output = h.ctx.run_ui(input, |ui| {
                h.canvas
                    .prepare_piano_hover(ui.ctx(), &h.doc, &h.status, true);
                let target = h.canvas.delete_notes(&h.doc, &h.status);
                assert_eq!(
                    target.map(|cmd| cmd["note_id"].clone()),
                    (pos == to).then(|| json!("note-1"))
                );
                assert_eq!(
                    h.canvas.piano(
                        ui,
                        &h.doc,
                        &h.status,
                        false,
                        &mut h.theme,
                        0.25,
                        &Hints::default()
                    ),
                    None
                );
            });
            output.textures_delta.clear();
        }
        let note = &mut h.doc.project.as_mut().unwrap().tracks[0].clips[0].notes[1];
        note.start = 3.;
        note.midi = 61;
        h.doc.revision += 1;
        preview::document(&h.ctx, h.doc.revision);
        assert_eq!(h.frame(vec![]), None);
        settled(&h, &[a, to]);
        assert!(pending(&h).is_none());
        assert_eq!(note_paint(&h, to), before);
    }
}

#[test]
fn marquee_commits_highlights_immediately_and_group_drop_clamps_as_one_edit() {
    let mut h = Harness::new(true);
    let y = h.middle_c();
    let a = h.point(0.2, y);
    let b = h.point(1.2, y);
    let end = h.point(2.1, y + 20.);
    assert_eq!(h.button(h.point(0.1, y - 20.), true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(end)]), None);
    ghost_at(&h, b);
    assert_eq!(h.button(end, false), None);
    settled(&h, &[a, b]);
    let focus = (h.theme.feedback(), Stroke::new(1., h.theme.text));
    for pos in [a, b] {
        assert_eq!(note_paint(&h, pos), focus);
    }
    assert!(preview::dispatch(&h.ctx, None).is_none());
    let to = h.point(3.7, y);
    let targets = [h.point(2.2, y), h.point(3.2, y)];
    assert_eq!(h.button(a, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    for pos in targets {
        ghost_at(&h, pos);
    }
    let cmd = h.button(to, false).unwrap();
    assert_eq!(cmd["start"], 2.);
    assert_eq!(cmd["note_ids"], json!(["note-0", "note-1"]));
    let ticket = preview::dispatch(&h.ctx, Some(&cmd)).unwrap();
    for frame in 0..=12 {
        if frame > 0 {
            assert_eq!(h.frame(vec![Event::PointerMoved(b)]), None);
        }
        settled(&h, &targets);
        for pos in targets {
            assert_eq!(note_paint(&h, pos), focus);
        }
        assert_eq!(
            h.canvas.context(&h.doc, &h.status)["note_ids"],
            cmd["note_ids"]
        );
    }
    preview::reply(&h.ctx, ticket, &json!({"ok":false}));
    assert_eq!(h.frame(vec![]), None);
    settled(&h, &[a, b]);
    assert_eq!(note_paint(&h, a), focus);
    assert!(pending(&h).is_none());
}

#[test]
fn folded_copy_keeps_originals_and_waits_for_new_ids_after_one_transaction() {
    let mut h = Harness::new(true);
    h.canvas.piano_scale = serde_json::from_value(json!({"outside":"fold"})).unwrap();
    h.doc.project.as_mut().unwrap().tracks[0].clips[0].notes[1].midi = 64;
    h.canvas.fit();
    h.canvas.select_all(&h.doc, &h.status);
    assert_eq!(h.frame(vec![]), None);
    let originals = bodies(&h);
    let a = originals[0].center();
    let b = originals[1].center();
    let shift = vec2(h.point(1., 0.).x - h.point(0., 0.).x, -h.theme.piano_row);
    let to = a + shift;
    assert_eq!(h.button(a, true), None);
    assert_eq!(
        h.frame(vec![
            Event::ModifiersChanged(Modifiers::CTRL),
            Event::PointerMoved(to)
        ]),
        None
    );
    ghost_at(&h, to);
    ghost_at(&h, b + shift);
    let cmd = h
        .frame(vec![
            Event::ModifiersChanged(Modifiers::CTRL),
            Event::PointerButton {
                pos: to,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::CTRL,
            },
        ])
        .unwrap();
    assert_eq!(cmd["op"], "transaction");
    assert_eq!(cmd["revision"], 3);
    assert_eq!(cmd["edits"].as_array().unwrap().len(), 2);
    for edit in cmd["edits"].as_array().unwrap() {
        assert_eq!(edit["action"], "duplicate");
    }
    let ticket = preview::dispatch(&h.ctx, Some(&cmd)).unwrap();
    let positions = [a, b, to, b + shift];
    let mut sync = pending(&h).unwrap().notes.clone();
    assert_eq!([sync[2].midi, sync[3].midi], [62, 65]);
    assert!(
        sync[2..]
            .iter()
            .all(|n| n.id.is_empty() && n.source_id.is_empty())
    );
    for frame in 0..=12 {
        if frame > 0 {
            assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
            assert!(h.canvas.mouse["note_id"].is_null());
        }
        settled(&h, &positions);
        assert_eq!(
            h.canvas.context(&h.doc, &h.status)["note_ids"],
            json!(["note-0", "note-1"])
        );
    }
    h.canvas.clear_note_selection();
    assert_eq!(h.button(to, true), None);
    assert_eq!(h.button(to, false), None);
    assert!(h.canvas.delete_notes(&h.doc, &h.status).is_none());
    sync[2].id = "copy-0".into();
    sync[3].id = "copy-1".into();
    h.doc.project.as_mut().unwrap().tracks[0].clips[0].notes = sync;
    h.doc.revision += 1;
    preview::document(&h.ctx, h.doc.revision);
    preview::reply(&h.ctx, ticket, &json!({"ok":false}));
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    settled(&h, &positions);
    assert_eq!(
        h.canvas.delete_notes(&h.doc, &h.status).unwrap()["note_id"],
        "copy-0"
    );
}

#[test]
fn draw_and_resize_use_the_same_snapped_span_for_paint_and_hit_testing() {
    for draw in [false, true] {
        let mut h = Harness::new(true);
        let y = h.middle_c();
        let a = h.point(0.2, y);
        let b = h.point(1.2, y);
        let start = if draw {
            h.canvas.tool = Tool::Draw;
            h.point(2.1, y)
        } else {
            h.point(2., y) - vec2(4., 0.)
        };
        let to = h.point(2.96, y);
        let inside = h.point(2.8, y);
        let mut positions = vec![a, b];
        if draw {
            positions.push(inside);
        }
        assert_eq!(h.button(start, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        ghost_at(&h, inside);
        let cmd = h.button(to, false).unwrap();
        assert_eq!(cmd["action"], if draw { "add" } else { "update" });
        assert_eq!(cmd["length"], if draw { 1. } else { 2. });
        let ticket = preview::dispatch(&h.ctx, Some(&cmd)).unwrap();
        for frame in 0..=12 {
            if frame > 0 {
                assert_eq!(h.frame(vec![Event::PointerMoved(inside)]), None);
                let target = h.canvas.delete_notes(&h.doc, &h.status);
                assert_eq!(
                    target.map(|c| c["note_id"].clone()),
                    (!draw).then(|| json!("note-1"))
                );
            }
            settled(&h, &positions);
            let last = *bodies(&h).last().unwrap();
            assert!(last.contains(inside));
            assert!((last.right() - h.point(3., y).x + 0.8).abs() < 0.1);
        }
        if draw {
            assert_eq!(h.button(inside, true), None);
            assert_eq!(h.button(inside, false), None);
        }
        preview::reply(
            &h.ctx,
            ticket,
            &json!({"ok":true,"result":{"changed":false,"revision":3}}),
        );
        assert_eq!(h.frame(vec![]), None);
        settled(&h, &[a, b]);
        assert!(!bodies(&h).iter().any(|r| r.contains(inside)));
        assert!(pending(&h).is_none());
    }
}

fn tips(h: &Harness) -> Vec<Pos2> {
    h.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Circle(c)
                if c.center.x >= h.point(0., 0.).x && c.center.y >= h.viewport.bottom() - 118. =>
            {
                Some(c.center)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn velocity_marquee_and_group_clamp_leave_only_the_committed_stems() {
    let mut h = Harness::new(true);
    h.theme.canvas.velocity_height = Some(110.);
    h.doc.project.as_mut().unwrap().tracks[0].clips[0].notes[0].start = 0.5;
    assert_eq!(h.frame(vec![]), None);
    let bottom = h.viewport.height() - 4.;
    let start = h.point(1.2, bottom - 95.);
    let end = h.point(0.25, bottom - 65.);
    let original = tips(&h);
    assert_eq!(original.len(), 2);
    let positions = bodies(&h).iter().map(Rect::center).collect::<Vec<_>>();
    assert_eq!(h.button(start, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(end)]), None);
    assert!(h.labels.iter().any(|(s, _)| s == "2 ×"));
    assert_eq!(h.button(end, false), None);
    settled(&h, &positions);
    assert_eq!(tips(&h), original);
    let to = h.point(0.5, bottom - 100.);
    assert_eq!(h.button(original[0], true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
    assert!(h.labels.iter().any(|(s, _)| s == "123"));
    let cmd = h.button(to, false).unwrap();
    assert_eq!(cmd["velocity"], 123);
    assert_eq!(cmd["note_ids"], json!(["note-0", "note-1"]));
    preview::dispatch(&h.ctx, Some(&cmd)).unwrap();
    for frame in 0..=12 {
        if frame > 0 {
            assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
            assert_eq!(h.canvas.mouse["note_id"], "note-0");
        }
        settled(&h, &positions);
        let tips = tips(&h);
        assert_eq!(tips.len(), 2);
        for (p, value) in tips.iter().zip([123., 127.]) {
            assert!((p.y - h.viewport.top() - bottom + value / 127. * 100.).abs() < 0.1);
        }
        assert!(!h.labels.iter().any(|(s, _)| s == "123"));
    }
    preview::offline(&h.ctx);
    assert_eq!(h.frame(vec![]), None);
    assert_eq!(tips(&h), original);
    assert!(pending(&h).is_none());
}

#[test]
fn cancelled_unsent_or_stale_drags_cannot_replace_another_snapshot() {
    let mut h = Harness::new(true);
    let a = h.point(0.2, h.middle_c());
    let b = h.point(1.2, h.middle_c());
    let to = h.point(2.2, h.middle_c());
    for cancel in 0..3 {
        assert_eq!(h.button(b, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        ghost_at(&h, to);
        match cancel {
            0 => assert_eq!(h.frame(vec![Event::PointerGone]), None),
            1 => h.doc.revision += 1,
            _ => h.doc.project.as_mut().unwrap().tracks[0].clips[0].uid = "replacement".into(),
        }
        assert_eq!(h.button(to, false), None);
        assert!(preview::dispatch(&h.ctx, None).is_none());
        settled(&h, &[a, b]);
    }
    let _unsent = h.drag(b, to);
    settled(&h, &[a, to]);
    assert!(preview::dispatch(&h.ctx, None).is_none());
    assert_eq!(h.frame(vec![]), None);
    settled(&h, &[a, b]);
    for invalid in 0..4 {
        let cmd = h.drag(b, to);
        preview::dispatch(&h.ctx, Some(&cmd)).unwrap();
        settled(&h, &[a, to]);
        match invalid {
            0 => h.doc.revision += 1,
            1 => {
                h.doc.project.as_mut().unwrap().tracks[0].clips[0].notes[1].id = "new-event".into()
            }
            2 => h.doc.error = Some("Invalid source".into()),
            _ => h.doc.project.as_mut().unwrap().id = "different-project".into(),
        }
        assert_eq!(h.frame(vec![]), None);
        settled(&h, &[a, b]);
        assert!(pending(&h).is_none());
        h.doc.error = None;
    }
}
