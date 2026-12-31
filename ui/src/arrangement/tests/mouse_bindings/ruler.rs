//! In-memory ruler gestures. No session or native viewport is needed.
use super::*;
use crate::layout::{Op, Panel};

fn ruler(h: &Harness, beat: f32) -> Pos2 {
    let scale = h.canvas.curve_ruler.unwrap();
    let fraction =
        (f64::from(beat) - scale.visible.start) / (scale.visible.end - scale.visible.start);
    pos2(
        lerp(scale.left..=scale.right, fraction as f32),
        h.viewport.top() + 12.,
    )
}

fn band(h: &Harness, beat: f32) -> Pos2 {
    let sections = !h.doc.project.as_ref().unwrap().sections.is_empty();
    let mut p = ruler(h, beat);
    p.y = h.viewport.top() + timeline::arrangement_header(sections) - 6.;
    p
}

fn menu_point(h: &mut Harness, label: &str) -> Pos2 {
    for _ in 0..2 {
        assert_eq!(h.frame(vec![]), None);
    }
    h.labels.iter().find(|(text, _)| text == label).unwrap().1
}

fn custom_deselect(d: &mut crate::Desktop) {
    let row = d
        .mouse_bindings
        .iter_mut()
        .find(|b| b.id == "arrangement-ruler")
        .unwrap();
    row.when = "mouseTarget == arrangement_ruler".into();
    row.command = Action::Deselect.id().into();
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
            let at = band(&h, 4.);
            assert_eq!(h.click(at, Primary, Modifiers::NONE), None);
            assert_eq!(
                h.click(at, Primary, Modifiers::NONE),
                Some(crate::actions::reset_loop_range())
            );
            assert_eq!(h.click(at, Secondary, Modifiers::NONE), None);
            menu_point(&mut h, "Reset loop range");
            assert_eq!(
                mouse::ruler_hint(&h.ctx, Action::ResetLoopRange, String::new(), false),
                "Loop band · double_left"
            );
            assert!(mouse::ruler_hint(&h.ctx, Action::Deselect, String::new(), false).is_empty());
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
            let (alpha, height) = if piano { (0.12, 22.) } else { (0.35, 10.) };
            let mut regions = h.rectangles.iter().filter(|(r, fill)| {
                *fill == h.theme.accent.gamma_multiply(alpha) && (r.height() - height).abs() < 0.1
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
        assert!(mouse::ruler_hint(&h.ctx, Action::Deselect, String::new(), false).is_empty());
        assert!(h.labels.iter().any(|(s, _)| s == "Ruler · shift+left"));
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
    assert!(mouse::ruler_hint(&h.ctx, Action::Deselect, String::new(), false).is_empty());
    assert!(h.labels.iter().any(|(s, _)| s == "Reset loop range"));
    h.status.clip = Some("missing".into());
    assert!(!h.canvas.clip_selection(&h.doc, &h.status).can_deselect());
    assert_eq!(h.canvas.deselect_clip(&h.doc, &h.status), None);
    h.status.clip = Some("a".into());
    h.status.loop_start = 1.;
    menu_point(&mut h, "Deselect clip");
    assert_eq!(
        mouse::ruler_hint(&h.ctx, Action::Deselect, String::new(), false),
        "Ruler · double_left"
    );
    h.desktop.mouse_bindings.clear();
    menu_point(&mut h, "Deselect clip");
    assert!(mouse::ruler_hint(&h.ctx, Action::Deselect, String::new(), false).is_empty());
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
fn ruler_both_rows_seek_on_every_release_and_only_draw_on_drag() {
    for playing in [false, true] {
        for sections in [false, true] {
            let mut h = Harness::in_window(false, playing);
            h.status.playing = playing;
            if sections {
                h.doc
                    .project
                    .as_mut()
                    .unwrap()
                    .sections
                    .push((1, "Pulse".into()));
            }
            h.canvas.select_all(&h.doc, &h.status);
            h.frame(vec![]);
            for offset in if sections { &[0., 22.][..] } else { &[0.][..] } {
                let at = ruler(&h, 6.5) + vec2(0., *offset);
                for beat in [6.5, 6.5, 6.5, 9.25, 5.75] {
                    let pos = ruler(&h, beat) + vec2(0., *offset);
                    assert_eq!(h.button(pos, true), None);
                    let seek = h.button(pos, false).expect("seek on release");
                    assert_eq!(seek["op"], "seek");
                    assert!((seek["beat"].as_f64().unwrap() - f64::from(beat)).abs() < 1e-5);
                }
                let end = ruler(&h, 3.) + vec2(0., *offset);
                assert_eq!(h.button(at, true), None);
                assert_eq!(h.frame(vec![Event::PointerMoved(end)]), None);
                assert_eq!(
                    h.button(end, false),
                    Some(json!({"op":"set_transport","loop_start":3.0,"loop_end":6.5}))
                );
                let reset = band(&h, 4.);
                assert_eq!(h.click(reset, Primary, Modifiers::NONE), None);
                assert_eq!(
                    h.click(reset, Primary, Modifiers::NONE),
                    Some(crate::actions::reset_loop_range())
                );
                assert!(h.canvas.selected_note(&h.doc, &h.status).is_some());
                for _ in 0..30 {
                    assert_eq!(h.frame(vec![]), None);
                }
            }
        }
    }
}

#[test]
fn ruler_loop_band_handles_and_center_commit_exactly_once_and_clamp() {
    for (beat, delta, expected) in [
        (4., 2., json!({"op":"set_transport","loop_start":6.0})),
        (8., -2., json!({"op":"set_transport","loop_end":6.0})),
        (4., -12., json!({"op":"set_transport","loop_start":0.0})),
        (8., 15., json!({"op":"set_transport","loop_end":16.0})),
        (4., 7., json!({"op":"set_transport","loop_start":7.75})),
        (8., -7., json!({"op":"set_transport","loop_end":4.25})),
        (
            6.,
            2.,
            json!({"op":"set_transport","loop_start":6.0,"loop_end":10.0}),
        ),
        (
            6.,
            -12.,
            json!({"op":"set_transport","loop_start":0.0,"loop_end":4.0}),
        ),
        (
            6.,
            15.,
            json!({"op":"set_transport","loop_start":12.0,"loop_end":16.0}),
        ),
    ] {
        let mut h = Harness::new(false);
        h.status.loop_start = 4.;
        h.status.loop_end = 8.;
        h.status.playing = true;
        h.canvas.select_all(&h.doc, &h.status);
        h.frame(vec![]);
        let inset = vec2(6. - beat, 0.);
        let from = band(&h, beat) + inset;
        let to = band(&h, beat + delta) + inset;
        assert_eq!(h.button(from, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        assert_eq!(h.frame(vec![]), None);
        assert_eq!(h.button(to, false), Some(expected));
        assert_eq!(h.frame(vec![]), None);
        assert!(h.canvas.selected_note(&h.doc, &h.status).is_some());
        assert!(!h.status.looping);
    }
}

#[test]
fn ruler_loop_band_stays_visible_at_full_length_and_keeps_the_automatic_end() {
    for sections in [true, false] {
        let mut h = Harness::new(false);
        if sections {
            h.doc
                .project
                .as_mut()
                .unwrap()
                .sections
                .push((1, "Verse".into()));
        }
        h.frame(vec![]);
        let at = band(&h, 5.);
        let (r, _) = h
            .rectangles
            .iter()
            .find(|(r, color)| r.contains(at) && *color == h.theme.muted.gamma_multiply(0.35))
            .unwrap();
        assert!(r.top() > ruler(&h, 5.).y + if sections { 22. } else { 0. });
        assert!((r.left() - band(&h, 0.).x).abs() < 0.1);
        assert!((r.right() - band(&h, 16.).x).abs() < 0.1);
        assert_eq!(h.click(at, Primary, Modifiers::NONE), None);
        let grip = band(&h, 0.) + vec2(6., 0.);
        let end = band(&h, 2.) + vec2(6., 0.);
        assert_eq!(
            h.drag(grip, end),
            json!({"op":"set_transport","loop_start":2.0})
        );
        assert_eq!(h.desktop.workspace.track_header_width, None);
    }
}

#[test]
fn ruler_loop_band_handles_narrow_ranges_and_clipped_edges_after_zoom() {
    for (dx, delta, expected) in [
        (-10., -2., json!({"op":"set_transport","loop_start":4.0})),
        (10., 2., json!({"op":"set_transport","loop_end":8.0})),
        (
            0.,
            2.,
            json!({"op":"set_transport","loop_start":8.0,"loop_end":8.03125}),
        ),
    ] {
        let mut h = Harness::new(false);
        h.status.loop_start = 6.;
        h.status.loop_end = 6.03125;
        h.frame(vec![]);
        let from = band(&h, 6.) + vec2(dx, 0.);
        let to = band(&h, 6. + delta) + vec2(dx, 0.);
        assert_eq!(h.drag(from, to), expected);
    }

    let mut h = Harness::new(false);
    h.status.loop_start = 2.;
    h.status.loop_end = 10.;
    h.canvas.tracks.zoom(2.);
    h.frame(vec![]);
    let scale = h.canvas.curve_ruler.unwrap();
    assert!(scale.visible.start > h.status.loop_start);
    let from = pos2(scale.left + 6., band(&h, 6.).y);
    let to = from + vec2(band(&h, 8.).x - band(&h, 6.).x, 0.);
    assert_eq!(
        h.drag(from, to),
        json!({"op":"set_transport","loop_start":4.0,"loop_end":12.0})
    );
}

#[test]
fn ruler_loop_band_cancels_stale_drags_without_a_seek_or_late_commit() {
    for change in [
        "blur", "gone", "escape", "revision", "file", "range", "zoom",
    ] {
        let mut h = Harness::new(false);
        h.status.loop_start = 4.;
        h.status.loop_end = 8.;
        h.frame(vec![]);
        let from = band(&h, 6.);
        let to = band(&h, 10.);
        assert_eq!(h.button(from, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(to)]), None);
        let mut events = vec![];
        match change {
            "blur" => events.push(Event::WindowFocused(false)),
            "gone" => events.push(Event::PointerGone),
            "escape" => events.push(Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }),
            "revision" => h.doc.revision += 1,
            "file" => h.doc.file = "other.velto".into(),
            "range" => h.status.loop_start = 3.,
            "zoom" => h.canvas.tracks.zoom(2.),
            _ => unreachable!(),
        }
        assert_eq!(h.frame(events), None);
        assert_eq!(h.button(to, false), None, "{change}");
        assert_eq!(h.frame(vec![]), None);
    }
}

#[test]
fn ruler_loop_band_ignores_blank_space_and_ruler_drags_with_no_snapped_span() {
    let mut h = Harness::new(false);
    h.status.loop_start = 4.;
    h.status.loop_end = 8.;
    h.frame(vec![]);
    let blank = band(&h, 2.);
    let at = ruler(&h, 6.);
    for _ in 0..2 {
        assert_eq!(h.click(blank, Primary, Modifiers::NONE), None);
    }
    for (start, end) in [(blank, at), (at, at + vec2(1., 20.))] {
        assert_eq!(h.button(start, true), None);
        assert_eq!(h.frame(vec![Event::PointerMoved(end)]), None);
        assert_eq!(h.button(end, false), None);
    }
}

#[test]
fn ruler_loop_band_reset_can_be_rebound_cleared_and_restored() {
    let mut h = Harness::new(false);
    h.status.loop_start = 4.;
    h.status.loop_end = 8.;
    let at = band(&h, 6.);
    let scale = ruler(&h, 6.);
    let row = h
        .desktop
        .mouse_bindings
        .iter_mut()
        .find(|b| b.id == "arrangement-ruler")
        .unwrap();
    row.key = "alt+right".into();
    h.desktop = crate::Desktop::load(json!(h.desktop)).unwrap();
    assert_eq!(
        h.click(at, Secondary, Modifiers::ALT),
        Some(crate::actions::reset_loop_range())
    );
    assert!(!h.menu_open);
    assert_eq!(h.click(scale, Secondary, Modifiers::NONE), None);
    menu_point(&mut h, "Reset loop range");
    let hint = || mouse::ruler_hint(&h.ctx, Action::ResetLoopRange, String::new(), false);
    assert_eq!(hint(), "Loop band · alt+right");
    h.desktop.mouse_bindings.clear();
    h.desktop = crate::Desktop::load(json!(h.desktop)).unwrap();
    menu_point(&mut h, "Reset loop range");
    assert!(mouse::ruler_hint(&h.ctx, Action::ResetLoopRange, String::new(), false).is_empty());
    assert_eq!(
        h.choose("Reset loop range"),
        crate::actions::reset_loop_range()
    );
    h.frame(vec![]);
    for _ in 0..2 {
        assert_eq!(h.click(at, Primary, Modifiers::NONE), None);
        assert_eq!(
            h.click(scale, Primary, Modifiers::NONE).unwrap()["op"],
            "seek"
        );
    }
    for _ in 0..30 {
        assert_eq!(h.frame(vec![]), None);
    }
    h.desktop.mouse_bindings = h.desktop.keymaps.reset_mouse(None).unwrap();
    assert_eq!(h.click(at, Primary, Modifiers::NONE), None);
    assert_eq!(
        h.click(at, Primary, Modifiers::NONE),
        Some(crate::actions::reset_loop_range())
    );
}

#[test]
fn ruler_click_is_cancelled_by_focus_loss_or_revision_change_before_release() {
    for blur in [true, false] {
        let mut h = Harness::new(false);
        let at = ruler(&h, 5.);
        assert_eq!(h.button(at, true), None);
        if blur {
            assert_eq!(h.frame(vec![Event::WindowFocused(false)]), None);
        } else {
            h.doc.revision += 1;
        }
        assert_eq!(h.button(at, false), None);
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
        assert!(mouse::ruler_hint(&h.ctx, Action::Deselect, String::new(), false).is_empty());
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
        mouse::ruler_hint(&ctx, Action::Deselect, String::new(), false),
        "Ruler · double_left"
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
