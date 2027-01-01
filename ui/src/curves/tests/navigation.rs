//! In-memory canvas input only. No engine, files or device are involved.
use super::*;
use crate::zoom::{self, Command};

fn navigate(r: &mut Rig, command: Command) -> Viewport {
    r.studio.desktop.theme.base.interface_animations = false;
    zoom::queue(&r.ctx, "curves", command);
    assert!(r.frame(vec![]).is_none());
    let after = r.studio.curves.viewport;
    r.settle();
    assert_eq!(r.studio.curves.viewport, after);
    after
}

#[test]
fn curve_viewport_commands_keep_independent_axes_past_fit() {
    let mut r = Rig::new();
    let original = r.studio.curves.viewport;
    let full = r.bounds();
    let settings = serde_json::to_value(&r.studio.desktop.curves).unwrap();
    let x = navigate(&mut r, Command::OutX);
    assert!(x.time.visible > x.time.total);
    assert_eq!(x.values, original.values);
    assert!(r.bounds().width() < full.width());
    let both = navigate(&mut r, Command::OutY);
    assert!(both.values.visible > both.values.total);
    assert_eq!(both.time, x.time);
    assert!(r.bounds().height() < full.height());
    let y = navigate(&mut r, Command::ResetX);
    assert_eq!(y.time, original.time);
    assert_eq!(y.values, both.values);
    assert_eq!(navigate(&mut r, Command::Fit), original);
    assert_eq!(r.bounds(), full);
    assert_eq!(
        serde_json::to_value(&r.studio.desktop.curves).unwrap(),
        settings
    );
    assert_eq!(r.studio.doc.as_ref().unwrap().revision, 3);
    assert!(r.studio.curves.preview.is_none() && r.studio.curves.drag.is_none());
}

#[test]
fn macos_editor_curves_pinch_keeps_project_beats_and_one_edit_on_release() {
    let mut r = Rig::new();
    let before = navigate(&mut r, Command::Fit);
    // Choose a value off the existing segment so a missed edit cannot pass.
    let pivot = r.bounds().lerp_inside(vec2(0.375, 0.75));
    assert!(
        r.frame(vec![Event::PointerMoved(pivot), Event::Zoom(0.8)])
            .is_none()
    );
    let after = r.studio.curves.viewport;
    assert!(after.time.visible > before.time.visible);
    assert!(after.values.visible > before.values.visible);
    assert!(r.studio.curves.drag.is_none() && r.studio.curves.preview.is_none());
    assert_eq!(r.studio.doc.as_ref().unwrap().revision, 3);
    r.settle();
    r.start(pivot);
    let change = r.frame(vec![press(pivot, false)]).unwrap();
    let edited = r.edited(&change);
    // Pointer coordinates round to f32. Check the inserted knot directly:
    // sampling a hold segment just before the new beat reads the old value.
    let source = edited.source("shared").unwrap();
    let inserted = source
        .points
        .iter()
        .find(|point| (point.beat - 3.).abs() < 1e-5)
        .unwrap();
    assert!((inserted.value - 0.25).abs() < 1e-5, "{inserted:?}");
    assert!(r.frame(vec![]).is_none());
}

#[test]
fn curve_viewport_clips_only_the_projection_and_keeps_precision_after_resize() {
    let mut view = Viewport::default();
    view.set_length(16.);
    view.time.visible = 32.;
    view.time.offset = -4.;
    view.values.visible = 2.;
    view.values.offset = -0.5;
    let original = view;
    for size in [vec2(800., 400.), vec2(320., 180.)] {
        let body = Rect::from_min_size(pos2(18., 39.), size);
        view.set_length(16.);
        let plot = view.plot(body);
        assert_eq!(plot.rect.min, body.lerp_inside(vec2(0.125, 0.25)));
        assert_eq!(plot.rect.max, body.lerp_inside(vec2(0.625, 0.75)));
        assert_eq!((plot.visible.start, plot.visible.end), (0., 16.));
        assert_eq!((plot.low, plot.high), (0., 1.));
        assert_eq!(view, original);
    }
    view.time.visible = view.time.min_visible;
    view.time.offset = 15.;
    view.values.visible = view.values.min_visible;
    view.values.offset = 0.125;
    let plot = view.plot(Rect::from_min_size(Pos2::ZERO, vec2(800., 400.)));
    let beat = 15.00123456789;
    let value = 0.87491234567;
    let sample = plot.sample(plot.pos(beat, value));
    assert!((sample.beat - beat).abs() < 1e-9);
    assert!((sample.value - value).abs() < 1e-10);
}

#[test]
fn curve_viewport_empty_margins_never_start_an_edit_or_clear_selection() {
    let mut r = Rig::new();
    let full = r.bounds();
    let view = &mut r.studio.curves.viewport;
    view.time.visible = 32.;
    view.time.offset = -8.;
    view.values.visible = 2.;
    view.values.offset = -0.5;
    r.settle();
    let content = r.bounds();
    assert!(content.width() < full.width() && content.height() < full.height());
    r.command(Action::CurveAll);
    let selected = r.studio.curves.selected.clone();
    for tool in [Action::CurveSelect, Action::CurvePencil] {
        r.command(tool);
        for pos in [
            full.left_center(),
            full.right_center(),
            full.center_top(),
            full.center_bottom(),
        ] {
            let pos = pos.lerp(full.center(), 0.2);
            assert!(!content.contains(pos));
            assert!(
                r.frame(vec![Event::PointerMoved(pos), press(pos, true)])
                    .is_none()
            );
            assert!(r.studio.curves.drag.is_none());
            assert!(r.frame(vec![press(pos, false)]).is_none());
            assert_eq!(r.studio.curves.selected, selected);
        }
    }
    let pos = content.lerp_inside(vec2(0.375, 0.375));
    r.start(pos);
    let request = r.frame(vec![press(pos, false)]).unwrap();
    let curves = r.edited(&request);
    let source = curves.source("shared").unwrap();
    assert!((source.at(3., false).unwrap() - 0.625).abs() < 1e-5);
}

#[test]
fn curve_viewport_uses_project_beats_for_selection_and_keeps_the_captured_knot() {
    let mut r = Rig::new();
    let body = r.bounds();
    r.command(Action::CurveSelect);
    r.marquee_middle_knots(12.);
    let fitted = navigate(&mut r, Command::Selection);
    assert!(fitted.time.visible < 16. && fitted.values.visible < 1.);
    assert!(fitted.time.offset <= 4. && fitted.time.offset + fitted.time.visible >= 8.);
    assert!(fitted.values.offset <= 0.25 && fitted.values.offset + fitted.values.visible >= 0.5);
    assert_eq!(r.selected_knots.len(), 2);

    let view = &mut r.studio.curves.viewport;
    view.time.offset = 2.;
    view.time.visible = 8.;
    view.values.offset = 0.25;
    view.values.visible = 0.5;
    let captured = *view;
    r.studio.desktop.curves.grid.live = [true, false];
    r.studio.desktop.grid = 1.;
    r.settle();
    let origin = body.lerp_inside(vec2(0.25, 0.5));
    let target = body.lerp_inside(vec2(3.25 / 8., 0.625));
    r.start(origin);
    zoom::queue(&r.ctx, "curves", Command::OutBoth);
    assert!(r.frame(vec![Event::PointerMoved(target)]).is_none());
    assert_eq!(r.studio.curves.viewport, captured);
    let request = r.frame(vec![press(target, false)]).unwrap();
    let curves = r.edited(&request);
    let source = curves.source("shared").unwrap();
    for (id, beat, value) in [("b", 2.5, 0.4375), ("c", 4.5, 0.6875)] {
        let point = source.points.iter().find(|p| p.id == id).unwrap();
        assert_eq!(point.beat, beat);
        assert!((point.value - value).abs() < 1e-5);
    }
}

#[test]
fn curve_viewport_bezier_handles_keep_their_source_coordinates() {
    let mut r = Rig::new();
    let body = r.bounds();
    let doc = r.studio.doc.as_mut().unwrap();
    let project = doc.project.as_mut().unwrap();
    let knot = &mut project.curves.sources[0].points[1];
    knot.curve = Interpolation::Bezier;
    knot.handles = Some([[2.5, 0.5625], [3.5, 0.6875]]);
    project.curves.validate(project).unwrap();
    doc.revision += 1;
    let view = &mut r.studio.curves.viewport;
    view.time.offset = 2.;
    view.time.visible = 8.;
    view.values.offset = 0.25;
    view.values.visible = 0.5;
    r.command(Action::CurveSelect);
    r.settle();
    let origin = body.lerp_inside(vec2(0.375, 0.375));
    let target = body.lerp_inside(vec2(0.5, 0.25));
    r.start(origin);
    assert!(r.frame(vec![Event::PointerMoved(target)]).is_none());
    let request = r.frame(vec![press(target, false)]).unwrap();
    let curves = r.edited(&request);
    let moved = &curves.source("shared").unwrap().points[1];
    assert_eq!(moved.id, "b");
    assert_eq!((moved.beat, moved.value), (2., 0.5));
    let [left, right] = moved.handles.unwrap();
    assert!((left[0] - 3.).abs() < 1e-5 && (left[1] - 0.625).abs() < 1e-5);
    assert_eq!(right, [3.5, 0.6875]);
}
