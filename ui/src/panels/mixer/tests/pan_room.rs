//! Headless camera input in logical points, with no engine or renderer.
use super::*;
use viewport::Camera;
use zoom::Command;

struct CameraHarness {
    ctx: Context,
    panel: &'static str,
    view: Rect,
    world: Rect,
    selection: Option<Rect>,
    camera: Camera,
    animate: bool,
}

impl CameraHarness {
    fn new(view: Vec2, world: Vec2) -> Self {
        Self {
            ctx: Context::default(),
            panel: "mixer",
            view: Rect::from_min_size(pos2(38., 47.), view),
            world: Rect::from_min_size(pos2(-1340., -720.), world),
            selection: None,
            camera: Camera::default(),
            animate: false,
        }
    }

    fn frame(&mut self, events: Vec<Event>) -> Camera {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_max(
                Pos2::ZERO,
                self.view.max + Vec2::splat(32.),
            )),
            focused: true,
            events,
            ..Default::default()
        };
        let theme = Theme {
            interface_animations: self.animate,
            ..Theme::default()
        };
        self.ctx
            .run_ui(input, |ui| {
                crate::zoom_bindings::prepare(ui.ctx(), &crate::Desktop::default());
                self.camera.navigate(
                    ui,
                    Id::new(self.panel),
                    self.panel,
                    self.view,
                    self.world,
                    self.selection,
                    &theme,
                );
            })
            .textures_delta
            .clear();
        self.camera
    }

    fn command(&mut self, command: Command) -> Camera {
        zoom::queue(&self.ctx, self.panel, command);
        self.frame(vec![])
    }

    fn scroll(&mut self, delta: Vec2) -> Camera {
        self.frame(vec![
            Event::PointerMoved(self.view.center()),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta,
                phase: TouchPhase::Move,
                modifiers: Modifiers::NONE,
            },
        ])
    }

    fn drag_bar(&mut self, from: Pos2, to: Pos2) -> Camera {
        let press = |pos, pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        self.frame(press(from, true));
        self.frame(vec![Event::PointerMoved(to)]);
        self.frame(press(to, false))
    }
}

fn near(actual: Pos2, expected: Pos2) {
    assert!(
        actual.distance(expected) < 0.02,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn fit_and_zoom_leave_symmetric_travel_on_both_axes() {
    for (size, cards) in [
        (vec2(840., 320.), vec2(250., 4800.)),
        (vec2(245., 650.), vec2(5200., 84.)),
        (vec2(900., 600.), vec2(864., 564.)),
        (vec2(1280., 720.), vec2(168., 84.)),
    ] {
        let mut h = CameraHarness::new(size, cards);
        let content = h.world.expand(18.);
        let fit = h.command(Command::Fit);
        let scale = (size / content.size()).min_elem().min(4.);
        assert!((fit.zoom - scale).abs() < 0.0001);
        assert!(h.view.contains_rect(fit.transform(h.view) * h.world));
        for steps in [0_i32, 1, 2, 10, -2] {
            let mut centered = h.command(Command::Fit);
            for _ in 0..steps.abs() {
                centered = h.command(if steps > 0 { Command::Out } else { Command::In });
            }
            if steps == 10 {
                let limit = (size / content.size()).min_elem() / 16.;
                assert!((centered.zoom - limit).abs() < 0.0001);
            }
            near(
                centered.transform(h.view) * h.world.center(),
                h.view.center(),
            );
            let overflow = (content.size() * centered.zoom - size).max(Vec2::ZERO);
            let travel = overflow * 0.5 + size * 0.25;
            for sign in [1., -1.] {
                let edge = h.scroll(Vec2::splat(sign * 1e6));
                assert!((edge.zoom - centered.zoom).abs() < 0.0001);
                let expected = h.view.center() + travel * sign;
                near(edge.transform(h.view) * h.world.center(), expected);
                let idle = h.frame(vec![]);
                near(idle.transform(h.view) * h.world.center(), expected);
            }
        }
    }
}

#[test]
fn both_scrollbar_thumbs_pan_at_fit_and_grips_hold_the_far_edge() {
    let size = vec2(720., 360.);
    let mut h = CameraHarness::new(size, vec2(3600., 140.));
    for i in 0..2 {
        let mut at = h.view.center();
        at[1 - i] = h.view.max[1 - i] + zoom::BAR * 0.5;
        let mut step = Vec2::ZERO;
        step[i] = size[i] * 0.4;
        for sign in [-1., 1.] {
            let fit = h.command(Command::Fit);
            let moved = h.drag_bar(at, at + step * sign);
            assert!((moved.zoom - fit.zoom).abs() < 0.0001);
            let mut expected = h.view.center();
            expected[i] -= sign * size[i] * 0.25;
            near(moved.transform(h.view) * h.world.center(), expected);
        }
        let fit = h.command(Command::Fit);
        // At Fit the visible interval occupies two thirds of the pan range.
        at[i] = h.view.min[i] + size[i] / 6.;
        let far = fit.transform(h.view).inverse() * h.view.max;
        let resized = h.drag_bar(at, at - step * 0.25);
        assert!(resized.zoom < fit.zoom);
        assert!(((resized.transform(h.view) * far)[i] - h.view.max[i]).abs() < 0.02);
    }
}

#[test]
fn animated_selection_and_refit_use_only_the_card_bounds() {
    let mut h = CameraHarness::new(vec2(780., 320.), vec2(3200., 360.));
    let fit = h.command(Command::Fit);
    h.scroll(vec2(-500., 200.));
    let card = Rect::from_min_size(h.world.min, vec2(168., 360.));
    h.selection = Some(card);
    h.animate = true;
    let early = h.command(Command::Selection);
    for _ in 0..12 {
        h.frame(vec![]);
    }
    let focused = h.camera;
    assert!(fit.zoom < early.zoom && early.zoom < focused.zoom);
    near(focused.transform(h.view) * card.center(), h.view.center());
    let expected = (h.view.size() / card.expand(18.).size()).min_elem() * 0.9;
    assert!((focused.zoom - expected).abs() < 0.0001);
    h.command(Command::Fit);
    for _ in 0..12 {
        h.frame(vec![]);
    }
    near(
        h.camera.transform(h.view) * h.world.center(),
        h.view.center(),
    );
    assert!((h.camera.zoom - fit.zoom).abs() < 0.0001);
}

#[test]
fn module_network_keeps_its_original_fitted_scroll_range() {
    let mut h = CameraHarness::new(vec2(720., 360.), vec2(3600., 140.));
    h.panel = "network";
    let fit = h.command(Command::Fit);
    for sign in [1., -1.] {
        let moved = h.scroll(Vec2::splat(sign * 400.));
        near(moved.origin, fit.origin);
        assert!((moved.zoom - fit.zoom).abs() < 0.0001);
    }
}

#[test]
fn idle_and_single_axis_scroll_preserve_untouched_world_offsets() {
    let mut h = CameraHarness::new(vec2(720., 360.), vec2(1024., 480.));
    h.world = Rect::from_min_size(pos2(18., 18.), h.world.size());
    h.camera.origin = pos2(0.1, -0.2);
    let before = h.camera;
    assert_eq!(h.frame(vec![]), before);
    let moved = h.scroll(vec2(0., -32.));
    assert_eq!(moved.origin.x, before.origin.x);
    assert!((moved.origin.y - before.origin.y - 32.).abs() < 0.001);
    assert_eq!(h.frame(vec![]), moved);
}

#[test]
fn toolbar_hand_and_middle_drag_stop_together_without_editing_nodes() {
    let mut h = Harness::new(vec2(1320., 560.));
    h.theme.interface_animations = false;
    let fit = h.label("Fit all");
    let saved = h.board();
    let selected = h.canvas().selected;
    let document = serde_json::to_value(&h.doc).unwrap();
    let from = pos2(1230., 112.);
    let to = pos2(603., 390.);
    assert_eq!(h.click(fit), None);
    let centered = h.canvas().camera;
    h.drag(from, to, PointerButton::Middle);
    let middle = h.canvas().camera;
    let travel = (middle.origin - centered.origin) * centered.zoom;
    assert!(travel.x > 300. && travel.y < -110.);
    assert_eq!(h.click(fit), None);
    assert_eq!(h.click(h.label("Pan view")), None);
    h.drag(from, to, PointerButton::Primary);
    near(h.canvas().camera.origin, middle.origin);
    assert_eq!(h.frame(vec![]).1, None);
    near(h.canvas().camera.origin, middle.origin);
    assert_eq!(h.board(), saved);
    assert_eq!(h.canvas().selected, selected);
    assert_eq!(serde_json::to_value(&h.doc).unwrap(), document);
}
