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

fn title_fill(out: &FullOutput, pos: Pos2, side: f32) -> Option<Color32> {
    fn find(shape: &Shape, pos: Pos2, side: f32) -> Option<Color32> {
        match shape {
            Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, pos, side)),
            Shape::Rect(r)
                if r.rect.contains(pos) && (r.rect.size() - Vec2::splat(side)).length() < 0.1 =>
            {
                Some(r.fill)
            }
            _ => None,
        }
    }
    out.shapes
        .iter()
        .filter(|s| s.clip_rect.contains(pos))
        .find_map(|s| find(&s.shape, pos, side))
}

#[test]
fn window_title_buttons_in_messages_highlight_toggle_close_and_allow_dragging() {
    let ctx = Context::default();
    let mut theme = Theme {
        interface_animations: false,
        ..Theme::default()
    };
    theme.semantic.hover = Some(Color32::from_rgb(16, 113, 145));
    theme.apply(&ctx);
    let mut messages = crate::notifications::Notifications::default();
    let mut draw = |events| {
        frame(&ctx, events, |ui| {
            messages.history(ui, &theme, false);
            ui.response()
        })
        .1
    };
    let labels = |out: &FullOutput, label: &str| {
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let launcher = labels(&draw(vec![]), "Messages")[0];
    draw(vec![Event::PointerMoved(launcher), button(launcher, true)]);
    draw(vec![button(launcher, false)]);
    draw(vec![]);
    let idle = draw(vec![]);
    let id = Id::new("notification-history");
    let title = || ctx.read_response(id.with("__title_click")).unwrap().rect;
    let side = ctx.global_style().spacing.icon_width;
    let expanded = title();
    let collapse = expanded.left_center() - Vec2::X * (side / 2.);
    let close = expanded.right_center() + Vec2::X * (side / 2.);
    let body_visible = |out: &FullOutput| !labels(out, "Recent messages").is_empty();
    assert!(body_visible(&idle));
    for (pos, other, color) in [
        (collapse, close, theme.color(State::Hover)),
        (close, collapse, Color32::from_rgb(209, 25, 43)),
    ] {
        assert_eq!(title_fill(&idle, pos, side), None);
        let hover = draw(vec![Event::PointerMoved(pos)]);
        assert_eq!(title_fill(&hover, pos, side), Some(color));
        assert_eq!(title_fill(&hover, other, side), None);
        let left = draw(vec![Event::PointerMoved(expanded.center())]);
        assert_eq!(title_fill(&left, pos, side), None);
        assert_eq!(title(), expanded);
        assert!(body_visible(&hover) && body_visible(&left));
    }
    for was_open in [true, false] {
        let pos = title().left_center() - Vec2::X * (side / 2.);
        let hover = draw(vec![Event::PointerMoved(pos)]);
        assert_eq!(
            title_fill(&hover, pos, side),
            Some(theme.color(State::Hover))
        );
        let down = draw(vec![button(pos, true)]);
        assert_eq!(
            title_fill(&down, pos, side),
            Some(theme.color(State::Pressed))
        );
        assert_eq!(body_visible(&down), was_open);
        draw(vec![button(pos, false)]);
        for _ in 0..2 {
            assert_eq!(body_visible(&draw(vec![])), !was_open);
        }
    }
    let before = title();
    let start = before.center();
    let end = start + vec2(48., 32.);
    draw(vec![Event::PointerMoved(start), button(start, true)]);
    draw(vec![Event::PointerMoved(end)]);
    draw(vec![button(end, false)]);
    let after = title();
    assert!(after.left() > before.left() && after.top() > before.top());
    assert!(body_visible(&draw(vec![])));

    let close = title().right_center() + Vec2::X * (side / 2.);
    let down = draw(vec![Event::PointerMoved(close), button(close, true)]);
    assert!(body_visible(&down));
    assert_eq!(
        title_fill(&down, close, side),
        Some(Color32::from_rgb(165, 14, 30))
    );
    draw(vec![button(close, false)]);
    for _ in 0..2 {
        let closed = draw(vec![]);
        assert_eq!(labels(&closed, "Messages").len(), 1);
        assert!(!body_visible(&closed));
        assert_eq!(title_fill(&closed, close, side), None);
    }
}

#[test]
fn window_title_buttons_ignore_focus_loss_and_covered_or_disabled_close() {
    let ctx = Context::default();
    Theme::default().apply(&ctx);
    let id = Id::new("dialog");
    let mut open = true;
    let mut draw = |events, enabled, cover: Option<Pos2>| {
        frame(&ctx, events, |ui| {
            let shown = Window::new("Dialog")
                .id(id)
                .open(&mut open)
                .enabled(enabled)
                .drag_area(WindowDrag::TitleBar)
                .collapsible(false)
                .fade_in(false)
                .default_pos(pos2(80., 80.))
                .show(ui.ctx(), |ui| {
                    if let Some(pos) = cover {
                        Popup::new(Id::new("popup"), ctx.clone(), pos, ui.layer_id())
                            .show(|ui| ui.set_min_size(vec2(80., 50.)));
                    }
                    ui.label("Content");
                });
            shown.unwrap().response
        })
        .1
    };
    for _ in 0..3 {
        draw(vec![], true, None);
    }
    let title = ctx.read_response(id.with("__title_click")).unwrap().rect;
    let side = ctx.global_style().spacing.icon_width;
    let pos = title.right_center() + Vec2::X * (side / 2.);
    let hover = |out: &FullOutput| title_fill(out, pos, side);
    assert!(hover(&draw(vec![Event::PointerMoved(pos)], true, None)).is_some());
    let close = ctx
        .interaction_snapshot(|s| s.hovered.clone())
        .into_iter()
        .filter_map(|id| ctx.read_response(id))
        .find(|r| r.sense == Sense::click() && r.rect.contains(pos))
        .unwrap();
    ctx.memory_mut(|m| m.request_focus(close.id));
    assert_eq!(
        hover(&draw(vec![Event::PointerMoved(title.center())], true, None)),
        None
    );
    assert!(close.has_focus());
    assert!(hover(&draw(vec![Event::PointerMoved(pos)], true, None)).is_some());
    assert!(close.has_focus());
    assert_eq!(
        hover(&draw(vec![Event::WindowFocused(false)], true, None)),
        None
    );
    assert_eq!(
        hover(&draw(vec![Event::PointerMoved(pos)], false, None)),
        None
    );
    let cover = Some(pos - vec2(20., 18.));
    draw(vec![], true, cover);
    draw(vec![], true, cover);
    assert_eq!(
        hover(&draw(vec![Event::PointerMoved(pos)], true, cover)),
        None
    );
    assert_eq!(ctx.layer_id_at(pos).unwrap().order, Order::Foreground);
    assert!(open);
}
