//! Exercise actual egui responses and paint commands, without a renderer.
use super::{Appearance, State, Theme};
use crate::widgets::{Control, Icon, close_button, close_button_at, menu};
use egui::*;

fn frame(
    ctx: &Context,
    events: Vec<Event>,
    mut draw: impl FnMut(&mut Ui) -> Response,
) -> (Response, FullOutput) {
    let mut response = None;
    let input = RawInput {
        focused: !events.contains(&Event::WindowFocused(false)),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| response = Some(draw(ui)));
    out.textures_delta.clear();
    (response.unwrap(), out)
}

fn surface(out: &FullOutput, rect: Rect) -> &epaint::RectShape {
    out.shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::Rect(r) if r.rect == rect => Some(r),
            _ => None,
        })
        .expect("Missing button background")
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn hover_and_press_follow_the_palette_and_keep_custom_ink_readable() {
    let light = Theme {
        bg: Color32::from_gray(238),
        panel: Color32::from_gray(250),
        raised: Color32::from_gray(227),
        text: Color32::from_gray(32),
        accent: Color32::from_rgb(15, 84, 146),
        ..Theme::default()
    };
    for mut t in [Theme::default(), light] {
        let mut style = Style::default();
        t.apply_style(&mut style);
        let widgets = &style.visuals.widgets;
        assert_ne!(widgets.hovered.weak_bg_fill, widgets.inactive.weak_bg_fill);
        assert!(widgets.active.bg_fill.intensity() < widgets.hovered.bg_fill.intensity());
        assert_eq!(widgets.hovered.fg_stroke.color, t.text);
        assert_eq!(widgets.active.fg_stroke.color, t.text);
        assert_eq!(widgets.hovered.expansion, 0.);
        t.semantic.hover = Some(t.text);
        t.apply_style(&mut style);
        let hover = style.visuals.widgets.hovered;
        assert_eq!(hover.bg_fill, t.text);
        assert_eq!(
            hover.fg_stroke.color,
            if style.visuals.dark_mode {
                Color32::BLACK
            } else {
                Color32::WHITE
            }
        );
        assert!(t.color(State::Pressed).intensity() < t.text.intensity());
    }
    let t =
        Appearance::from_json(r#"{"semantic":{"hover":[250,250,250,255],"pressed":[0,0,0,255]}}"#)
            .unwrap();
    assert_eq!(t.color(State::Pressed), Color32::BLACK);
    assert_eq!(
        t.interaction_text(t.color(State::Pressed), Color32::BLACK),
        Color32::WHITE
    );
}

#[test]
fn native_buttons_menu_items_and_labels_highlight_without_reflow() {
    let theme = Theme::default();
    for kind in 0..3 {
        let ctx = Context::default();
        theme.apply(&ctx);
        let draw = |ui: &mut Ui| match kind {
            0 => ui.button("Edit"),
            1 => ui.selectable_label(false, "Edit"),
            _ => {
                egui::containers::menu::menu_style(ui.style_mut());
                ui.button("Edit")
            }
        };
        let (idle, _) = frame(&ctx, vec![], draw);
        let pos = idle.rect.center();
        for (event, state) in [
            (Event::PointerMoved(pos), State::Hover),
            (button(pos, true), State::Pressed),
        ] {
            let (r, out) = frame(&ctx, vec![event], draw);
            assert_eq!(r.rect, idle.rect);
            assert!(!r.clicked());
            assert_eq!(surface(&out, r.rect).fill, theme.color(state));
        }
        let (r, out) = frame(&ctx, vec![Event::WindowFocused(false)], draw);
        assert_eq!(r.rect, idle.rect);
        assert!(!r.hovered() && !r.clicked());
        assert_eq!(
            surface(&out, r.rect).fill,
            if kind == 0 {
                theme.raised
            } else {
                Color32::TRANSPARENT
            }
        );
        assert!(!frame(&ctx, vec![button(pos, false)], draw).0.clicked());
    }
}

#[test]
fn painted_tabs_keep_selection_and_focus_and_hover_never_opens_a_menu() {
    let ctx = Context::default();
    let t = Theme::default();
    t.apply(&ctx);
    let tab = |ui: &mut Ui| ui.add(Control::new(&t, "Panel").tab(true));
    let (idle, _) = frame(&ctx, vec![], tab);
    let pos = idle.rect.center();
    let (r, out) = frame(&ctx, vec![Event::PointerMoved(pos)], tab);
    assert_eq!(r.rect, idle.rect);
    assert_eq!(surface(&out, r.rect).fill, t.color(State::Selected));
    ctx.memory_mut(|m| m.request_focus(r.id));
    let (_, out) = frame(&ctx, vec![Event::PointerGone], tab);
    let selected = surface(&out, idle.rect);
    assert_eq!(selected.fill, t.color(State::Selected));
    assert_eq!(selected.stroke.color, t.color(State::Focus));
    let draw = |ui: &mut Ui| menu(ui, Control::new(&t, "Edit"), |_| panic!("Opened on hover"));
    let (idle, _) = frame(&ctx, vec![], draw);
    let (r, out) = frame(&ctx, vec![Event::PointerMoved(idle.rect.center())], draw);
    assert!(!r.clicked() && !Popup::is_any_open(&ctx));
    assert_eq!(surface(&out, r.rect).fill, t.color(State::Hover));
}

#[test]
fn close_buttons_share_red_feedback_and_cancel_without_activation() {
    let t = Theme::default();
    let exact = Rect::from_min_size(pos2(15., 10.), vec2(42., 26.));
    for kind in 0..3 {
        let ctx = Context::default();
        t.apply(&ctx);
        let draw = |ui: &mut Ui| match kind {
            0 => close_button(ui),
            1 => close_button_at(ui, exact),
            _ => ui.add(Control::new(&t, "Hide").icon(Icon::Close).quiet()),
        };
        let (idle, _) = frame(&ctx, vec![], draw);
        assert!(idle.sense.senses_click() && idle.sense.senses_drag());
        if kind == 1 {
            assert_eq!(idle.rect, exact);
        }
        let pos = idle.rect.center();
        let (r, out) = frame(&ctx, vec![Event::PointerMoved(pos)], draw);
        assert_eq!(r.rect, idle.rect);
        assert!(!r.clicked());
        let red = surface(&out, r.rect).fill;
        assert!(red.r() > 180 && red.g() < 55 && red.b() < 55);
        assert_eq!(
            out.shapes
                .iter()
                .filter(|s| matches!(&s.shape, Shape::LineSegment { stroke, .. } if stroke.color == Color32::WHITE))
                .count(),
            2
        );
        for cancel in [
            Event::PointerMoved(idle.rect.right_bottom() + Vec2::splat(20.)),
            Event::PointerGone,
            Event::WindowFocused(false),
            Event::Touch {
                device_id: TouchDeviceId(1),
                id: TouchId(1),
                phase: TouchPhase::Cancel,
                pos,
                force: None,
            },
        ] {
            let (r, out) = frame(&ctx, vec![button(pos, true)], draw);
            assert_eq!(r.rect, idle.rect);
            let pressed = surface(&out, r.rect).fill;
            assert!(pressed.r() < red.r() && pressed.a() == 255);
            let (r, out) = frame(&ctx, vec![cancel], draw);
            assert_eq!(surface(&out, r.rect).fill, Color32::TRANSPARENT);
            assert!(!r.clicked());
            assert!(!frame(&ctx, vec![button(pos, false)], draw).0.clicked());
        }
        frame(&ctx, vec![button(pos, true)], draw);
        assert!(frame(&ctx, vec![button(pos, false)], draw).0.clicked());
        let (r, out) = frame(&ctx, vec![Event::PointerMoved(pos)], |ui| {
            ui.disable();
            draw(ui)
        });
        assert!(!r.enabled() && !r.hovered() && !r.clicked());
        assert_eq!(surface(&out, r.rect).fill, Color32::TRANSPARENT);
        assert!(out.shapes.iter().any(|s| matches!(
            &s.shape, Shape::LineSegment { stroke, .. } if stroke.color.a() < 255
        )));
    }
}

#[test]
fn close_keeps_keyboard_focus_and_rejects_short_releases_outside() {
    let ctx = Context::default();
    let t = Theme::default();
    t.apply(&ctx);
    let (r, _) = frame(&ctx, vec![], close_button);
    let edge = r.rect.right_center();
    frame(&ctx, vec![button(edge - Vec2::X, true)], close_button);
    let (released, _) = frame(&ctx, vec![button(edge + Vec2::X, false)], close_button);
    assert!(!released.clicked());
    ctx.memory_mut(|m| m.request_focus(r.id));
    let (focused, out) = frame(&ctx, vec![Event::PointerGone], close_button);
    assert!(focused.has_focus() && !focused.clicked());
    let rect = surface(&out, focused.rect);
    assert_eq!(rect.fill, Color32::TRANSPARENT);
    assert_eq!(rect.stroke.color, t.color(State::Focus));
    let activate = Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    assert!(frame(&ctx, vec![activate], close_button).0.clicked());
}
