//! Pure coordinate checks and headless egui input. No engine or renderer.
use super::*;
use egui::{Event, Modifiers, MouseWheelUnit, RawInput, Shape, TouchPhase, pos2, vec2};

fn axis(total: f32) -> Axis {
    Axis {
        total,
        visible: total,
        offset: 0.,
        min_visible: 1.,
        default_visible: total * 0.5,
    }
}

fn view(kind: Kind) -> View {
    View::new(axis(100.), axis(40.), kind).unwrap()
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() < 0.0001 * b.abs().max(1.), "{a} != {b}");
}

fn at(a: Axis, fraction: f32) -> f32 {
    a.offset + fraction * a.visible
}

fn uniform(view: View) {
    let [x, y] = view.axes;
    near(x.default_visible / x.visible, y.default_visible / y.visible);
}

#[test]
fn grips_fix_the_opposite_end_through_fit_and_both_limits() {
    for kind in [Kind::Axes, Kind::Uniform] {
        let full = view(kind);
        let part = full.zoom(Vec2::splat(2.5), vec2(0.75, 0.25));
        for i in 0..2 {
            for leading in [true, false] {
                let sign = if leading { 1. } else { -1. };
                let fixed = if leading { 1. } else { 0. };
                let wider = full.grip(i, leading, -sign * 20.);
                assert!(wider.axes[i].visible > full.axes[i].total);
                for start in [full, part, wider] {
                    for pixels in [-1e6, -5., 5., 1e6] {
                        let next = start.grip(i, leading, sign * pixels);
                        let a = next.axes[i];
                        near(at(a, fixed), at(start.axes[i], fixed));
                        assert!(a.visible >= a.min_visible && a.visible <= 16. * a.total);
                        assert!(at(a, 1.) > 0. && a.offset < a.total);
                        let [x, y] = next.axes;
                        assert!(View::new(x, y, kind).unwrap().matches(next));
                        if kind == Kind::Uniform {
                            uniform(next);
                        } else {
                            assert_eq!(next.axes[1 - i], start.axes[1 - i]);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn moving_the_wheel_anchor_retargets_from_the_painted_content() {
    let start = view(Kind::Axes);
    let goal = start.wheel(start, vec2(0.5, 1.), vec2(0.25, 0.5));
    near(goal.axes[0].offset, -25.);
    near(goal.axes[0].visible, 200.);
    let shown = start.interpolate(goal, 0.4);
    let pivot = vec2(0.65, 0.1);
    let next = goal.wheel(shown, vec2(2., 4.), pivot);
    near(next.axes[0].visible, 100.);
    near(next.axes[1].visible, 10.);
    for t in [0., 0.1, 0.5, 1.] {
        let sample = shown.interpolate(next, t);
        for i in 0..2 {
            near(at(sample.axes[i], pivot[i]), at(shown.axes[i], pivot[i]));
        }
    }
}

#[test]
fn pan_converts_points_per_axis_and_does_not_snap_blank_margins() {
    let size = vec2(300., 100.);
    let v = view(Kind::Axes).command(Command::Reset, None);
    let moved = v.pan(vec2(120., -20.), size);
    near(moved.axes[0].offset, 45.);
    near(moved.axes[1].offset, 6.);
    let edge = moved.pan(vec2(500., -500.), size);
    near(edge.axes[0].offset, 50.);
    near(edge.axes[1].offset, 0.);
    let margin = edge.grip(0, false, 40.);
    near(margin.axes[0].offset, 50.);
    near(margin.pan(vec2(-10., 0.), size).axes[0].offset, 47.);
    let wide = view(Kind::Axes).command(Command::OutX, None);
    near(wide.axes[0].offset, -20.);
    near(wide.pan(vec2(-500., 0.), size).axes[0].offset, -40.);
    near(wide.pan(vec2(500., 0.), size).axes[0].offset, 0.);
}

#[test]
fn selection_fits_both_dimensions_and_uniform_uses_the_limiting_axis() {
    let selection = Rect::from_min_max(pos2(12., 4.), pos2(21., 22.));
    let v = view(Kind::Axes);
    let selected = v.command(Command::Selection, Some(selection));
    near(selected.axes[0].visible, 10.);
    near(selected.axes[1].visible, 20.);
    assert_eq!(v.command(Command::Selection, None), v);
    assert_eq!(v.command(Command::Selection, Some(Rect::NOTHING)), v);
    let canvas = view(Kind::Uniform);
    let framed = canvas.command(Command::Selection, Some(selection));
    uniform(framed);
    near(framed.axes[0].visible, 50.);
    near(framed.axes[1].visible, 20.);
    for i in 0..2 {
        near(at(framed.axes[i], 0.5), selection.center()[i]);
        near(at(selected.axes[i], 0.5), selection.center()[i]);
    }
    assert_eq!(framed.command(Command::Fit, None), canvas);
    let mut limited = axis(40.);
    limited.min_visible = 15.;
    let small = View::new(axis(100.), limited, Kind::Uniform)
        .unwrap()
        .zoom(vec2(100., 1.), Vec2::splat(0.5));
    uniform(small);
    near(small.axes[1].visible, 15.);
}

#[test]
fn a_thin_graph_can_fit_then_zoom_out_without_stretching_the_short_axis() {
    let mut x = axis(100.);
    x.total = 10000.;
    let canvas = View::new(x, axis(40.), Kind::Uniform).unwrap();
    let fit = canvas.command(Command::Fit, None);
    uniform(fit);
    near(fit.axes[0].visible, x.total);
    near(fit.axes[1].visible, 4000.);
    let wide = fit.grip(1, true, -200.);
    uniform(wide);
    assert!(wide.axes[0].visible > x.total);
    near(at(wide.axes[1], 1.), at(fit.axes[1], 1.));
    let [x, y] = wide.axes;
    assert!(View::new(x, y, Kind::Uniform).unwrap().matches(wide));
}

#[test]
fn even_a_short_track_and_a_tiny_range_have_three_distinct_hits() {
    for i in 0..2 {
        for length in [8., 22., 500.] {
            let body = Rect::from_min_size(pos2(20., 20.), Vec2::splat(length));
            for visible in [1., 1e6, 4e6] {
                let a = Axis {
                    visible,
                    offset: (1e6 - visible) * 0.5,
                    ..axis(1e6)
                };
                let bar = Bar::new(body, i, a);
                let mut hits = [false; 3];
                for j in 0..200 {
                    let mut pos = bar.track.center();
                    pos[i] = bar.track.min[i] + (j as f32 + 0.5) * length / 200.;
                    match bar.hit(pos) {
                        Hit::Edge(_, true) => hits[0] = true,
                        Hit::Thumb(_) => hits[1] = true,
                        Hit::Edge(_, false) => hits[2] = true,
                        _ => {}
                    }
                }
                assert_eq!(hits, [true; 3]);
            }
        }
    }
}

fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn wheel(y: f32, modifiers: Modifiers) -> Event {
    Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        phase: TouchPhase::Move,
        delta: vec2(0., y),
        modifiers,
    }
}

struct Harness {
    ctx: Context,
    desktop: crate::Desktop,
    view: View,
    panel: &'static str,
    body: Rect,
    time: f64,
    covered: bool,
    percent: Option<String>,
    selection: Option<Rect>,
}

impl Harness {
    fn new(kind: Kind) -> Self {
        let mut h = Self {
            ctx: Context::default(),
            desktop: Default::default(),
            view: view(kind),
            panel: match kind {
                Kind::Axes => "arrangement",
                Kind::Uniform => "mixer",
                Kind::Font => "source",
            },
            body: Rect::from_min_size(pos2(50., 60.), vec2(300., 180.)),
            time: 0.,
            covered: false,
            percent: None,
            selection: None,
        };
        h.desktop.theme.base.interface_animations = false;
        h.frame(vec![]);
        h
    }

    fn frame(&mut self, events: Vec<Event>) -> bool {
        let id = Id::new(self.panel);
        let panel = self.panel;
        let context = serde_json::json!({
            "window": "main", "panel": panel, "revision": 1, "windowFocus": true,
            "textInputFocus": false, "terminalFocus": false, "tool": "select"
        });
        self.time += 1. / 60.;
        let input = RawInput {
            time: Some(self.time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600., 400.))),
            events,
            ..Default::default()
        };
        let mut owned = false;
        let mut output = self.ctx.run_ui(input, |ui| {
            crate::mouse::prepare(
                ui.ctx(),
                &self.desktop,
                &Default::default(),
                &context,
                false,
            );
            zoom_bindings::prepare(ui.ctx(), &self.desktop);
            if self.covered {
                egui::Popup::open_id(ui.ctx(), Id::new("number-editor"));
            }
            let [x, y] = &mut self.view.axes;
            owned |= navigate(
                ui,
                id,
                panel,
                self.body,
                x,
                y,
                self.view.kind,
                self.selection,
                &self.desktop.theme.base,
            );
            ui.painter()
                .rect_filled(self.body, 0, self.desktop.theme.base.bg);
        });
        output.textures_delta.clear();
        self.percent = output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text().ends_with('%') => Some(t.galley.text().to_owned()),
            _ => None,
        });
        owned
    }

    fn press(&mut self, pos: Pos2, button_id: PointerButton, down: bool) -> bool {
        self.frame(vec![Event::PointerMoved(pos), button(pos, button_id, down)])
    }

    fn click(&mut self, pos: Pos2) {
        for pressed in [true, false] {
            assert!(self.press(pos, PointerButton::Primary, pressed));
        }
    }
}

#[test]
fn full_thumb_can_drag_outside_reverse_and_release_on_content() {
    let mut h = Harness::new(Kind::Axes);
    let left = h.body.left_bottom() + vec2(3., 6.);
    assert!(h.press(left, PointerButton::Primary, true));
    assert!(h.frame(vec![Event::PointerMoved(left - vec2(37., 12.))]));
    assert!(h.view.axes[0].visible > 100.);
    near(at(h.view.axes[0], 1.), 100.);
    let inside = left + vec2(70., -80.);
    assert!(h.frame(vec![Event::PointerMoved(inside)]));
    assert!(h.view.axes[0].visible < 100.);
    assert!(h.press(inside, PointerButton::Primary, false));
    near(at(h.view.axes[0], 1.), 100.);
    assert_eq!(h.view.axes[1], axis(40.));
    let after = h.view;
    assert!(!h.frame(vec![]));
    assert_eq!(h.view, after);
}

#[test]
fn grip_reset_uses_the_configured_double_click_and_only_the_same_end() {
    for bound in [true, false] {
        let mut h = Harness::new(Kind::Axes);
        if !bound {
            h.desktop.mouse_bindings.clear();
        }
        let left = h.body.left_bottom() + vec2(4., 6.);
        let right = h.body.right_bottom() + vec2(-4., 6.);
        h.click(left);
        h.click(right);
        assert_eq!(h.view, view(Kind::Axes));
        h.time += 1.;
        h.click(left);
        h.click(left);
        near(h.view.axes[0].visible, if bound { 50. } else { 100. });
        assert_eq!(h.view.axes[1], axis(40.));
    }
}

#[test]
fn queued_steps_are_consumed_once_and_disabling_motion_finishes_immediately() {
    let mut h = Harness::new(Kind::Axes);
    h.desktop.theme.base.interface_animations = true;
    queue(&h.ctx, "piano", Command::In);
    assert!(!h.frame(vec![]));
    queue(&h.ctx, h.panel, Command::OutX);
    assert!(h.frame(vec![]));
    assert!((100. ..140.).contains(&h.view.axes[0].visible));
    queue(&h.ctx, h.panel, Command::OutX);
    assert!(h.frame(vec![]));
    h.desktop.theme.base.interface_animations = false;
    assert!(!h.frame(vec![]));
    near(h.view.axes[0].visible, 196.);
    assert_eq!(h.view.axes[1], axis(40.));
    let wide = h.view;
    h.desktop.theme.base.interface_animations = true;
    assert!(!h.frame(vec![]));
    assert_eq!(h.view, wide);
    queue(&h.ctx, h.panel, Command::Fit);
    assert!(h.frame(vec![]));
    h.time += 0.5;
    assert!(!h.frame(vec![]));
    assert_eq!(h.view, view(Kind::Axes));
}

#[test]
fn corner_and_real_object_fit_share_the_uniform_transform() {
    let mut h = Harness::new(Kind::Uniform);
    assert_eq!(h.percent.as_deref(), Some("50%"));
    let plus = h.body.right_bottom() - vec2(14., 15.);
    h.click(plus);
    uniform(h.view);
    assert_eq!(h.percent.as_deref(), Some("70%"));
    let real = Rect::from_min_max(pos2(12., 4.), pos2(21., 22.));
    h.selection = Some(real);
    queue(&h.ctx, h.panel, Command::Selection);
    assert!(h.frame(vec![]));
    near(at(h.view.axes[0], 0.5), real.center().x);
    near(at(h.view.axes[1], 0.5), real.center().y);
    uniform(h.view);
    queue(&h.ctx, h.panel, Command::Fit);
    assert!(h.frame(vec![]));
    assert_eq!(h.view, view(Kind::Uniform));
    let bottom = h.body.right_bottom() + vec2(6., -4.);
    assert!(h.press(bottom, PointerButton::Primary, true));
    assert!(h.press(bottom + vec2(0., 32.), PointerButton::Primary, false));
    assert!(h.view.axes[1].visible > 40.);
    near(h.view.axes[1].offset, 0.);
    uniform(h.view);
    let wide = h.view;
    h.frame(vec![]);
    assert!(wide.matches(h.view));
}

#[test]
fn wheel_over_bars_anchors_one_axis_and_respects_reverse_and_popup_priority() {
    for reverse in [false, true] {
        let mut h = Harness::new(Kind::Axes);
        h.desktop.gestures.reverse_zoom = reverse;
        let pointer = h.body.right_top() + vec2(6., h.body.height() * 0.75);
        let events = || vec![Event::PointerMoved(pointer), wheel(-60., Modifiers::NONE)];
        assert!(h.frame(events()));
        let a = h.view.axes[1];
        near(at(a, 0.75), 30.);
        assert_eq!(a.visible > a.total, !reverse);
        assert_eq!(h.view.axes[0], axis(100.));
        h.covered = true;
        let before = h.view;
        assert!(!h.frame(events()));
        assert_eq!(h.view, before);
    }
}

#[test]
fn body_pan_owns_release_and_font_leaves_scrolling_to_the_editor() {
    let mut h = Harness::new(Kind::Axes);
    queue(&h.ctx, h.panel, Command::Reset);
    h.frame(vec![]);
    let start = h.body.center();
    assert!(h.press(start, PointerButton::Middle, true));
    assert!(h.press(start + vec2(60., -45.), PointerButton::Middle, false));
    near(h.view.axes[0].offset, 15.);
    near(h.view.axes[1].offset, 15.);
    let mut h = Harness::new(Kind::Font);
    let before = h.view;
    assert!(!h.frame(vec![
        Event::PointerMoved(start),
        wheel(60., Modifiers::NONE)
    ]));
    assert_eq!(h.view, before);
    assert!(h.frame(vec![
        Event::PointerMoved(start),
        Event::ModifiersChanged(Modifiers::CTRL),
        wheel(60., Modifiers::CTRL)
    ]));
    assert!(h.view.axes[0].visible < 100.);
    assert_eq!(h.view.axes[1], before.axes[1]);
    assert!(!h.press(start, PointerButton::Middle, true));
}

#[test]
fn thumb_pan_does_not_resize_and_cancelled_presses_never_restart() {
    let mut h = Harness::new(Kind::Axes);
    queue(&h.ctx, h.panel, Command::Reset);
    assert!(h.frame(vec![]));
    let start = h.body.center_bottom() + vec2(0., BAR * 0.5);
    assert!(h.press(start, PointerButton::Primary, true));
    let moved = start + vec2(28., 0.);
    assert!(h.frame(vec![Event::PointerMoved(moved)]));
    assert!(h.view.axes[0].offset > 25.);
    near(h.view.axes[0].visible, 50.);
    let stopped = h.view;
    assert!(h.frame(vec![Event::PointerGone]));
    h.press(moved + vec2(33., 0.), PointerButton::Primary, false);
    assert_eq!(h.view, stopped);
}

#[test]
fn text_edits_and_existing_drags_keep_their_wheel_input() {
    for editing in [true, false] {
        let mut h = Harness::new(Kind::Axes);
        let mut value = "42".to_owned();
        let pos = h.body.center();
        let rect = Rect::from_center_size(pos, vec2(80., 25.));
        if editing {
            let mut initial = h.ctx.run_ui(RawInput::default(), |ui| {
                ui.put(rect, egui::TextEdit::singleline(&mut value))
                    .request_focus();
            });
            initial.textures_delta.clear();
        }
        let mut output = h.ctx.run_ui(
            RawInput {
                events: vec![Event::PointerMoved(pos), wheel(60., Modifiers::CTRL)],
                ..Default::default()
            },
            |ui| {
                zoom_bindings::prepare(ui.ctx(), &h.desktop);
                if editing {
                    ui.put(rect, egui::TextEdit::singleline(&mut value))
                        .request_focus();
                } else {
                    ui.ctx().set_dragged_id(Id::new("other-control"));
                }
                let [x, y] = &mut h.view.axes;
                assert!(!navigate(
                    ui,
                    Id::new(h.panel),
                    h.panel,
                    h.body,
                    x,
                    y,
                    Kind::Axes,
                    None,
                    &h.desktop.theme.base,
                ));
                assert!(ui.input(|i| {
                    i.events
                        .iter()
                        .any(|e| matches!(e, Event::MouseWheel { .. }))
                }));
            },
        );
        output.textures_delta.clear();
        assert_eq!(h.view, view(Kind::Axes));
    }
}

#[test]
fn macos_editor_mixed_motion_matches_three_frames_at_the_same_anchor() {
    let mut one = Harness::new(Kind::Axes);
    let mut split = Harness::new(Kind::Axes);
    let pos = one.body.center() + vec2(20., -10.);
    let events = [
        wheel(-20., Modifiers::NONE),
        Event::Zoom(1.75),
        wheel(9., Modifiers::NONE),
    ];
    for h in [&mut one, &mut split] {
        queue(&h.ctx, h.panel, Command::Reset);
        h.frame(vec![Event::PointerMoved(pos)]);
    }
    let start = one.view;
    assert!(one.frame(events.to_vec()));
    for event in events {
        assert!(split.frame(vec![event]));
    }
    assert!(one.view.matches(split.view));
    assert!(one.view.axes[0].visible < start.axes[0].visible);
    let done = one.view;
    one.frame(vec![]);
    assert!(one.view.matches(done));
}
