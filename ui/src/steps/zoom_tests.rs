//! In-memory step navigation and pad hit testing.
use super::*;
use crate::{preferences::Desktop, zoom::Command, zoom_bindings};

struct Harness {
    ctx: Context,
    desktop: Desktop,
    grid: Grid,
    body: Rect,
    detached: bool,
}

impl Harness {
    fn new() -> Self {
        let project = crate::arrangement::tests::document().0.project.unwrap();
        let clip = &project.tracks[0].clips[0];
        let mut page = Page::new(clip);
        page.bar = project.bar_position(clip.start).0 as usize;
        let mut desktop = Desktop::default();
        desktop.theme.base.interface_animations = false;
        let mut h = Self {
            ctx: Context::default(),
            desktop,
            grid: page.grid(clip, &project),
            body: Rect::NOTHING,
            detached: false,
        };
        assert!(h.frame(None, vec![]).is_none());
        h.navigate(Command::Fit);
        h
    }

    fn frame(&mut self, mut action: Option<Command>, events: Vec<Event>) -> Option<Value> {
        let size = if self.detached {
            vec2(510., 248.)
        } else {
            vec2(864., 394.)
        };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let mut edit = None;
        self.ctx
            .run_ui(input, |ui| {
                zoom_bindings::prepare(ui.ctx(), &self.desktop);
                if let Some(action) = action.take() {
                    zoom::queue(ui.ctx(), "steps", action);
                }
                ui.push_id(("dock", self.detached), |ui| {
                    let view = ui.available_rect_before_wrap().intersect(ui.clip_rect());
                    self.body =
                        Rect::from_min_max(view.min + HEADER, view.max - Vec2::splat(zoom::BAR));
                    if let Some(cmd) = self.grid.draw(ui, -1., 3, false, &self.desktop.theme.base) {
                        assert!(edit.replace(cmd).is_none());
                    }
                });
            })
            .drop_without_applying_deltas();
        edit
    }

    fn view(&self) -> View {
        self.ctx
            .data(|d| d.get_temp::<View>(Id::new("steps-zoom")))
            .unwrap()
    }

    fn navigate(&mut self, action: Command) -> View {
        assert!(self.frame(Some(action), vec![]).is_none());
        self.view()
    }

    fn point(&self, column: f32, row_from_top: f32) -> Pos2 {
        let View { x, y } = self.view();
        self.body.min
            + vec2(
                (column - x.offset) * self.body.width() / x.visible,
                (row_from_top - y.offset) * self.body.height() / y.visible,
            )
    }

    fn button(&mut self, pos: Pos2, button: PointerButton, pressed: bool) -> Option<Value> {
        self.frame(
            None,
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    pressed,
                    button,
                    modifiers: Modifiers::NONE,
                },
            ],
        )
    }
}

#[test]
fn step_zoom_past_fit_survives_resize_and_keeps_the_axes_independent() {
    let mut h = Harness::new();
    let fit = h.view();
    assert_eq!((fit.x.visible, fit.y.visible), (16., 12.));
    let x = h.navigate(Command::OutX);
    assert!(x.x.visible > x.x.total);
    assert_eq!(x.y, fit.y);
    let both = h.navigate(Command::OutY);
    assert_eq!(both.x, x.x);
    assert!(both.y.visible > both.y.total);
    let smaller = h.navigate(Command::OutBoth);
    assert!(smaller.x.visible > both.x.visible && smaller.y.visible > both.y.visible);
    h.detached = true;
    for _ in 0..3 {
        assert!(h.frame(None, vec![]).is_none());
        let View { x, y } = h.view();
        assert_eq!((x.visible, x.offset), (smaller.x.visible, smaller.x.offset));
        assert_eq!((y.visible, y.offset), (smaller.y.visible, smaller.y.offset));
    }
    let larger = h.navigate(Command::InX);
    assert!(larger.x.visible < smaller.x.visible);
    assert_eq!(larger.y.visible, smaller.y.visible);
    let reset = h.navigate(Command::ResetY);
    assert_eq!(reset.x, larger.x);
    assert_eq!(reset.y.visible, reset.y.default_visible);
    let View { x, y } = h.navigate(Command::Fit);
    assert_eq!(
        (x.visible, x.offset, y.visible, y.offset),
        (16., 0., 12., 0.)
    );
}

#[test]
fn step_zoom_single_partial_column_keeps_the_true_clip_edge() {
    let mut h = Harness::new();
    let project = crate::arrangement::tests::document().0.project.unwrap();
    let mut clip = project.tracks[0].clips[0].clone();
    clip.start = 3.875;
    h.grid = Page::new(&clip).grid(&clip, &project);
    let fit = h.navigate(Command::Fit);
    assert_eq!((fit.x.total, fit.x.visible), (1., 1.));
    let smaller = h.navigate(Command::OutX);
    assert!(smaller.x.visible > 1.);
    assert_eq!(smaller.y, fit.y);
    let pos = h.point(0.5, 10.5);
    assert!(h.button(pos, PointerButton::Primary, true).is_none());
    let edit = h.button(pos, PointerButton::Primary, false).unwrap();
    assert_eq!(edit["start"], 0.);
    assert_eq!(edit["length"], 0.125);
    assert_eq!(edit["midi"], 61);
}

#[test]
fn step_zoom_leaves_margins_inert_and_preserves_pitch_beat_and_accent() {
    let mut h = Harness::new();
    h.navigate(Command::OutBoth);
    h.navigate(Command::OutBoth);
    assert!(h.frame(None, vec![]).is_none());
    let first = h.point(0., 0.);
    let last = h.point(16., 12.);
    for pos in [
        pos2((h.body.left() + first.x) / 2., h.body.center().y),
        pos2(h.body.center().x, (last.y + h.body.bottom()) / 2.),
    ] {
        assert!(!Rect::from_min_max(first, last).contains(pos));
        for button in [PointerButton::Primary, PointerButton::Secondary] {
            assert!(h.button(pos, button, true).is_none());
            assert!(h.button(pos, button, false).is_none());
        }
    }
    let pos = h.point(3.5, 9.5);
    assert!(h.button(pos, PointerButton::Secondary, true).is_none());
    let edit = h.button(pos, PointerButton::Secondary, false).unwrap();
    assert_eq!(edit, h.grid.edit(2, 3, true));
    assert_eq!(edit["midi"], 62);
    assert_eq!(edit["start"], 0.75);
    let start = h.point(6.5, 9.5);
    assert!(h.button(start, PointerButton::Primary, true).is_none());
    assert!(h.frame(None, vec![Event::PointerMoved(pos)]).is_none());
    assert_eq!(
        h.button(pos, PointerButton::Primary, false),
        h.grid.stroke(2, 6, 3)
    );
}

#[test]
fn macos_editor_steps_pinch_keeps_the_accent_on_the_same_pad() {
    let mut h = Harness::new();
    let pos = h.point(3.5, 9.5);
    let fit = h.view();
    assert!(
        h.frame(None, vec![Event::PointerMoved(pos), Event::Zoom(0.8)])
            .is_none()
    );
    assert!(h.view().x.visible > fit.x.visible && h.view().y.visible > fit.y.visible);
    assert!(h.point(3.5, 9.5).distance(pos) < 0.1);
    assert!(h.button(pos, PointerButton::Secondary, true).is_none());
    assert_eq!(
        h.button(pos, PointerButton::Secondary, false),
        Some(h.grid.edit(2, 3, true))
    );
}

#[test]
fn step_zoom_wheel_and_full_width_handle_keep_their_anchors_without_edits() {
    let mut h = Harness::new();
    let fit = h.view();
    let pivot = h.point(5., 3.);
    assert!(h.frame(None, vec![Event::PointerMoved(pivot)]).is_none());
    let wheel = Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0., -96.),
        phase: TouchPhase::Move,
        modifiers: Modifiers::CTRL,
    };
    assert!(
        h.frame(None, vec![Event::ModifiersChanged(Modifiers::CTRL), wheel])
            .is_none()
    );
    let zoomed = h.view();
    assert!(zoomed.x.visible > fit.x.total);
    assert_eq!(zoomed.y, fit.y);
    assert!(h.point(5., 3.).distance(pivot) < 0.1);
    assert!(
        h.frame(None, vec![Event::ModifiersChanged(Modifiers::NONE)])
            .is_none()
    );
    h.navigate(Command::Fit);
    let handle = h.body.right_bottom() + vec2(-3., zoom::BAR * 0.5);
    let dragged = handle + vec2(48., 0.);
    assert!(h.button(handle, PointerButton::Primary, true).is_none());
    assert!(h.frame(None, vec![Event::PointerMoved(dragged)]).is_none());
    assert!(h.button(dragged, PointerButton::Primary, false).is_none());
    let after = h.view();
    assert!(after.x.visible > fit.x.total);
    assert!(after.x.offset.abs() < 0.001);
    assert_eq!(after.y, fit.y);
}
