use super::*;
use crate::{actions, extensions::Extensions, preferences::click_input};
use egui::{Key, Modifiers as Mods, RawInput, TouchPhase};
use serde_json::json;

fn scroll(modifiers: Mods, delta: Vec2) -> Event {
    Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta,
        modifiers,
        phase: TouchPhase::Move,
    }
}

fn frame(desktop: &Desktop, kind: Kind, hover: Option<Axis>, events: Vec<Event>) -> Option<Wheel> {
    let ctx = Context::default();
    let mut result = None;
    let mut output = ctx.run_ui(
        RawInput {
            events: events.clone(),
            ..Default::default()
        },
        |ui| {
            prepare(ui.ctx(), desktop);
            result = wheel(ui.ctx(), "piano", kind, hover);
            if result.is_some() {
                assert!(ui.input(|i| i.events.is_empty()));
                assert_eq!(ui.input(|i| i.smooth_scroll_delta()), Vec2::ZERO);
                assert_eq!(wheel(ui.ctx(), "piano", kind, hover), None);
            } else {
                assert_eq!(ui.input(|i| i.events.clone()), events);
            }
        },
    );
    output.textures_delta.clear();
    result
}

#[test]
fn zoom_bindings_independent_axes_can_shrink_below_fit_and_reverse() {
    let mut d = Desktop::default();
    let delta = vec2(0., -36.);
    let step = |d: &Desktop, mods, hover| {
        let Some(Wheel::Zoom(factors)) = frame(d, Kind::Axes, hover, vec![scroll(mods, delta)])
        else {
            panic!("Missing zoom gesture");
        };
        factors
    };
    let x = step(&d, Mods::CTRL, None);
    let y = step(&d, Mods::CTRL | Mods::SHIFT, None);
    let both = step(&d, Mods::CTRL | Mods::ALT, None);
    assert!(x.x > 0. && x.x < 1. && y.y < 1.);
    assert_eq!(x, vec2(both.x, 1.));
    assert_eq!(y, vec2(1., both.y));
    assert_eq!(step(&d, Mods::NONE, Some(Axis::Vertical)), y);
    assert_eq!(step(&d, Mods::NONE, Some(Axis::Horizontal)), x);
    assert_eq!(
        frame(
            &d,
            Kind::Uniform,
            Some(Axis::Horizontal),
            vec![scroll(Mods::NONE, delta)]
        ),
        Some(Wheel::Zoom(both))
    );
    assert_eq!(
        frame(&d, Kind::Uniform, None, vec![scroll(Mods::CTRL, delta)]),
        Some(Wheel::Zoom(both))
    );
    assert_eq!(
        frame(&d, Kind::Font, None, vec![scroll(Mods::CTRL, delta)]),
        Some(Wheel::Zoom(x))
    );
    d.gestures.reverse_zoom = true;
    let inverse = step(&d, Mods::CTRL, None);
    assert!((inverse.x * x.x - 1.).abs() < 1e-6);
    assert_eq!(inverse.y, 1.);
}

#[test]
fn zoom_bindings_batch_wheel_events_and_preserve_unmatched_source_scroll() {
    let d = Desktop::default();
    let step = scroll(Mods::CTRL, vec2(0., 30.));
    let split = frame(&d, Kind::Axes, None, vec![step.clone(), step.clone()]);
    let whole = scroll(Mods::CTRL, vec2(0., 60.));
    assert_eq!(split, frame(&d, Kind::Axes, None, vec![whole]));
    let pinch = frame(&d, Kind::Uniform, None, vec![Event::Zoom(0.8)]);
    assert!(matches!(pinch, Some(Wheel::Zoom(v)) if (v.x - 0.8).abs() < 1e-6 && v.x == v.y));

    let ctx = Context::default();
    let plain = scroll(Mods::NONE, vec2(0., -8.));
    let mut output = ctx.run_ui(
        RawInput {
            events: vec![plain.clone(), step],
            ..Default::default()
        },
        |ui| {
            prepare(ui.ctx(), &d);
            let before = ui.input(|i| i.smooth_scroll_delta());
            let result = wheel(ui.ctx(), "source", Kind::Font, None);
            assert!(matches!(result, Some(Wheel::Zoom(v)) if v.x > 1. && v.y == 1.));
            assert_eq!(ui.input(|i| i.events.clone()), [plain.clone()]);
            assert_eq!(ui.input(|i| i.smooth_scroll_delta()), before);
        },
    );
    output.textures_delta.clear();
}

#[test]
fn macos_editor_pinch_uses_the_modifiers_at_each_sample() {
    let ctx = Context::default();
    let mut d = Desktop::load(json!({"zoom_bindings":[
        {"key":"ctrl+pinch","command":"view.zoom_y","when":"panel == piano"},
        {"key":"pinch","command":"view.zoom_x"}
    ]}))
    .unwrap();
    let frame = |desktop: &Desktop, events, expected: Option<Vec2>, remaining: &[Event]| {
        ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                prepare(ui.ctx(), desktop);
                prepare(ui.ctx(), desktop);
                let result = wheel(ui.ctx(), "piano", Kind::Axes, None);
                match (result, expected) {
                    (Some(Wheel::Zoom(actual)), Some(factors)) => {
                        assert!((actual - factors).length() < 1e-5)
                    }
                    (None, None) => (),
                    _ => panic!("Unexpected pinch result {result:?}"),
                }
                assert_eq!(ui.input(|i| i.events.clone()), remaining);
            },
        )
        .drop_without_applying_deltas();
    };
    let command = Event::ModifiersChanged(Mods::MAC_CMD | Mods::COMMAND);
    let release = Event::ModifiersChanged(Mods::NONE);
    frame(
        &d,
        vec![command.clone()],
        None,
        std::slice::from_ref(&command),
    );
    frame(
        &d,
        vec![Event::Zoom(1.25), release.clone(), Event::Zoom(0.8)],
        Some(vec2(0.8, 1.25)),
        std::slice::from_ref(&release),
    );
    frame(
        &d,
        vec![command.clone(), Event::Zoom(1.5), release.clone()],
        Some(vec2(1., 1.5)),
        &[command, release],
    );
    d.zoom_bindings.clear();
    let reloaded = Desktop::load(json!(d)).unwrap();
    frame(&reloaded, vec![Event::Zoom(1.5)], None, &[Event::Zoom(1.5)]);
}

#[test]
fn macos_editor_mixed_trackpad_motion_keeps_the_first_and_leaves_the_other() {
    let pan = scroll(Mods::NONE, vec2(0.75, -3.5));
    let pinch = Event::Zoom(2.);
    for (first, second, expected) in [
        (pan.clone(), pinch.clone(), Wheel::Pan(vec2(-0.75, 3.5))),
        (pinch, pan, Wheel::Zoom(Vec2::splat(2.))),
    ] {
        Context::default()
            .run_ui(
                RawInput {
                    events: vec![first, second.clone()],
                    ..Default::default()
                },
                |ui| {
                    prepare(ui.ctx(), &Desktop::default());
                    let actual = wheel(ui.ctx(), "arrangement", Kind::Axes, None);
                    match (actual, expected) {
                        (Some(Wheel::Zoom(a)), Wheel::Zoom(b)) => assert!((a - b).length() < 1e-5),
                        _ => assert_eq!(actual, Some(expected)),
                    }
                    assert_eq!(ui.input(|i| i.events.clone()), [second.clone()]);
                },
            )
            .drop_without_applying_deltas();
    }
}

#[test]
fn zoom_bindings_pan_preserves_trackpad_axes_and_leaves_font_scroll_alone() {
    let d = Desktop::default();
    let movement = scroll(Mods::NONE, vec2(1., -7.));
    assert_eq!(
        frame(
            &d,
            Kind::Axes,
            None,
            vec![movement.clone(), movement.clone()]
        ),
        Some(Wheel::Pan(vec2(-2., 14.)))
    );
    for delta in [vec2(0., -5.), vec2(-5., 0.)] {
        let shifted = scroll(Mods::SHIFT, delta);
        assert_eq!(
            frame(&d, Kind::Axes, None, vec![shifted.clone()]),
            Some(Wheel::Pan(vec2(5., 0.)))
        );
        assert_eq!(frame(&d, Kind::Font, None, vec![shifted]), None);
    }
    assert_eq!(frame(&d, Kind::Font, None, vec![movement]), None);
    assert_eq!(
        pan_after_press(&d, PointerButton::Middle, Mods::NONE),
        Some(PointerButton::Middle)
    );
    assert_eq!(
        pan_after_press(&d, PointerButton::Middle, Mods::SHIFT),
        None
    );
}

fn pan_after_press(d: &Desktop, button: PointerButton, modifiers: Mods) -> Option<PointerButton> {
    let ctx = Context::default();
    let mut result = None;
    let mut output = ctx.run_ui(
        RawInput {
            events: vec![Event::PointerButton {
                pos: egui::pos2(30., 30.),
                pressed: true,
                button,
                modifiers,
            }],
            ..Default::default()
        },
        |ui| {
            prepare(ui.ctx(), d);
            result = pan(ui.ctx(), "piano");
        },
    );
    output.textures_delta.clear();
    result
}

#[test]
fn zoom_bindings_effective_hints_rebind_and_clear_without_a_fallback() {
    let ctx = Context::default();
    let mut d = Desktop::load(json!({
        "zoom_bindings":[
            {"key":"alt+wheel","command":"view.zoom_x"},
            {"key":"alt+wheel","command":"view.zoom_y","when":"panel == piano"},
            {"key":"shift+drag_right","command":"view.pan"}
        ]
    }))
    .unwrap();
    prepare(&ctx, &d);
    let hints = |panel| hint(&ctx, panel, Kind::Axes, None, false);
    assert!(hints("piano").contains("Alt+Wheel   Zoom vertically"));
    assert!(!hints("piano").contains("Zoom horizontally"));
    assert!(hints("arrangement").contains("Zoom horizontally"));
    assert!(hints("piano").contains("Shift+Right drag"));
    let delta = vec2(0., 60.);
    assert!(matches!(
        frame(&d, Kind::Axes, None, vec![scroll(Mods::ALT, delta)]),
        Some(Wheel::Zoom(v)) if v.x == 1. && v.y > 1.
    ));
    assert_eq!(
        pan_after_press(&d, PointerButton::Secondary, Mods::SHIFT),
        Some(PointerButton::Secondary)
    );
    assert_eq!(pan_after_press(&d, PointerButton::Middle, Mods::NONE), None);
    d.zoom_bindings[1].enabled = false;
    prepare(&ctx, &d);
    assert!(hints("piano").contains("Zoom horizontally"));
    d.zoom_bindings.clear();
    let d = Desktop::load(json!(d)).unwrap();
    prepare(&ctx, &d);
    assert!(hints("piano").is_empty());
    assert_eq!(pan(&ctx, "piano"), None);
    for hover in [None, Some(Axis::Vertical)] {
        for event in [
            scroll(Mods::NONE, delta),
            scroll(Mods::CTRL, delta),
            scroll(Mods::ALT, delta),
            Event::Zoom(1.25),
        ] {
            assert_eq!(frame(&d, Kind::Axes, hover, vec![event]), None);
        }
    }
}

#[test]
fn zoom_bindings_editor_clears_and_restores_only_navigation_gestures() {
    let ctx = Context::default();
    ctx.global_style_mut(|s| s.animation_time = 0.);
    let mut d = Desktop::load(json!({"keys":[],"mouse_bindings":[]})).unwrap();
    assert_eq!(d.zoom_bindings, zoom::defaults());
    let click = |d: &mut Desktop, name| {
        click_input(&ctx, name, |ui| editor(ui, d, false));
    };
    click(&mut d, "Zoom and pan gestures");
    click(&mut d, "Clear gestures");
    d = Desktop::load(json!(d)).unwrap();
    assert!(d.zoom_bindings.is_empty());
    click(&mut d, "Reset gestures");
    assert_eq!(d.zoom_bindings, zoom::defaults());
    assert!(d.keys.is_empty() && d.mouse_bindings.is_empty());
}

#[test]
fn zoom_bindings_shortcuts_hints_and_chords_follow_the_effective_preset() {
    let view = json!({"window":"main","panel":"piano","windowFocus":true,
        "textInputFocus":false,"terminalFocus":false,"pianoRollFocus":true});
    let d = Desktop::default();
    for (key, mods, expected) in [
        (Key::Plus, Mods::CTRL, Action::ZoomIn),
        (Key::Plus, Mods::CTRL | Mods::SHIFT, Action::ZoomIn),
        (Key::Equals, Mods::CTRL | Mods::SHIFT, Action::ZoomIn),
        (Key::Equals, Mods::CTRL, Action::ZoomIn),
        (Key::Minus, Mods::CTRL, Action::ZoomOut),
        (Key::F, Mods::NONE, Action::Fit),
        (Key::Num0, Mods::CTRL, Action::ZoomReset),
    ] {
        let stroke = actions::chord(key, mods);
        let lookup = |d: &Desktop, view| actions::lookup(&d.keys, &stroke, view);
        assert_eq!(lookup(&d, &view).as_deref(), Some(expected.id()));
        let mut text = view.clone();
        text["textInputFocus"] = json!(true);
        assert_eq!(lookup(&d, &text), None);
        let hints = actions::Shortcuts::new(vec![d.keys.clone()], &view).hints();
        assert!(hints.action(expected).split(" / ").any(|key| key == stroke));
    }
    let custom = Desktop::load(json!({"keys":[{
        "key":"ctrl+k y","command":"velto.zoom_out_y","when":"panel == piano"
    }]}))
    .unwrap();
    let custom = Desktop::load(json!(custom)).unwrap();
    let (keys, _) = Extensions::default().shortcuts(&custom, &view, &vec![]);
    assert_eq!(keys.hints().action(Action::ZoomOutY), "ctrl+k y");
    assert!(keys.hints().action(Action::ZoomIn).is_empty());
    let id = actions::lookup(&custom.keys, "ctrl+k y", &view).unwrap();
    assert_eq!(actions::resolve(&id).and_then(command), Some(Command::OutY));
    assert_eq!(actions::lookup(&custom.keys, "ctrl+plus", &view), None);
    assert_eq!(command(Action::Select), None);
}
