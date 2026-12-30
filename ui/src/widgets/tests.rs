use super::*;
use crate::layout::Panel;
use crate::theme::{Appearance, State};
use egui::*;

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn painted_control_uses_native_focus_activation_and_disabled_state() {
    let ctx = Context::default();
    let theme = Appearance::from_json(
        r#"{
        "semantic":{"focus":[255,211,7,255],"selected":[40,55,63,255]},
        "components":{"controls":{"radius":9}},
        "panel_overrides":{"transport":{"text":[211,215,230,255]}}
    }"#,
    )
    .unwrap()
    .for_panel(Panel::Transport);
    theme.apply(&ctx);
    let id = Id::new("toggle");
    let frame = |enabled, events| {
        let mut clicked = false;
        let mut out = ctx.run_ui(
            RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                clicked |= ui
                    .add_enabled(
                        enabled,
                        Control::new(&theme, "Choice").id(id).selected(true),
                    )
                    .clicked();
            },
        );
        out.textures_delta.clear();
        (out, clicked)
    };
    frame(true, vec![]);
    ctx.memory_mut(|m| m.request_focus(id));
    let (out, clicked) = frame(true, vec![key(Key::Enter)]);
    assert!(clicked);
    assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r)
        if r.fill == theme.color(State::Selected)
        && r.stroke.color == theme.color(State::Focus)
        && r.corner_radius.nw == 9)));
    assert!(out.shapes.iter().any(|s| matches!(&s.shape, Shape::Text(t)
        if t.galley.text() == "Choice" && t.fallback_color == theme.text)));
    assert!(!frame(false, vec![key(Key::Space)]).1);
}

#[test]
fn text_field_keeps_native_paste_selection_and_ime() {
    let ctx = Context::default();
    let id = Id::new("edit");
    let mut text = String::new();
    let mut frame = |events| {
        let mut out = ctx.run_ui(
            RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                text_field(ui, TextEdit::singleline(&mut text).id(id));
            },
        );
        out.textures_delta.clear();
        text.clone()
    };
    frame(vec![]);
    ctx.memory_mut(|m| m.request_focus(id));
    assert_eq!(frame(vec![Event::Paste("Verse ".into())]), "Verse ");
    frame(vec![Event::Ime(ImeEvent::Preedit {
        text: "bridge".into(),
        active_range_chars: None,
    })]);
    assert_eq!(
        frame(vec![Event::Ime(ImeEvent::Commit("Bridge".into()))]),
        "Verse Bridge"
    );
}

#[test]
fn number_drags_stage_edits_until_release() {
    let ctx = Context::default();
    let frame = |events| {
        let mut result = None;
        let mut rect = Rect::NOTHING;
        let mut out = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                rect = ui
                    .scope(|ui| {
                        result = number(ui, 100., 20.0..=400., 0.25, 2, " BPM");
                    })
                    .response
                    .rect;
            },
        );
        out.textures_delta.clear();
        (rect.center(), result)
    };
    let start = frame(vec![]).0;
    let end = start + vec2(30., 0.);
    let pointer = |pos, pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                pressed,
                button: PointerButton::Primary,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    assert_eq!(frame(pointer(start, true)).1, None);
    assert_eq!(frame(vec![Event::PointerMoved(end)]).1, None);
    assert!(frame(pointer(end, false)).1.is_some_and(|n| n > 100.));
    assert_eq!(frame(vec![]).1, None);
}

#[test]
fn number_focus_preserves_hidden_digits_and_does_not_resubmit_a_rejected_value() {
    let ctx = Context::default();
    let original = 123.456789;
    let frame = |value, events| {
        let mut result = None;
        let mut id = Id::NULL;
        let mut out = ctx.run_ui(
            RawInput {
                events,
                focused: true,
                ..Default::default()
            },
            |ui| {
                id = ui.next_auto_id();
                result = number(ui, value, 20.0..=400., 0.25, 2, " BPM");
            },
        );
        out.textures_delta.clear();
        (id, result)
    };
    let id = frame(original, vec![]).0;
    for confirmed in [original, 120.] {
        ctx.memory_mut(|m| m.request_focus(id));
        assert_eq!(frame(original, vec![]).1, None);
        assert_eq!(frame(confirmed, vec![key(Key::Enter)]).1, None);
        assert_eq!(frame(confirmed, vec![]).1, None);
    }
    ctx.memory_mut(|m| m.request_focus(id));
    assert_eq!(frame(original, vec![]).1, None);
    assert_eq!(frame(original, vec![Event::Text("130.125".into())]).1, None);
    assert_eq!(frame(original, vec![Event::WindowFocused(false)]).1, None);
    assert_eq!(frame(original, vec![]).1, None);
    assert_eq!(frame(original, vec![key(Key::Enter)]).1, None);
}
