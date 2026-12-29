//! In-memory ruler gestures. No session or native viewport is needed.
use super::*;
use crate::layout::{Op, Panel};

fn ruler(h: &Harness, beat: f32) -> Pos2 {
    let scale = h.canvas.curve_ruler.unwrap();
    pos2(
        lerp(scale.left..=scale.right, beat / 16.),
        h.viewport.top() + 12.,
    )
}

#[test]
fn ruler_single_click_seeks_drag_loops_and_double_click_only_deselects() {
    let mut h = Harness::new(false);
    let at = ruler(&h, 6.5);
    h.canvas.select_all(&h.doc, &h.status);
    assert_eq!(h.click(at, Primary, Modifiers::NONE), None);
    let seek = (0..60).find_map(|_| h.frame(vec![])).unwrap();
    assert_eq!(seek["op"], "seek");
    assert!((seek["beat"].as_f64().unwrap() - 6.5).abs() < 1e-5);
    assert!(h.canvas.selected_note(&h.doc, &h.status).is_some());
    assert_eq!(h.click(at, Primary, Modifiers::NONE), None);
    assert_eq!(
        h.drag(at, ruler(&h, 3.)),
        json!({"op":"set_transport","loop_start":3.0,"loop_end":6.5})
    );
    assert_eq!(h.click(at, Primary, Modifiers::NONE), None);
    assert_eq!(
        h.click(at, Primary, Modifiers::NONE),
        Some(json!({"op":"select","track":"keys"}))
    );
    assert!(h.canvas.selected_note(&h.doc, &h.status).is_none());
    for _ in 0..30 {
        assert_eq!(h.frame(vec![]), None);
    }
}

#[test]
fn ruler_pending_seek_is_cancelled_by_focus_loss_or_revision_change() {
    for blur in [true, false] {
        let mut h = Harness::new(false);
        let at = ruler(&h, 5.);
        assert_eq!(h.click(at, Primary, Modifiers::NONE), None);
        if blur {
            assert_eq!(h.frame(vec![Event::WindowFocused(false)]), None);
        } else {
            h.doc.revision += 1;
        }
        for _ in 0..30 {
            assert_eq!(h.frame(vec![]), None);
        }
    }
}

#[test]
fn ruler_menu_survives_clearing_and_a_rebound_button_owns_its_release() {
    for detached in [false, true] {
        let mut h = Harness::in_window(false, detached);
        h.desktop.mouse_bindings.clear();
        h.desktop = crate::Desktop::load(json!(h.desktop)).unwrap();
        let at = ruler(&h, 4.);
        for _ in 0..2 {
            assert_eq!(h.click(at, Primary, Modifiers::NONE).unwrap()["op"], "seek");
        }
        h.canvas.select_all(&h.doc, &h.status);
        assert_eq!(h.click(at, Secondary, Modifiers::NONE), None);
        assert!(h.canvas.selected_note(&h.doc, &h.status).is_some());
        assert!(mouse::ruler_hint(&h.ctx, String::new()).is_empty());
        assert_eq!(
            h.choose("Deselect clip"),
            json!({"op":"select","track":"keys"})
        );
        assert!(h.canvas.selected_note(&h.doc, &h.status).is_none());

        let mut h = Harness::in_window(false, detached);
        let row = h
            .desktop
            .mouse_bindings
            .iter_mut()
            .find(|b| b.id == "arrangement-ruler")
            .unwrap();
        row.key = "alt+double_right".into();
        row.when = "mouseTarget == arrangement_ruler && window == detached:arrangement".into();
        h.desktop = crate::Desktop::load(json!(h.desktop)).unwrap();
        assert_eq!(h.click(at, Primary, Modifiers::NONE).unwrap()["op"], "seek");
        assert_eq!(h.click(at, Secondary, Modifiers::ALT), None);
        assert_eq!(h.menu_open, !detached);
        if detached {
            assert_eq!(
                h.click(at, Secondary, Modifiers::ALT),
                Some(json!({"op":"select","track":"keys"}))
            );
            assert!(!h.menu_open);
        }
    }
}

#[test]
fn ruler_actions_follow_the_embedded_window_even_with_piano_focus() {
    let (doc, state) = document();
    let mut studio = crate::Studio {
        state,
        ..Default::default()
    };
    studio
        .desktop
        .workspace
        .apply(Op::Detach(Panel::Arrangement));
    studio.focus = Some(Panel::Piano);
    let ctx = Context::default();
    ctx.set_embed_viewports(true);
    let frame = |studio: &mut crate::Studio, events| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 720.))),
            events,
            ..Default::default()
        };
        let mut point = Pos2::ZERO;
        let mut request = None;
        let mut output = ctx.run_ui(input, |ui| {
            studio.views.clear();
            let mut action = studio.shortcut(ui.ctx(), &doc, Panel::Piano, "main");
            ui.ctx().show_viewport_immediate(
                Panel::Arrangement.viewport(),
                ViewportBuilder::default().with_inner_size([860., 340.]),
                |child, class| {
                    assert_eq!(class, ViewportClass::EmbeddedWindow);
                    let top = child.available_rect_before_wrap().top();
                    request = studio.panel(child, Panel::Arrangement, &doc, &mut action);
                    let scale = studio.canvas.curve_ruler.unwrap();
                    point = pos2((scale.left + scale.right) * 0.5, top + 12.);
                },
            );
            if let Some(action) = action {
                assert!(request.is_none());
                request = studio.execute(action, &doc, ui.ctx());
            }
        });
        let menu = output.shapes.iter().find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "Deselect clip" => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        });
        output.textures_delta.clear();
        (point, request, menu)
    };
    for _ in 0..3 {
        assert!(frame(&mut studio, vec![]).1.is_none());
    }
    let at = frame(&mut studio, vec![]).0;
    let click = |studio: &mut crate::Studio, mods| {
        assert!(frame(studio, button(at, Primary, true, mods)).1.is_none());
        frame(studio, button(at, Primary, false, mods)).1
    };
    assert_eq!(click(&mut studio, Modifiers::NONE), None);
    assert_eq!(
        click(&mut studio, Modifiers::NONE),
        Some(json!({"op":"select","track":"keys"}))
    );
    for pressed in [true, false] {
        assert_eq!(
            frame(&mut studio, button(at, Secondary, pressed, Modifiers::NONE)).1,
            None
        );
    }
    assert_eq!(mouse::ruler_hint(&ctx, String::new()), "double_left");
    frame(&mut studio, vec![]);
    let item = frame(&mut studio, vec![]).2.unwrap();
    frame(&mut studio, vec![Event::PointerMoved(item)]);
    assert_eq!(
        frame(&mut studio, button(item, Primary, true, Modifiers::NONE)).1,
        None
    );
    assert_eq!(
        frame(&mut studio, button(item, Primary, false, Modifiers::NONE)).1,
        Some(json!({"op":"select","track":"keys"}))
    );
    let row = studio
        .desktop
        .mouse_bindings
        .iter_mut()
        .find(|b| b.id == "arrangement-ruler")
        .unwrap();
    row.key = "shift+left".into();
    row.command = Action::ToggleDraw.id().into();
    row.when = "mouseTarget == arrangement_ruler && window == detached:arrangement && arrangementFocus && !pianoRollFocus && clipSelected".into();
    assert_eq!(click(&mut studio, Modifiers::NONE).unwrap()["op"], "seek");
    assert_eq!(click(&mut studio, Modifiers::SHIFT), None);
    assert_eq!(studio.canvas.tool, Tool::Draw);
    studio.state.clip = None;
    assert_eq!(click(&mut studio, Modifiers::SHIFT).unwrap()["op"], "seek");
    assert_eq!(studio.canvas.tool, Tool::Draw);
}
