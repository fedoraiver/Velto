//! Inspect egui paint commands and edit requests without opening a window.
use super::*;

#[test]
fn drag_preferences_default_per_field_and_round_trip_without_restoring_bindings() {
    for key in [
        "Dragging notes",
        "Dragging clips",
        "Show starting position",
        "Show guides",
        "Start beat",
    ] {
        assert_ne!(tr(true, key), key);
    }
    let defaults = DragFeedback {
        show_start: true,
        show_guides: false,
    };
    for value in [
        Value::Null,
        json!({}),
        json!({"gestures":{"reverse_zoom":true}}),
    ] {
        let d = crate::Desktop::load(value).unwrap();
        assert_eq!(d.gestures.note_drag, defaults);
        assert_eq!(d.gestures.clip_drag, defaults);
    }
    let mut d = crate::Desktop::load(json!({
        "keys": [], "mouse_bindings": [], "future": 17,
        "gestures": {"note_drag": {"show_start": false}, "clip_drag": {"show_guides": true}}
    }))
    .unwrap();
    assert!(!d.gestures.note_drag.show_start && !d.gestures.note_drag.show_guides);
    assert!(d.gestures.clip_drag.show_start && d.gestures.clip_drag.show_guides);
    let ctx = Context::default();
    crate::preferences::click_input(&ctx, "Show guides", |ui| {
        d.gestures.drag_controls(ui, false)
    });
    let wire = serde_json::to_value(&d).unwrap();
    assert_eq!(
        wire["gestures"]["note_drag"],
        json!({"show_start":false, "show_guides":true})
    );
    assert_eq!(
        wire["gestures"]["clip_drag"],
        json!({"show_start":true, "show_guides":true})
    );
    assert_eq!(wire["future"], 17);
    let restored = crate::Desktop::load(wire).unwrap();
    assert_eq!(restored.gestures, d.gestures);
    assert!(restored.keys.is_empty() && restored.mouse_bindings.is_empty());
}

fn sources(h: &Harness) -> Vec<Rect> {
    h.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r) if r.stroke == Stroke::new(2.5, h.theme.bg) => Some(r.rect),
            _ => None,
        })
        .collect()
}

fn guides(h: &Harness) -> Vec<f32> {
    h.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::LineSegment { points, stroke }
                if stroke.color == h.theme.feedback().gamma_multiply(0.6)
                    && points[0].x == points[1].x =>
            {
                assert!((points[0].y - s.clip_rect.top()).abs() < 0.1);
                assert!((points[1].y - s.clip_rect.bottom()).abs() < 0.1);
                Some(points[0].x)
            }
            _ => None,
        })
        .collect()
}

fn cleared(h: &Harness) {
    assert!(sources(h).is_empty() && guides(h).is_empty());
    assert!(
        !h.labels
            .iter()
            .any(|(s, _)| s.starts_with("Start beat ") || s.contains('…'))
    );
    assert!(
        !h.rectangles
            .iter()
            .any(|(_, fill)| *fill == h.theme.feedback().gamma_multiply(0.14))
    );
}

#[test]
fn note_and_clip_drag_overlays_are_independent_and_clear_on_release() {
    for piano in [false, true] {
        for (show_start, show_guides) in
            [(true, false), (false, true), (true, true), (false, false)]
        {
            let mut h = Harness::new(piano);
            let active = DragFeedback {
                show_start,
                show_guides,
            };
            let other = DragFeedback {
                show_start: !show_start,
                show_guides: !show_guides,
            };
            h.canvas.gestures.note_drag = if piano { active } else { other };
            h.canvas.gestures.clip_drag = if piano { other } else { active };
            h.theme.canvas.guides = !show_guides;
            let (from, to, original, start, end) = if piano {
                (
                    h.point(1.2, h.middle_c()),
                    h.point(2.26, h.middle_c()),
                    1.,
                    2.,
                    3.,
                )
            } else {
                (h.point(4.5, 53.), h.point(6.56, 113.), 4., 6., 10.)
            };
            assert!(h.button(from, true).is_none());
            assert!(h.frame(vec![Event::PointerMoved(to)]).is_none());
            let outlines = sources(&h);
            assert_eq!(outlines.len(), usize::from(show_start));
            if show_start {
                assert!(outlines[0].contains(from));
            }
            let label = format!("Start beat {original:.3}");
            assert_eq!(
                h.labels.iter().any(|(s, _)| s.starts_with(&label)),
                show_start
            );
            let lines = guides(&h);
            assert_eq!(lines.len(), if show_guides { 2 } else { 0 });
            if show_guides {
                assert!((lines[0] - h.point(start, 0.).x).abs() < 0.1);
                assert!((lines[1] - h.point(end, 0.).x).abs() < 0.1);
            }
            let request = h.button(to, false).unwrap();
            assert_eq!(request["start"], json!(start));
            assert_eq!(request["revision"], h.doc.revision);
            if piano {
                assert_eq!(request["note_id"], "note-1");
            } else {
                assert_eq!(request["target_track"], "other");
            }
            cleared(&h);
            // No engine applies this request. The old empty destination must still hit empty space.
            assert!(h.frame(vec![Event::PointerMoved(to)]).is_none());
            let mouse = &h.canvas.mouse;
            assert!(mouse[if piano { "note_id" } else { "clip_uid" }].is_null());
        }
    }
}

#[test]
fn grouped_notes_outline_each_source_and_guide_the_clamped_anchor_once() {
    let mut h = Harness::new(true);
    h.canvas.gestures.note_drag.show_guides = true;
    h.canvas.select_all(&h.doc, &h.status);
    let from = h.point(0.2, h.middle_c());
    let to = h.point(3.7, h.middle_c());
    assert!(h.button(from, true).is_none());
    assert!(h.frame(vec![Event::PointerMoved(to)]).is_none());
    assert_eq!(sources(&h).len(), 2);
    let labels: Vec<_> = h
        .labels
        .iter()
        .filter(|(s, _)| s.starts_with("Start beat "))
        .collect();
    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].0, "Start beat 0.000 → 2.000 … 2.500");
    let lines = guides(&h);
    assert_eq!(lines.len(), 2);
    assert!((lines[0] - h.point(2., 0.).x).abs() < 0.1);
    assert!((lines[1] - h.point(2.5, 0.).x).abs() < 0.1);
    let request = h.button(to, false).unwrap();
    assert_eq!(request["start"], 2.);
    assert_eq!(request["note_ids"], json!(["note-0", "note-1"]));
    cleared(&h);
}

#[test]
fn zoomed_and_scrolled_drag_guides_preserve_relative_offsets_and_cancel() {
    for piano in [false, true] {
        let mut h = Harness::in_window(piano, true);
        let clip = &mut h.doc.project.as_mut().unwrap().tracks[0].clips[0];
        if piano {
            clip.notes[1].start = 1.125;
            h.canvas.roll.zoom(2.);
            h.canvas.gestures.note_drag.show_guides = true;
        } else {
            clip.start = 4.125;
            h.canvas.tracks.zoom(2.);
            h.canvas.gestures.clip_drag.show_guides = true;
        }
        h.canvas.snap_mode = SnapMode::Relative;
        h.frame(vec![]);
        // At 2x zoom around the center, the first visible beat is 1 or 4.
        let y = if piano { h.middle_c() } else { 53. };
        let from = h.point(0.65, y);
        let to = h.point(1.75, y);
        assert!(h.button(from, true).is_none());
        assert!(h.frame(vec![Event::PointerMoved(to)]).is_none());
        assert!(sources(&h)[0].contains(from));
        let lines = guides(&h);
        assert_eq!(lines.len(), 2);
        assert!((lines[0] - h.point(1.25, y).x).abs() < 0.1);
        let length = if piano { 1. } else { 4. };
        assert!((lines[1] - h.point(1.25 + 2. * length, y).x).abs() < 0.1);
        if piano {
            h.doc.revision += 1;
        }
        let cancel = if piano {
            vec![]
        } else {
            vec![Event::WindowFocused(false)]
        };
        assert!(h.frame(cancel).is_none());
        cleared(&h);
        assert!(h.button(to, false).is_none());
    }
}
