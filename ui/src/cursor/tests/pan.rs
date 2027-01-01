use super::*;
use crate::{zoom, zoom_bindings};

struct Canvas {
    ctx: Context,
    desktop: Desktop,
    viewport: ViewportId,
    hover: Option<Kind>,
    axes: [zoom::Axis; 2],
}

impl Canvas {
    fn new() -> Self {
        let mut desktop = Desktop::default();
        desktop.theme.cursor.color = Some([57, 132, 195]);
        Self {
            ctx: Context::default(),
            desktop,
            viewport: ViewportId::ROOT,
            hover: None,
            axes: [zoom::Axis {
                total: 100.,
                visible: 50.,
                offset: 10.,
                min_visible: 1.,
                default_visible: 50.,
            }; 2],
        }
    }

    fn frame(&mut self, event: Event, expected: Option<Kind>, icon: CursorIcon) {
        let settings = &self.desktop.theme.cursor;
        let [x, y] = &mut self.axes;
        let mut sprite = None;
        let mut out = frame_output(&self.ctx, settings, self.viewport, 1., event, |ui| {
            zoom_bindings::prepare(ui.ctx(), &self.desktop);
            zoom::navigate(
                ui,
                Id::new("canvas"),
                "arrangement",
                CANVAS,
                x,
                y,
                zoom::Kind::Axes,
                None,
                &self.desktop.theme.base,
            );
            if let Some(kind) = self.hover {
                mark(ui, CANVAS, kind);
            }
            sprite = expected.map(|kind| settings.sprite(ui.ctx(), kind, [0; 3]));
        });
        out.textures_delta.clear();
        let platform = out.platform_output;
        if self.viewport != ViewportId::ROOT
            && let Some(sprite) = &sprite
        {
            assert_eq!(platform.cursor_icon, CursorIcon::None);
            assert!(platform.cursor_image.is_none());
            let texture = sprite.texture.get().unwrap().id();
            assert!(
                out.shapes.iter().any(|s| {
                    matches!(&s.shape, Shape::Mesh(mesh) if mesh.texture_id == texture)
                })
            );
        } else {
            assert_eq!(platform.cursor_icon, icon);
            assert_eq!(platform.cursor_image, sprite.map(|s| s.image.clone()));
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

#[test]
fn captured_pan_keeps_move_at_limits_and_restores_hover_on_release() {
    for viewport in [ViewportId::ROOT, ViewportId::from_hash_of("detached")] {
        let mut canvas = Canvas::new();
        canvas.viewport = viewport;
        let start = CANVAS.center();
        let hover = Some(Kind::Select);
        canvas.frame(Event::PointerMoved(start), hover, CursorIcon::Default);
        let press = button(start, PointerButton::Middle, true);
        canvas.frame(press, Some(Kind::Move), CursorIcon::Grabbing);
        for (dx, offset) in [(0., 10.), (19., 5.), (38., 0.), (57., 0.), (101., 0.)] {
            let moved = Event::PointerMoved(start + vec2(dx, 0.));
            canvas.frame(moved, Some(Kind::Move), CursorIcon::Grabbing);
            assert!((canvas.axes[0].offset - offset).abs() < 0.001);
        }
        let end = start + vec2(19., 0.);
        let release = button(end, PointerButton::Middle, false);
        canvas.frame(release, hover, CursorIcon::Default);
        assert!((canvas.axes[0].offset - 5.).abs() < 0.001);
        canvas.frame(Event::PointerMoved(end), hover, CursorIcon::Default);
    }
}

#[test]
fn cancelled_pan_yields_immediately_and_cannot_restart_while_held() {
    for cancel in [
        None,
        Some(Event::WindowFocused(false)),
        Some(Event::PointerGone),
    ] {
        let mut canvas = Canvas::new();
        let start = CANVAS.center();
        let hover = Some(Kind::Pencil);
        canvas.hover = hover;
        canvas.frame(Event::PointerMoved(start), hover, CursorIcon::Crosshair);
        let press = button(start, PointerButton::Middle, true);
        canvas.frame(press, Some(Kind::Move), CursorIcon::Grabbing);
        let moved = Event::PointerMoved(start + vec2(57., 0.));
        canvas.frame(moved.clone(), Some(Kind::Move), CursorIcon::Grabbing);
        if let Some(event) = cancel {
            canvas.frame(event, None, CursorIcon::Default);
        } else {
            // A repositioned view invalidates the capture even with the button down.
            canvas.axes[0].offset = 7.;
            canvas.frame(moved, hover, CursorIcon::Crosshair);
        }
        let stopped = canvas.axes;
        canvas.frame(Event::PointerMoved(start), hover, CursorIcon::Crosshair);
        let release = button(start, PointerButton::Middle, false);
        canvas.frame(release, hover, CursorIcon::Crosshair);
        assert_eq!(canvas.axes, stopped);
    }
}

#[test]
fn pan_follows_the_bound_button_and_keeps_native_fallback() {
    let mut canvas = Canvas::new();
    canvas.desktop.zoom_bindings.clear();
    // A move mark alone cannot claim an unrelated middle press.
    canvas.hover = Some(Kind::Move);
    let pos = CANVAS.center();
    canvas.frame(Event::PointerMoved(pos), Some(Kind::Move), CursorIcon::Grab);
    let middle = |pressed| button(pos, PointerButton::Middle, pressed);
    canvas.frame(middle(true), None, CursorIcon::Default);
    canvas.frame(middle(false), Some(Kind::Move), CursorIcon::Grab);

    canvas.desktop.zoom_bindings = serde_json::from_value(json!([
        {"key": "drag_right", "command": "view.pan"}
    ]))
    .unwrap();
    canvas.desktop.theme.cursor.enabled = false;
    let right = |pressed| button(pos, PointerButton::Secondary, pressed);
    canvas.frame(right(true), None, CursorIcon::Grabbing);
    canvas.frame(
        Event::PointerMoved(pos + vec2(19., 0.)),
        None,
        CursorIcon::Grabbing,
    );
    canvas.frame(right(false), None, CursorIcon::Grab);
}

#[test]
fn pan_release_uses_the_scrollbar_grip_under_the_final_view() {
    let mut canvas = Canvas::new();
    let start = CANVAS.center();
    canvas.frame(
        Event::PointerMoved(start),
        Some(Kind::Select),
        CursorIcon::Default,
    );
    let press = button(start, PointerButton::Middle, true);
    canvas.frame(press, Some(Kind::Move), CursorIcon::Grabbing);
    // The final delta moves the leading grip under a point formerly on the thumb.
    let end = CANVAS.left_bottom() + vec2(43., zoom::BAR * 0.5);
    let release = button(end, PointerButton::Middle, false);
    canvas.frame(release, Some(Kind::Stretch), CursorIcon::ResizeHorizontal);
    canvas.frame(
        Event::PointerMoved(end),
        Some(Kind::Stretch),
        CursorIcon::ResizeHorizontal,
    );
}
