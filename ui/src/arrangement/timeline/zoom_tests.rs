//! In-memory navigation and pointer frames. No engine, renderer or audio output.
use super::*;
use crate::arrangement::{Tool, marquee::Marquee, tests::document};

fn close(a: f32, b: f32) {
    assert!((a - b).abs() < 0.001, "{a} != {b}");
}

fn theme() -> Theme {
    Theme {
        interface_animations: false,
        ..Default::default()
    }
}

fn frame(ctx: &Context, view: &mut View, piano: bool, size: Vec2, events: Vec<Event>) -> Timeline {
    let mut timeline = None;
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        crate::zoom_bindings::prepare(ui.ctx(), &Default::default());
        timeline = view.open(
            ui,
            Geometry {
                header: vec2(100., 22.),
                footer: if piano { 60. } else { 0. },
                rows: if piano { 128 } else { 2 },
                row: if piano { 13. } else { 60. },
                keep_center: piano,
                length: if piano { 4. } else { 16. },
            },
            3,
            0.25,
            SnapMode::Magnetic,
            Default::default(),
            &theme(),
        );
    });
    output.textures_delta.clear();
    timeline.unwrap()
}

fn button(pos: Pos2, pressed: bool) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        },
    ]
}

#[test]
fn independent_axes_keep_margins_across_frames_resize_and_other_panel_commands() {
    let ctx = Context::default();
    let mut canvas = Canvas::default();
    let size = vec2(720., 340.);
    frame(&ctx, &mut canvas.roll, true, size, vec![]);
    let piano = canvas.roll.axes;
    zoom::queue(&ctx, "arrangement", Command::Fit);
    let fit = frame(&ctx, &mut canvas.tracks, false, size, vec![]);
    close(fit.row * 2., fit.body.height());
    let (_, fit_y) = canvas.tracks.axes.unwrap();
    zoom::queue(&ctx, "arrangement", Command::OutX);
    frame(&ctx, &mut canvas.roll, true, size, vec![]);
    assert_eq!(canvas.roll.axes, piano);
    let wide = frame(&ctx, &mut canvas.tracks, false, size, vec![]);
    let (x, y) = canvas.tracks.axes.unwrap();
    assert!(x.visible > x.total);
    assert_eq!(y, fit_y);
    close(wide.content().width(), wide.scale * 16.);
    assert_eq!(wide.snap.points_per_beat, f64::from(wide.scale));
    zoom::queue(&ctx, "arrangement", Command::OutY);
    let small = frame(&ctx, &mut canvas.tracks, false, size, vec![]);
    let (same_x, y) = canvas.tracks.axes.unwrap();
    assert_eq!(x, same_x);
    assert!(y.visible > y.total);
    frame(&ctx, &mut canvas.tracks, false, size, vec![]);
    assert_eq!(canvas.tracks.axes, Some((x, y)));
    let larger = frame(&ctx, &mut canvas.tracks, false, size * 1.25, vec![]);
    assert_eq!(canvas.tracks.axes.unwrap().0.visible, x.visible);
    close(larger.row, small.row);
    assert!(larger.content().height() < larger.body.height());
}

#[test]
fn wheel_zoom_out_of_fit_keeps_the_time_and_row_under_the_pointer() {
    for piano in [false, true] {
        let ctx = Context::default();
        let mut view = View::default();
        let size = vec2(720., 340.);
        let panel = if piano { "piano" } else { "arrangement" };
        zoom::queue(&ctx, panel, Command::Fit);
        let fit = frame(&ctx, &mut view, piano, size, vec![]);
        let pos = fit.body.min + fit.body.size() * 0.35;
        frame(&ctx, &mut view, piano, size, vec![Event::PointerMoved(pos)]);
        let wheel = Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0., -64.),
            phase: TouchPhase::Move,
            modifiers: Modifiers::CTRL,
        };
        let events = vec![Event::ModifiersChanged(Modifiers::CTRL), wheel];
        let out = frame(&ctx, &mut view, piano, size, events);
        let (x, y) = view.axes.unwrap();
        assert!(x.visible > x.total || y.visible > y.total);
        close(out.beat(pos.x) as f32, fit.beat(pos.x) as f32);
        close(
            (pos.y - out.first_row_y) / out.row,
            (pos.y - fit.first_row_y) / fit.row,
        );
        assert!(out.gesture.is_none() && out.press.is_none());
    }
}

#[test]
fn horizontal_handle_can_pull_past_fit_without_editing_or_moving_the_far_edge() {
    for piano in [false, true] {
        let ctx = Context::default();
        let mut view = View::default();
        let size = vec2(720., 340.);
        let t = frame(&ctx, &mut view, piano, size, vec![]);
        let y = view.axes.unwrap().1;
        let start = t.body.left_bottom() + vec2(2., zoom::BAR * 0.5);
        let end = start - vec2(54., 0.);
        for events in [
            button(start, true),
            vec![Event::PointerMoved(end)],
            button(end, false),
            vec![],
        ] {
            let t = frame(&ctx, &mut view, piano, size, events);
            assert!(t.press.is_none() && t.gesture.is_none() && t.menu.is_none());
        }
        let (x, same_y) = view.axes.unwrap();
        assert!(x.visible > x.total && x.offset < 0.);
        close(x.offset + x.visible, x.total);
        assert_eq!(same_y, y);
    }
}

#[test]
fn the_last_beat_stays_addressable_in_a_narrow_high_zoom_view() {
    let mut view = View::default();
    let mut t = frame(
        &Context::default(),
        &mut view,
        false,
        vec2(720., 340.),
        vec![],
    );
    let geometry = Geometry {
        header: Vec2::ZERO,
        footer: 0.,
        rows: 2,
        row: 60.,
        keep_center: false,
        length: 131072.,
    };
    let (x, _) = view.axes(&geometry, vec2(16., 120.));
    let end_offset = x.total - 0.05 * x.min_visible;
    assert!(end_offset < x.total);
    t.beat_offset = x.total - 1.;
    t.length = geometry.length;
    t.scale = 512.;
    let near_end = t.length - 1. / 512.;
    close(t.x(t.length) - t.x(near_end), 1.);
    assert_eq!(t.beat(t.x(near_end)), near_end);
}

#[test]
fn time_and_pitch_margins_do_not_seek_draw_or_address_velocity_stems() {
    let ctx = Context::default();
    let mut view = View::default();
    let size = vec2(720., 340.);
    frame(&ctx, &mut view, true, size, vec![]);
    let (x, y) = view.axes.as_mut().unwrap();
    x.visible = 8.;
    x.offset = -2.;
    y.visible = 256.;
    y.offset = -64.;
    let t = frame(&ctx, &mut view, true, size, vec![]);
    let ruler = t.curve_ruler(4.);
    close(ruler.left, t.x(0.));
    close(ruler.right, t.x(4.));
    close(t.x(1.), ruler.left + (ruler.right - ruler.left) * 0.25);
    assert_eq!(ruler.visible, BeatRange { start: 4., end: 8. });
    assert!(t.footer.top() >= t.body.bottom() + zoom::BAR + 4.);
    for pos in [
        t.body.left_center() + vec2(10., 0.),
        t.body.center_top() + vec2(0., 5.),
        t.body.right_top() - vec2(10., 10.),
        t.footer.left_center() + vec2(10., 0.),
    ] {
        for pressed in [true, false] {
            let t = frame(&ctx, &mut view, true, size, button(pos, pressed));
            assert!(t.press.is_none() && t.gesture.is_none() && t.hover.is_none());
        }
    }
}

#[test]
fn common_edits_zoom_uses_editor_beats_and_follows_focus() {
    let (doc, status) = document();
    let mut canvas = Canvas::default();
    canvas.zoom_selection(&doc, &status, "arrangement");
    let (rev, rect) = canvas.tracks.selection.take().unwrap();
    assert_eq!(rev, doc.revision);
    assert_eq!(rect, Rect::from_min_max(pos2(4., 0.), pos2(8., 1.)));
    let ctx = Context::default();
    let size = vec2(720., 340.);
    let t = frame(&ctx, &mut canvas.tracks, false, size, vec![]);
    let g = Gesture {
        origin: pos2(t.x(1.), t.y_at(0.25)),
        point: pos2(t.x(3.), t.y_at(1.5)),
        drag: true,
        commit: true,
        modifiers: Modifiers::NONE,
    };
    canvas.marquee = Marquee::drag(&t, doc.project.as_ref().unwrap(), doc.revision, g);
    canvas.zoom_selection(&doc, &status, "arrangement");
    let (_, rect) = canvas.tracks.selection.take().unwrap();
    assert_eq!(rect, Rect::from_min_max(pos2(1., 0.), pos2(3., 2.)));
    canvas.deselect("piano");
    canvas.zoom_selection(&doc, &status, "piano");
    assert!(canvas.roll.selection.is_none() && canvas.tracks.selection.is_none());
}

fn roll_frame(
    ctx: &Context,
    canvas: &mut Canvas,
    doc: &Document,
    status: &Status,
    theme: &mut Theme,
    events: Vec<Event>,
) -> Vec<Pos2> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(780., 410.))),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        crate::zoom_bindings::prepare(ui.ctx(), &Default::default());
        let request = canvas.piano(ui, doc, status, false, theme, 0.25, &Default::default());
        assert_eq!(request, None);
        assert!(canvas.piano_input.is_none());
    });
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Circle(c) => Some(c.center),
            _ => None,
        })
        .collect()
}

#[test]
fn folded_selection_fits_local_time_and_visible_rows_and_keeps_velocity_aligned() {
    let (mut doc, status) = document();
    let notes = &mut doc.project.as_mut().unwrap().tracks[0].clips[0].notes;
    notes[0].start = 0.5;
    notes[1].midi = 72;
    let ctx = Context::default();
    let mut canvas = Canvas::default();
    canvas.piano_scale = serde_json::from_value(json!({"outside":"fold"})).unwrap();
    canvas.select_all(&doc, &status);
    canvas.zoom_selection(&doc, &status, "piano");
    let mut theme = theme();
    theme.canvas.velocity_height = Some(60.);
    let stems = roll_frame(&ctx, &mut canvas, &doc, &status, &mut theme, vec![]);
    let (time, pitch) = canvas.roll.axes.unwrap();
    assert!(time.visible < 4.);
    close(time.offset + time.visible * 0.5, 1.25);
    // One octave in C major occupies eight visible rows, including both ends.
    let first = (73..=127)
        .filter(|m| [0, 2, 4, 5, 7, 9, 11].contains(&(m % 12)))
        .count();
    close(pitch.offset + pitch.visible * 0.5, first as f32 + 4.);
    assert!(pitch.visible >= 8. && pitch.visible < 13.);
    assert!(canvas.tracks.axes.is_none());
    let ruler = canvas.curve_ruler.unwrap();
    let x = |beat: f64| {
        let fraction = (beat - ruler.visible.start) / (ruler.visible.end - ruler.visible.start);
        ruler.left + fraction as f32 * (ruler.right - ruler.left)
    };
    for beat in [4.5, 5.] {
        assert!(stems.iter().any(|tip| (tip.x - x(beat)).abs() < 0.01));
    }
    theme.canvas.velocity_height = Some(104.);
    let resized = roll_frame(&ctx, &mut canvas, &doc, &status, &mut theme, vec![]);
    let (same_time, resized_pitch) = canvas.roll.axes.unwrap();
    assert_eq!(same_time, time);
    close(
        resized_pitch.visible / resized_pitch.default_visible,
        pitch.visible / pitch.default_visible,
    );
    close(
        resized_pitch.offset + resized_pitch.visible * 0.5,
        first as f32 + 4.,
    );
    assert!(resized.iter().any(|tip| (tip.x - x(5.)).abs() < 0.01));
    assert_eq!(
        canvas.selection_context(&doc, &status)["note_ids"],
        json!(["note-0", "note-1"])
    );
}

#[test]
fn stale_zoom_and_clicks_in_roll_margins_never_start_edits_or_auditions() {
    let (mut doc, status) = document();
    let ctx = Context::default();
    let mut canvas = Canvas::default();
    canvas.select_all(&doc, &status);
    canvas.zoom_selection(&doc, &status, "piano");
    doc.revision += 1;
    let mut theme = theme();
    roll_frame(&ctx, &mut canvas, &doc, &status, &mut theme, vec![]);
    let (x, _) = canvas.roll.axes.as_mut().unwrap();
    assert_eq!(x.visible, 4.);
    x.visible = 8.;
    x.offset = -2.;
    canvas.tool = Tool::Draw;
    canvas.gestures.audition_edits = true;
    roll_frame(&ctx, &mut canvas, &doc, &status, &mut theme, vec![]);
    let left = canvas.curve_ruler.unwrap().left;
    for y in [16., 120., 360.] {
        for pressed in [true, false] {
            roll_frame(
                &ctx,
                &mut canvas,
                &doc,
                &status,
                &mut theme,
                button(pos2(left - 20., y), pressed),
            );
        }
    }
    assert_eq!(
        canvas.selection_context(&doc, &status)["note_ids"],
        json!(["note-0", "note-1"])
    );
}
