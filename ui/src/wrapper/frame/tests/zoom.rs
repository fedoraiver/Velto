use super::*;
use egui::CursorIcon;

fn has_label(output: &FullOutput, label: &str) -> bool {
    output
        .shapes
        .iter()
        .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.text() == label))
}

// egui paints the lower-right grip as a series of short diagonal strokes.
fn grip(output: &FullOutput, rect: Rect) -> bool {
    let corner = Rect::from_min_max(rect.max - Vec2::splat(24.), rect.max);
    output.shapes.iter().any(|s| {
        matches!(&s.shape, Shape::LineSegment { points: [a, b], .. }
            if corner.contains(*a) && corner.contains(*b) && a.x < b.x && a.y > b.y)
    })
}

fn editor(status: ScaleStatus) -> Rig {
    let mut r = Rig::new();
    r.metrics = Some(EditorMetrics {
        dpi: 96,
        scale_status: status,
        ..client()
    });
    r.frames.open("fx", "Editor");
    r.settle();
    r
}

#[test]
fn wrapper_zoom_blocks_all_four_corners_until_the_client_is_confirmed() {
    for (status, waiting) in [
        (None, true),
        (Some(ScaleStatus::Applied), true),
        (Some(ScaleStatus::Unrequested), false),
        (Some(ScaleStatus::Unsupported), false),
        (Some(ScaleStatus::Error), false),
    ] {
        let mut r = Rig::new();
        r.frames.open("fx", "Editor");
        r.metrics = status.map(|scale_status| EditorMetrics {
            dpi: 96,
            scale_status,
            ..client()
        });
        r.waiting_for_native = waiting;
        r.settle();
        let out = r.settle();
        let before = r.layout.clone();
        let rect = before.windows["fx"].rect;
        assert!(!has_label(&out, "100%") && !grip(&out, rect));
        assert!(has_label(&out, "Layout"));
        let inset = rect.shrink(2.);
        for pos in [
            inset.left_top(),
            inset.right_top(),
            inset.left_bottom(),
            inset.right_bottom(),
        ] {
            let hover = r.frame(vec![Event::PointerMoved(pos)]);
            assert_eq!(hover.platform_output.cursor_icon, CursorIcon::Default);
            r.button(pos, true);
            assert!(!r.frames.preview_gesture(&r.ctx, "fx"));
            let end = pos + vec2(35., 28.);
            r.frame(vec![Event::PointerMoved(end)]);
            let dragged = r.frame(vec![]);
            assert!(!grip(&dragged, rect));
            assert_eq!(r.layout, before);
            r.button(end, false);
            r.settle();
            assert_eq!(r.layout, before);
        }
    }
}

#[test]
fn wrapper_zoom_fixed_client_edges_resize_only_the_scrollable_viewport() {
    let mut r = editor(ScaleStatus::Unsupported);
    r.settle();
    let body = r.seen["fx"];
    for edge in 0..4 {
        let old = r.layout.windows["fx"].rect;
        let (pos, delta, expected) = match edge {
            0 => (
                old.left_center(),
                vec2(48., 24.),
                Rect::from_min_max(old.min + vec2(48., 0.), old.max),
            ),
            1 => (
                old.right_center(),
                vec2(-48., 24.),
                Rect::from_min_max(old.min, old.max - vec2(48., 0.)),
            ),
            2 => (
                old.center_top(),
                vec2(48., 24.),
                Rect::from_min_max(old.min + vec2(0., 24.), old.max),
            ),
            _ => (
                old.center_bottom(),
                vec2(48., -24.),
                Rect::from_min_max(old.min, old.max - vec2(0., 24.)),
            ),
        };
        let hover = r.frame(vec![Event::PointerMoved(pos)]);
        assert_eq!(
            hover.platform_output.cursor_icon,
            if edge < 2 {
                CursorIcon::ResizeHorizontal
            } else {
                CursorIcon::ResizeVertical
            }
        );
        r.button(pos, true);
        assert!(r.frames.preview_gesture(&r.ctx, "fx"));
        r.frame(vec![Event::PointerMoved(pos + delta)]);
        r.frame(vec![]);
        r.button(pos + delta, false);
        assert!(!r.frames.preview_gesture(&r.ctx, "fx"));
        r.settle();
        assert_eq!(r.layout.windows["fx"].rect, expected);
        assert_eq!(r.seen["fx"], body);
    }
    let surface = r.surfaces["fx"];
    assert!(surface.visible && surface.width < 720 && surface.height < 432);
    assert_eq!(surface.scale, 1.);
    let rect = r.layout.windows["fx"].rect;
    let delta = vec2(30., 18.);
    r.drag(rect.center_top() + vec2(0., 18.), delta);
    assert_eq!(r.layout.windows["fx"].rect, rect.translate(delta));
}

#[test]
fn wrapper_zoom_rechecks_capability_on_drag_release_and_in_overflow() {
    let mut r = editor(ScaleStatus::Applied);
    let out = r.settle();
    let saved = r.layout.clone();
    let rect = saved.windows["fx"].rect;
    assert!(has_label(&out, "100%") && grip(&out, rect));
    let start = rect.right_bottom() - Vec2::splat(2.);
    let end = start + vec2(85., 60.);
    r.button(start, true);
    assert!(r.frames.preview_gesture(&r.ctx, "fx"));
    r.frame(vec![Event::PointerMoved(end)]);
    r.frame(vec![]);
    assert_ne!(r.layout.windows["fx"].rect, rect);
    r.metrics.as_mut().unwrap().scale_status = ScaleStatus::Error;
    r.button(end, false);
    let out = r.settle();
    assert_eq!(r.layout, saved);
    assert!(!has_label(&out, "100%") && !grip(&out, rect));
    r.work.max.x = 150.;
    r.click_label("…");
    let out = r.settle();
    assert!(has_label(&out, "Float in workspace"));
    assert!(!has_label(&out, "Zoom"));
    r.click_label("Dock to window bottom");
    r.work.max.x = 1200.;
    let out = r.settle();
    assert!(has_label(&out, "Layout") && !has_label(&out, "100%"));
    r.metrics = None;
    assert!(has_label(&r.settle(), "100%"));
    r.click_label("100%");
    r.click_label("125%");
    assert_eq!(r.seen["fx"].1, 1.25);
}
