//! Exercise the Arrangement surface and inspect its shapes without a session.
use super::*;
use crate::preview;

fn handle(h: &Harness) -> (f32, Color32) {
    h.shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Path(path) if path.points.len() == 5 && path.points[0].y == h.viewport.top() => {
                Some((path.points[3].x, path.fill))
            }
            _ => None,
        })
        .expect("Missing playhead handle")
}

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 0.001, "{actual} != {expected}");
}

#[test]
fn playhead_drag_captures_the_displayed_handle_and_seeks_once_on_release() {
    for detached in [false, true] {
        let mut h = Harness::in_window(false, detached);
        h.status.beat = 4.;
        h.status.looping = true;
        h.status.loop_start = 2.;
        h.status.loop_end = 9.;
        h.canvas.display_beat = Some(6.125);
        let highlight = Color32::from_rgb(234, 162, 49);
        h.theme.canvas.feedback = Some(highlight);
        if detached {
            h.doc
                .project
                .as_mut()
                .unwrap()
                .sections
                .push((1, "A".into()));
        }
        h.frame(vec![]);
        let a = h.point(3., 70.);
        let b = h.point(5., 133.);
        assert_eq!(h.button(a, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(b)]), None);
        assert_eq!(h.button(b, false), None);
        let before = h.canvas.selection_context(&h.doc, &h.status);
        assert_eq!(before["clip_uids"], json!(["test-clip"]));
        let start = h.point(6.125, 5.) + vec2(7., 0.);
        assert_eq!(h.frame(vec![Event::PointerMoved(start)]), None);
        assert_eq!(handle(&h).1, highlight);
        assert_eq!(h.cursor, CursorIcon::ResizeHorizontal);
        assert_eq!(h.button(start, true), None);
        h.canvas.display_beat = Some(7.);
        let mid = h.point(5.13, 80.);
        assert_eq!(h.frame(vec![Event::PointerMoved(mid)]), None);
        near(handle(&h).0, mid.x);
        assert_eq!(h.cursor, CursorIcon::ResizeHorizontal);
        assert!(h.rectangles.iter().any(|(r, fill)| {
            *fill == h.theme.accent.gamma_multiply(0.12)
                && (r.left() - h.point(2., 0.).x).abs() < 0.001
                && (r.right() - h.point(9., 0.).x).abs() < 0.001
        }));
        let end = h.point(11.17, 120.);
        let seek = h.button(end, false).unwrap();
        assert_eq!(seek["op"], "seek");
        near(seek["beat"].as_f64().unwrap() as f32, 11.17);
        near(handle(&h).0, end.x);
        let ticket = preview::dispatch(&h.ctx, Some(&seek)).unwrap();
        for _ in 0..3 {
            assert_eq!(h.frame(vec![]), None);
            near(handle(&h).0, end.x);
        }
        preview::reply(&h.ctx, ticket, &json!({"ok":false}));
        assert_eq!(h.frame(vec![]), None);
        near(handle(&h).0, h.point(7., 0.).x);
        let after = h.canvas.selection_context(&h.doc, &h.status);
        for field in ["range", "tracks", "clip_uids", "note_ids"] {
            assert_eq!(before[field], after[field]);
        }
    }
}

#[test]
fn playhead_drag_from_zero_beats_the_divider_and_clamps_to_both_ends() {
    for (beat, destination, expected) in [(0., 18., 16.), (8., -2., 0.)] {
        let mut h = Harness::new(false);
        h.status.beat = beat;
        h.frame(vec![]);
        let start = h.point(beat as f32, 3.);
        let end = h.point(destination, 70.);
        let seek = h.drag(start, end);
        assert_eq!(seek, json!({"op":"seek","beat":expected}));
        assert_eq!(h.desktop.workspace.track_header_width, None);
        near(handle(&h).0, h.point(expected as f32, 0.).x);
        assert_eq!(h.frame(vec![]), None);
    }
}

#[test]
fn playhead_drag_scrolls_while_held_and_restores_the_view_on_cancel() {
    for right in [false, true] {
        for cancel in [
            None,
            Some(Event::WindowFocused(false)),
            Some(Event::PointerGone),
            Some(Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }),
        ] {
            let mut h = Harness::new(false);
            h.status.beat = 8.;
            h.canvas.tracks.zoom(2.);
            h.frame(vec![]);
            let start = h.point(8., 4.);
            let edge = h.point(if right { 16. } else { 0. }, 55.);
            assert_eq!(h.button(start, true), None);
            assert_eq!(h.frame(vec![Event::PointerMoved(edge)]), None);
            for _ in 0..6 {
                assert_eq!(h.frame(vec![]), None);
                near(handle(&h).0, edge.x);
            }
            if let Some(cancel) = cancel {
                assert_eq!(h.frame(vec![cancel]), None);
                near(handle(&h).0, start.x);
                assert_eq!(h.button(edge, false), None);
            } else {
                let seek = h.button(edge, false).unwrap();
                assert_eq!(seek["op"], "seek");
                let beat = seek["beat"].as_f64().unwrap();
                assert!(if right { beat > 12.5 } else { beat < 3.5 });
            }
        }
    }
}

#[test]
fn playhead_drag_never_claims_the_line_or_a_rebound_ruler_click() {
    let mut h = Harness::new(false);
    h.status.beat = 6.;
    h.desktop.mouse_bindings = serde_json::from_value(json!([{
        "key":"left","command":Action::Deselect.id(),"when":"mouseTarget == arrangement_ruler"
    }]))
    .unwrap();
    h.frame(vec![]);
    let at = h.point(6., 4.);
    assert_eq!(h.button(at, true), None);
    assert_eq!(
        h.button(at, false),
        Some(json!({"op":"select","track":"keys"}))
    );
    let ruler = h.point(6., 18.);
    assert_eq!(
        h.drag(ruler, h.point(10., 18.)),
        json!({"op":"set_transport","loop_start":6.,"loop_end":10.})
    );
    let clip = h.point(6., 54.);
    assert_eq!(h.button(clip, true), None);
    assert_eq!(
        h.button(clip, false),
        Some(json!({"op":"select","track":"keys","clip":"a"}))
    );
    assert_eq!(h.button(at, true), None);
    assert_eq!(h.frame(vec![Event::PointerMoved(ruler)]), None);
    h.doc.revision += 1;
    assert_eq!(h.button(ruler, false), None);
}
