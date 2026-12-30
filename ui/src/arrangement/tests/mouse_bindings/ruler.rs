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

fn menu_point(h: &mut Harness, label: &str) -> Pos2 {
    for _ in 0..2 {
        assert_eq!(h.frame(vec![]), None);
    }
    h.labels.iter().find(|(text, _)| text == label).unwrap().1
}

fn custom_deselect(d: &mut crate::Desktop) {
    d.mouse_bindings
        .iter_mut()
        .find(|b| b.id == "arrangement-ruler")
        .unwrap()
        .command = Action::Deselect.id().into();
}

#[test]
fn ruler_defaults_reset_without_changing_selection_or_loop_switch() {
    for fl in [false, true] {
        for selected in [false, true] {
            let mut h = Harness::new(false);
            if fl {
                h.desktop.mouse_bindings = h.desktop.keymaps.switch_mouse("fl_studio").unwrap();
            }
            if !selected {
                h.status.clip = None;
            }
            h.status.looping = selected;
            h.status.loop_start = 1.;
            h.status.loop_end = 5.;
            h.frame(vec![]);
            let at = ruler(&h, 4.);
            assert_eq!(h.click(at, Primary, Modifiers::NONE), None);
            assert_eq!(
                h.click(at, Primary, Modifiers::NONE),
                Some(crate::actions::reset_loop_range())
            );
            assert_eq!(h.click(at, Secondary, Modifiers::NONE), None);
            menu_point(&mut h, "Reset loop range");
            assert_eq!(
                mouse::ruler_hint(&h.ctx, Action::ResetLoopRange, String::new()),
                "double_left"
            );
            assert!(mouse::ruler_hint(&h.ctx, Action::Deselect, String::new()).is_empty());
        }
    }
}

#[test]
fn ruler_handoff_keeps_one_region_in_project_and_clip_coordinates() {
    use crate::preview;
    for piano in [false, true] {
        let mut h = Harness::new(piano);
        h.status.looping = true;
        h.status.loop_start = 4.;
        h.status.loop_end = 6.;
        let region = |h: &Harness| {
            let mut regions = h.rectangles.iter().filter(|(r, fill)| {
                *fill == h.theme.accent.gamma_multiply(0.12) && (r.height() - 22.).abs() < 0.1
            });
            let rect = regions.next().expect("Missing loop region").0;
            assert!(
                regions.next().is_none(),
                "The previous range is still visible"
            );
            rect
        };
        let point = |h: &Harness, beat| {
            if piano {
                h.point(beat - 4., 10.)
            } else {
                ruler(h, beat)
            }
        };
        let from = point(&h, 7.);
        let to = point(&h, 5.);
        assert_eq!(h.button(from, true), None);
        let original = region(&h);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        let moved = region(&h);
        assert_ne!(original, moved);
        assert!((moved.left() - to.x).abs() < 1. && (moved.right() - from.x).abs() < 1.);
        let command = h.button(to, false).unwrap();
        assert_eq!(
            command,
            json!({"op":"set_transport","loop_start":5.0,"loop_end":7.0})
        );
        assert_eq!(region(&h), moved);
        let ticket = preview::dispatch(&h.ctx, Some(&command)).unwrap();
        for i in 0..12 {
            if i == 5 {
                preview::reply(
                    &h.ctx,
                    ticket,
                    &json!({"ok":true,"result":{"status":{"loop_start":5.0,"loop_end":7.0}}}),
                );
            }
            assert_eq!(h.frame(vec![]), None);
            assert_eq!(region(&h), moved);
        }
        h.status.loop_start = 5.;
        h.status.loop_end = 7.;
        preview::status(&h.ctx);
        assert_eq!(h.frame(vec![]), None);
        assert_eq!(region(&h), moved);
        assert_eq!(h.button(from, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        assert_eq!(h.button(to, false), None);
        let other = point(&h, 4.5);
        assert_eq!(h.button(from, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(other)]), None);
        assert_ne!(region(&h), moved);
        assert_eq!(h.frame(vec![Event::WindowFocused(false)]), None);
        assert_eq!(h.button(other, false), None);
        assert_eq!(region(&h), moved);
    }
}

#[test]
fn ruler_loop_only_explains_disabled_deselect_and_resets_only_on_request() {
    for detached in [false, true] {
        let mut h = Harness::in_window(false, detached);
        custom_deselect(&mut h.desktop);
        h.doc
            .project
            .as_mut()
            .unwrap()
            .sections
            .push((2, "Pulse".into()));
        h.status.clip = None;
        h.status.looping = true;
        h.status.loop_start = 3.;
        h.status.loop_end = 8.;
        h.desktop.mouse_bindings.push(crate::actions::Binding {
            key: "shift+left".into(),
            command: Action::ResetLoopRange.id().into(),
            when: "mouseTarget == arrangement_ruler".into(),
            ..Default::default()
        });
        h.frame(vec![]);
        // The section strip sits above the beat ruler in this layout.
        let at = ruler(&h, 5.) + vec2(0., 22.);
        for _ in 0..2 {
            assert_eq!(h.click(at, Primary, Modifiers::NONE).unwrap()["op"], "seek");
        }
        assert_eq!(h.click(at, Secondary, Modifiers::NONE), None);
        let disabled = menu_point(&mut h, "Deselect clip");
        assert!(
            h.labels
                .iter()
                .any(|(s, _)| s == "Only a loop range is set. No clip is selected.")
        );
        assert!(mouse::ruler_hint(&h.ctx, Action::Deselect, String::new()).is_empty());
        assert!(h.labels.iter().any(|(s, _)| s == "shift+left"));
        assert_eq!(h.frame(vec![Event::PointerMoved(disabled)]), None);
        assert_eq!(h.click(disabled, Primary, Modifiers::NONE), None);
        if !h.menu_open {
            // Let the dismissed popup leave the hit-test layer before reopening it.
            assert_eq!(h.frame(vec![Event::PointerMoved(at)]), None);
            assert_eq!(h.click(at, Secondary, Modifiers::NONE), None);
        }
        assert_eq!(
            h.choose("Reset loop range"),
            json!({"op":"set_transport","loop_start":0,"loop_end":0})
        );
        assert_eq!(h.frame(vec![]), None);
    }
}

#[test]
fn ruler_reset_and_deselect_resolve_independent_user_bindings() {
    let (doc, state) = document();
    let mut studio = crate::Studio {
        state,
        ..Default::default()
    };
    let ctx = Context::default();
    let reset = Action::ResetLoopRange;
    let deselect = Action::Deselect;
    assert_eq!(
        crate::actions::resolve("velto.reset_loop_range"),
        Some(reset)
    );
    assert!(!studio.desktop.keys.iter().any(|b| b.command == reset.id()));
    studio.desktop.keys = serde_json::from_value(json!([
        {"key":"ctrl+k j","command":reset.id(),"when":"arrangementFocus"},
        {"key":"shift+y","command":deselect.id(),"when":"arrangementFocus"}
    ]))
    .unwrap();
    studio.desktop = crate::Desktop::load(json!(studio.desktop)).unwrap();
    let hints = |s: &crate::Studio| {
        let view = crate::actions::context(
            &ctx,
            &doc,
            &s.state,
            "arrangement",
            "main",
            &s.canvas,
            &s.desktop,
        );
        s.extensions.shortcuts(&s.desktop, &view, &vec![]).0.hints()
    };
    assert_eq!(hints(&studio).action(deselect), "shift+y");
    studio.state.clip = None;
    studio.state.loop_end = 5.;
    assert!(hints(&studio).action(deselect).is_empty());
    assert_eq!(hints(&studio).action(reset), "ctrl+k j");
    assert_eq!(
        studio.execute(reset, &doc, &ctx),
        Some(json!({"op":"set_transport","loop_start":0,"loop_end":0}))
    );
    studio.desktop.keys.clear();
    studio.desktop = crate::Desktop::load(json!(studio.desktop)).unwrap();
    assert!(hints(&studio).action(reset).is_empty());
}

#[test]
fn ruler_checks_the_live_clip_including_remote_changes_while_the_menu_is_open() {
    let mut h = Harness::new(false);
    custom_deselect(&mut h.desktop);
    let at = ruler(&h, 5.);
    h.status.clip = None;
    assert_eq!(h.click(at, Secondary, Modifiers::NONE), None);
    menu_point(&mut h, "Deselect clip");
    assert!(mouse::ruler_hint(&h.ctx, Action::Deselect, String::new()).is_empty());
    assert!(h.labels.iter().any(|(s, _)| s == "Reset loop range"));
    h.status.clip = Some("missing".into());
    assert!(!h.canvas.clip_selection(&h.doc, &h.status).can_deselect());
    assert_eq!(h.canvas.deselect_clip(&h.doc, &h.status), None);
    h.status.clip = Some("a".into());
    h.status.loop_start = 1.;
    menu_point(&mut h, "Deselect clip");
    assert_eq!(
        mouse::ruler_hint(&h.ctx, Action::Deselect, String::new()),
        "double_left"
    );
    h.desktop.mouse_bindings.clear();
    menu_point(&mut h, "Deselect clip");
    assert!(mouse::ruler_hint(&h.ctx, Action::Deselect, String::new()).is_empty());
    assert_eq!(
        h.choose("Deselect clip"),
        json!({"op":"select","track":"keys"})
    );
    h.status.clip = None;
    assert_eq!(h.frame(vec![]), None);
    assert!(!h.canvas.clip_selection(&h.doc, &h.status).can_deselect());
}

#[test]
fn ruler_clears_a_current_multi_track_marquee_locally_once() {
    for menu in [false, true] {
        let mut h = Harness::new(false);
        custom_deselect(&mut h.desktop);
        h.status.clip = None;
        let tracks = &mut h.doc.project.as_mut().unwrap().tracks;
        let mut other = tracks[0].clips[0].clone();
        other.uid = "other:a".into();
        tracks[1].clips.push(other);
        let from = h.point(3.75, 50.);
        let to = h.point(5., 113.);
        assert_eq!(h.button(from, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        assert_eq!(h.button(to, false), None);
        assert_eq!(
            h.canvas.context(&h.doc, &h.status)["clip_uids"],
            json!(["test-clip", "other:a"])
        );
        let at = ruler(&h, 4.);
        assert!(h.canvas.clip_selection(&h.doc, &h.status).can_deselect());
        let mut newer = h.doc.clone();
        newer.revision += 1;
        assert!(!h.canvas.clip_selection(&newer, &h.status).can_deselect());
        if menu {
            assert_eq!(h.click(at, Secondary, Modifiers::NONE), None);
            let item = menu_point(&mut h, "Deselect clip");
            assert_eq!(h.frame(vec![Event::PointerMoved(item)]), None);
            assert_eq!(h.click(item, Primary, Modifiers::NONE), None);
        } else {
            assert_eq!(h.click(at, Primary, Modifiers::NONE), None);
            assert!(h.canvas.marquee.is_some());
            assert_eq!(h.click(at, Primary, Modifiers::NONE), None);
        }
        assert!(h.canvas.marquee.is_none());
        assert!(!h.canvas.clip_selection(&h.doc, &h.status).can_deselect());
        for _ in 0..30 {
            assert_eq!(h.frame(vec![]), None);
        }
    }
}

#[test]
fn ruler_single_click_seeks_drag_loops_and_double_click_only_resets() {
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
        Some(crate::actions::reset_loop_range())
    );
    assert!(h.canvas.selected_note(&h.doc, &h.status).is_some());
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
        assert!(mouse::ruler_hint(&h.ctx, Action::Deselect, String::new()).is_empty());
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
        row.command = Action::Deselect.id().into();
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
    custom_deselect(&mut studio.desktop);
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
                    assert!(class == ViewportClass::EmbeddedWindow);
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
    assert_eq!(
        mouse::ruler_hint(&ctx, Action::Deselect, String::new()),
        "double_left"
    );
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
