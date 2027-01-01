use super::*;
use crate::{preferences::Desktop, theme::Appearance};
use serde_json::json;

mod pan;

fn frame(
    ctx: &Context,
    settings: &Settings,
    viewport: ViewportId,
    dpi: f32,
    event: Event,
    content: impl FnMut(&mut Ui),
) -> PlatformOutput {
    let mut out = frame_output(ctx, settings, viewport, dpi, event, content);
    out.textures_delta.clear();
    out.platform_output
}

fn frame_output(
    ctx: &Context,
    settings: &Settings,
    viewport: ViewportId,
    dpi: f32,
    event: Event,
    mut content: impl FnMut(&mut Ui),
) -> FullOutput {
    let mut input = RawInput {
        viewport_id: viewport,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400., 300.))),
        events: vec![event],
        ..Default::default()
    };
    input
        .viewports
        .entry(viewport)
        .or_default()
        .native_pixels_per_point = Some(dpi);
    ctx.run_ui(input, |ui| {
        content(ui);
        finish(ui.ctx(), settings);
    })
}

const CANVAS: Rect = Rect::from_min_max(pos2(10., 10.), pos2(200., 200.));

#[test]
fn cursor_respects_native_controls_clipping_and_cancellation() {
    let ctx = Context::default();
    let settings = Settings::default();
    let hover = Event::PointerMoved(CANVAS.center());
    let run = |settings, event, icon, marked| {
        frame(&ctx, settings, ViewportId::ROOT, 1., event, |ui| {
            if marked {
                mark(ui, CANVAS, Kind::Pencil);
            }
            ui.set_cursor_icon(icon);
        })
    };
    for icon in [
        CursorIcon::ResizeHorizontal,
        CursorIcon::ResizeVertical,
        CursorIcon::ResizeNwSe,
        CursorIcon::ResizeColumn,
        CursorIcon::None,
        CursorIcon::Wait,
    ] {
        let out = run(&settings, hover.clone(), icon, true);
        assert_eq!(out.cursor_icon, icon);
        assert!(out.cursor_image.is_none());
    }
    let disabled = Settings {
        enabled: false,
        ..Default::default()
    };
    for icon in [
        CursorIcon::Default,
        CursorIcon::PointingHand,
        CursorIcon::Grab,
        CursorIcon::Text,
    ] {
        let out = run(&disabled, hover.clone(), icon, false);
        assert_eq!(out.cursor_icon, icon);
        assert!(out.cursor_image.is_none());
    }
    let out = frame(&ctx, &settings, ViewportId::ROOT, 1., hover, |ui| {
        mark(ui, CANVAS, Kind::Curve);
        ui.set_clip_rect(Rect::from_min_max(Pos2::ZERO, pos2(50., 50.)));
        mark(ui, CANVAS, Kind::Move);
    });
    assert_eq!(out.cursor_icon, CursorIcon::Crosshair);
    for event in [Event::WindowFocused(false), Event::PointerGone] {
        let out = run(&settings, event, CursorIcon::Default, true);
        assert!(out.cursor_image.is_none());
    }
}

#[test]
fn drag_value_uses_stretch_at_limits_and_during_capture() {
    let ctx = Context::default();
    let settings = Settings {
        color: Some([92, 138, 179]),
        ..Default::default()
    };
    let pos = pos2(36., 32.);
    let run = |settings: &Settings, event, mut value: i32| {
        frame(&ctx, settings, ViewportId::ROOT, 1., event, |ui| {
            ui.put(
                Rect::from_center_size(pos, vec2(64., 24.)),
                DragValue::new(&mut value).range(0..=100),
            );
            mark(ui, CANVAS, Kind::Pencil);
        })
    };
    let hover = Event::PointerMoved(pos);
    run(&settings, hover.clone(), 50);
    let stretch = settings.sprite(&ctx, Kind::Stretch, [0; 3]);
    for (value, icon) in [
        (0, CursorIcon::ResizeEast),
        (50, CursorIcon::ResizeHorizontal),
        (100, CursorIcon::ResizeWest),
    ] {
        let out = run(&settings, hover.clone(), value);
        assert_eq!(out.cursor_icon, icon);
        assert_eq!(out.cursor_image.unwrap(), stretch.image);
        let native = run(
            &Settings {
                enabled: false,
                ..Default::default()
            },
            hover.clone(),
            value,
        );
        assert_eq!(native.cursor_icon, icon);
        assert!(native.cursor_image.is_none());
    }
    let button = |pos, pressed| Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    };
    run(&settings, button(pos, true), 50);
    let end = CANVAS.center();
    let drag = run(&settings, Event::PointerMoved(end), 50);
    assert_eq!(drag.cursor_image.unwrap(), stretch.image);
    run(&settings, button(end, false), 50);
    assert_eq!(
        run(&settings, Event::PointerMoved(end), 50).cursor_icon,
        CursorIcon::Crosshair
    );
}

#[test]
fn floating_window_title_and_edges_use_distinct_theme_shapes() {
    let ctx = Context::default();
    let id = Id::new("floating");
    let settings = Settings {
        color: Some([47, 82, 135]),
        ..Default::default()
    };
    let run = |event| {
        frame(&ctx, &settings, ViewportId::ROOT, 1., event, |ui| {
            Window::new("Floating")
                .id(id)
                .drag_area(WindowDrag::TitleBar)
                .collapsible(false)
                .fade_in(false)
                .default_pos(pos2(40., 40.))
                .default_size(vec2(230., 120.))
                .show(ui.ctx(), |ui| ui.set_min_size(ui.available_size()));
        })
    };
    for _ in 0..3 {
        run(Event::PointerMoved(Pos2::ZERO));
    }
    let rect = ctx.memory(|m| m.area_rect(id)).unwrap();
    for (pos, icon, kind) in [
        (
            rect.left_center(),
            CursorIcon::ResizeHorizontal,
            Kind::Stretch,
        ),
        (
            rect.center_top(),
            CursorIcon::ResizeVertical,
            Kind::Velocity,
        ),
        (
            rect.right_center() - vec2(1., 0.),
            CursorIcon::ResizeHorizontal,
            Kind::Stretch,
        ),
        (
            rect.center_bottom() - vec2(0., 1.),
            CursorIcon::ResizeVertical,
            Kind::Velocity,
        ),
    ] {
        let out = run(Event::PointerMoved(pos));
        assert_eq!(out.cursor_icon, icon);
        assert_eq!(
            out.cursor_image.unwrap(),
            settings.sprite(&ctx, kind, [0; 3]).image
        );
    }
    let title = rect.center_top() + vec2(0., 14.);
    run(Event::PointerMoved(title));
    run(Event::PointerButton {
        pos: title,
        pressed: true,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    });
    let moved = run(Event::PointerMoved(title + vec2(36., 28.)));
    assert_eq!(
        moved.cursor_image.unwrap(),
        settings.sprite(&ctx, Kind::Move, [0; 3]).image
    );
    assert!(run(Event::WindowFocused(false)).cursor_image.is_none());
}

#[test]
fn diagonal_stretch_rotates_custom_lines_and_hotspots_before_caching() {
    let ctx = Context::default();
    let mut settings = Settings {
        size: 24,
        ..Default::default()
    };
    settings.assets.insert(
        Kind::Stretch,
        Glyph {
            hotspot: [4, 12],
            lines: Some(vec![[4, 12, 20, 12]]),
        },
    );
    let sprite = |orientation| settings.oriented_sprite(&ctx, Kind::Stretch, [210; 3], orientation);
    let down = sprite(Orientation::NwSe);
    let up = sprite(Orientation::NeSw);
    assert_eq!(down.image.hotspot, [6, 6]);
    assert_eq!(up.image.hotspot, [6, 18]);
    assert_eq!(sprite(Orientation::Original).image.hotspot, [4, 12]);
    let alpha = |s: &Sprite, x: usize, y: usize| s.image.rgba[(24 * y + x) * 4 + 3];
    assert!(alpha(&down, 8, 8) > 200);
    assert_eq!(alpha(&up, 8, 8), 0);
    assert!(alpha(&up, 8, 15) > 200);
    assert!(Arc::ptr_eq(&down, &sprite(Orientation::NwSe)));
}

#[test]
fn lane_divider_uses_velocity_during_capture_and_yields_on_release_or_cancel() {
    let ctx = Context::default();
    let theme = Appearance::default();
    let bar = Rect::from_center_size(CANVAS.center(), vec2(160., 8.));
    let end = bar.center() + vec2(0., 60.);
    let run = |settings: &Settings, event| {
        frame(&ctx, settings, ViewportId::ROOT, 1., event, |ui| {
            let _ = crate::lane_divider::interact(ui, Id::new("lane"), bar, &theme.base, false);
            // A canvas painted later must not steal the captured divider's cursor.
            mark(ui, CANVAS, Kind::Pencil);
        })
    };
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let settings = Settings {
        color: Some([12, 34, 56]),
        ..Default::default()
    };
    let hover = Event::PointerMoved(bar.center());
    run(&settings, hover.clone());
    let expected = settings.sprite(&ctx, Kind::Velocity, [0; 3]);
    for event in [
        hover.clone(),
        button(bar.center(), true),
        Event::PointerMoved(end),
    ] {
        let out = run(&settings, event);
        assert_eq!(out.cursor_icon, CursorIcon::ResizeVertical);
        assert_eq!(out.cursor_image.unwrap(), expected.image);
    }
    assert_eq!(
        run(&settings, button(end, false)).cursor_icon,
        CursorIcon::Crosshair
    );
    let disabled = Settings {
        enabled: false,
        ..Default::default()
    };
    let native = run(&disabled, hover);
    assert_eq!(native.cursor_icon, CursorIcon::ResizeVertical);
    assert!(native.cursor_image.is_none());
    run(&settings, button(bar.center(), true));
    run(&settings, Event::PointerMoved(end));
    let cancelled = run(&settings, Event::WindowFocused(false));
    assert!(cancelled.cursor_image.is_none());
    assert_ne!(cancelled.cursor_icon, CursorIcon::ResizeVertical);
    assert_eq!(
        run(&settings, Event::PointerMoved(end)).cursor_icon,
        CursorIcon::Crosshair
    );
    assert_eq!(
        run(&settings, button(end, false)).cursor_icon,
        CursorIcon::Crosshair
    );
}

#[test]
fn music_controls_keep_their_axis_cursor_and_commit_only_on_release() {
    use crate::music_controls::{Controls, Number, ShapeKind};
    let (doc, status) = crate::arrangement::tests::document();
    let theme = Appearance::default();
    let gain = Number::Track("track:keys:gain".into());
    let pan = Number::Track("track:keys:pan".into());
    let vertical = ShapeKind::Vertical([0.; 2]);
    for (number, shape, horizontal_knob, expected) in [
        (&gain, vertical, false, Kind::Velocity),
        (&Number::MasterGain, vertical, true, Kind::Velocity),
        (&gain, ShapeKind::Horizontal, false, Kind::Stretch),
        (&pan, ShapeKind::Knob, false, Kind::Velocity),
        (&pan, ShapeKind::Knob, true, Kind::Stretch),
    ] {
        let ctx = Context::default();
        let reading = number.read(&ctx, &doc, &status).unwrap();
        let controls = Controls {
            theme: &theme.base,
            options: serde_json::from_value(json!({"horizontal_drag": horizontal_knob})).unwrap(),
            sensitivity: 1.,
            zh: false,
        };
        let (size, start) = if matches!(shape, ShapeKind::Vertical(_)) {
            // The 0 dB cap sits near the top of the nonlinear gain scale.
            (vec2(160., 160.), pos2(72., 13.))
        } else {
            (vec2(180., 40.), pos2(20., 20.))
        };
        let end = pos2(280., 210.);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let run = |settings: &Settings, event| {
            let mut command = None;
            let out = frame(&ctx, settings, ViewportId::ROOT, 1., event, |ui| {
                if let Some(value) = controls.edit(ui, shape, number.name(), &reading, size) {
                    assert!(
                        command
                            .replace(number.write(ui.ctx(), &doc, value))
                            .is_none()
                    );
                }
                mark(ui, ui.max_rect(), Kind::Pencil);
            });
            (out, command)
        };
        let settings = Settings {
            color: Some([37, 83, 125]),
            ..Default::default()
        };
        let hover = Event::PointerMoved(start);
        run(&settings, hover.clone());
        let icon = if expected == Kind::Velocity {
            CursorIcon::ResizeVertical
        } else {
            CursorIcon::ResizeHorizontal
        };
        let image = settings.sprite(&ctx, expected, [0; 3]);
        for event in [hover.clone(), button(start, true), Event::PointerMoved(end)] {
            let (out, command) = run(&settings, event);
            assert!(command.is_none());
            assert_eq!(out.cursor_icon, icon);
            assert_eq!(out.cursor_image.unwrap(), image.image);
        }
        let (out, command) = run(&settings, button(end, false));
        assert_eq!(out.cursor_icon, CursorIcon::Crosshair);
        let limit = if expected == Kind::Velocity {
            reading.range.start()
        } else {
            reading.range.end()
        };
        let expected = match number {
            Number::Track(address) => crate::panels::write_parameter(&doc, address, json!(limit)),
            Number::MasterGain => json!({"op":"set_transport","master_gain":limit}),
            Number::Tempo => unreachable!(),
        };
        assert_eq!(command, Some(expected));
        let disabled = Settings {
            enabled: false,
            ..Default::default()
        };
        let (native, command) = run(&disabled, hover.clone());
        assert!(command.is_none() && native.cursor_image.is_none());
        assert_eq!(native.cursor_icon, icon);
        for cancel in [Event::WindowFocused(false), Event::PointerGone] {
            for event in [hover.clone(), button(start, true), Event::PointerMoved(end)] {
                assert!(run(&settings, event).1.is_none());
            }
            let (out, command) = run(&settings, cancel);
            assert!(command.is_none() && out.cursor_image.is_none());
            let (out, command) = run(&settings, Event::PointerMoved(end));
            assert!(command.is_none());
            assert_eq!(out.cursor_icon, CursorIcon::Crosshair);
            assert!(run(&settings, button(end, false)).1.is_none());
        }
    }
}

#[test]
fn divider_hover_respects_clipping_text_and_ime() {
    let ctx = Context::default();
    let settings = Settings::default();
    let bar = Rect::from_center_size(CANVAS.center(), vec2(160., 8.));
    let run = |pos, icon, ime| {
        frame(
            &ctx,
            &settings,
            ViewportId::ROOT,
            1.,
            Event::PointerMoved(pos),
            |ui| {
                ui.set_clip_rect(Rect::from_min_max(CANVAS.min, pos2(150., CANVAS.bottom())));
                let response = ui.interact(bar, Id::new("divider"), Sense::drag());
                horizontal_divider(ui, &response);
                ui.set_cursor_icon(icon);
                if ime {
                    ui.ctx().output_mut(|o| {
                        o.ime = Some(output::IMEOutput {
                            purpose: Default::default(),
                            rect: bar,
                            cursor_rect: bar,
                            should_interrupt_composition: false,
                        });
                    });
                }
            },
        )
    };
    let pos = bar.center();
    run(pos, CursorIcon::Default, false);
    assert_eq!(
        run(pos, CursorIcon::Default, false).cursor_icon,
        CursorIcon::ResizeVertical
    );
    for (icon, ime) in [(CursorIcon::Text, false), (CursorIcon::Default, true)] {
        let out = run(pos, icon, ime);
        assert_eq!(out.cursor_icon, icon);
        assert!(out.cursor_image.is_none());
    }
    for outside in [bar.center_top() - vec2(0., 1.), pos2(151., pos.y)] {
        assert_eq!(
            run(outside, CursorIcon::Default, false).cursor_icon,
            CursorIcon::Default
        );
    }
}

#[test]
fn cursor_leaves_the_focused_text_field_without_interrupting_ime() {
    for viewport in [ViewportId::ROOT, ViewportId::from_hash_of("detached")] {
        let ctx = Context::default();
        let mut value = String::from("Edit");
        let mut run = |event| {
            frame(&ctx, &Settings::default(), viewport, 1., event, |ui| {
                ui.put(
                    Rect::from_min_size(pos2(10., 10.), vec2(120., 24.)),
                    TextEdit::singleline(&mut value),
                );
                ui.put(
                    Rect::from_min_size(pos2(220., 10.), vec2(120., 24.)),
                    Label::new("Panel label").selectable(true),
                );
                mark(
                    ui,
                    Rect::from_min_max(pos2(10., 50.), CANVAS.max),
                    Kind::Pencil,
                );
            })
        };
        let field = pos2(45., 22.);
        run(Event::PointerMoved(field));
        let hover = run(Event::PointerMoved(field));
        assert_eq!(hover.cursor_icon, CursorIcon::Text, "{viewport:?}");
        assert!(hover.cursor_image.is_none());
        for pressed in [true, false] {
            run(Event::PointerButton {
                pos: field,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        let text = run(Event::PointerMoved(field));
        assert!(text.ime.is_some(), "{viewport:?}");
        assert_eq!(text.cursor_icon, CursorIcon::Text);
        assert!(text.cursor_image.is_none());
        for pos in [CANVAS.center(), pos2(280., 22.), pos2(360., 270.)] {
            let out = run(Event::PointerMoved(pos));
            assert!(out.ime.is_some() && !out.mutable_text_under_cursor);
            assert_ne!(out.cursor_icon, CursorIcon::Text);
            assert_eq!(
                out.cursor_image.is_some(),
                viewport == ViewportId::ROOT,
                "{pos:?}"
            );
            assert_eq!(
                out.cursor_icon == CursorIcon::None,
                viewport != ViewportId::ROOT
            );
        }
        assert_eq!(
            run(Event::PointerMoved(field)).cursor_icon,
            CursorIcon::Text
        );
    }
}

#[test]
fn arrangement_cursor_covers_empty_grid_and_releases_the_clip() {
    use crate::{
        actions::Hints,
        arrangement::{Canvas, Tool, tests::document},
    };
    let (doc, status) = document();
    let ctx = Context::default();
    let theme = Appearance::default();
    let mut canvas = Canvas::default();
    let mut run = |tool, event| {
        canvas.tool = tool;
        frame(&ctx, &theme.cursor, ViewportId::ROOT, 1., event, |ui| {
            let _ = canvas.arrangement(
                ui,
                &doc,
                &status,
                false,
                &theme.base,
                0.25,
                54.,
                &mut None,
                &Hints::default(),
            );
        })
    };
    let blank = pos2(300., 240.);
    let clip = pos2(220., 50.);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    run(Tool::Select, Event::PointerMoved(Pos2::ZERO));
    for pos in [blank, pos2(155., 278.), pos2(380., 278.)] {
        let out = run(Tool::Draw, Event::PointerMoved(pos));
        assert!(out.cursor_image.is_some(), "Empty grid at {pos:?}");
        assert_eq!(out.cursor_icon, CursorIcon::Default, "{pos:?}");
    }
    for (pos, icon) in [
        (pos2(142., 291.), CursorIcon::ResizeHorizontal),
        (pos2(386., 291.), CursorIcon::ResizeHorizontal),
        (pos2(300., 50.), CursorIcon::Crosshair),
        (pos2(261., 50.), CursorIcon::ResizeHorizontal),
        (clip, CursorIcon::Grab),
    ] {
        let out = run(Tool::Draw, Event::PointerMoved(pos));
        assert_eq!(out.cursor_icon, icon, "Hit at {pos:?}");
        assert!(out.cursor_image.is_some());
    }
    run(Tool::Select, button(clip, true));
    // The fixture has only two tracks. The grid below both is visible
    // but cannot accept a clip, even while the pointer is captured.
    let second_track = pos2(300., 104.);
    let dragging = run(Tool::Select, Event::PointerMoved(second_track));
    assert_eq!(dragging.cursor_icon, CursorIcon::Grabbing);
    let outside = run(Tool::Select, Event::PointerMoved(blank));
    assert_eq!(outside.cursor_icon, CursorIcon::NotAllowed);
    let released = run(Tool::Select, button(blank, false));
    assert_eq!(released.cursor_icon, CursorIcon::Default);
    assert!(released.cursor_image.is_some());
}

#[test]
fn piano_hover_uses_the_existing_note_edges_and_velocity_lane() {
    use crate::{
        actions::Hints,
        arrangement::{Canvas, Tool, tests::document},
    };
    let (doc, status) = document();
    let ctx = Context::default();
    let mut canvas = Canvas::default();
    let theme = Appearance::default();
    let mut roll_theme = theme.base;
    let mut hover = |tool, pos| {
        canvas.tool = tool;
        frame(
            &ctx,
            &theme.cursor,
            ViewportId::ROOT,
            1.25,
            Event::PointerMoved(pos),
            |ui| {
                let request = canvas.piano(
                    ui,
                    &doc,
                    &status,
                    false,
                    &mut roll_theme,
                    0.25,
                    &Hints::default(),
                );
                assert!(request.is_none());
            },
        )
    };
    hover(Tool::Select, Pos2::ZERO);
    for (tool, pos, icon, kind) in [
        (Tool::Select, pos2(77., 130.), CursorIcon::Grab, Kind::Move),
        (
            Tool::Select,
            pos2(102., 130.),
            CursorIcon::ResizeHorizontal,
            Kind::Stretch,
        ),
        (
            Tool::Erase,
            pos2(77., 130.),
            CursorIcon::PointingHand,
            Kind::Eraser,
        ),
        (
            Tool::Draw,
            pos2(77., 70.),
            CursorIcon::Crosshair,
            Kind::Pencil,
        ),
        (
            Tool::Draw,
            pos2(180., 300. - 300. * 0.18),
            CursorIcon::ResizeVertical,
            Kind::Velocity,
        ),
        (
            Tool::Erase,
            pos2(66., 265.),
            CursorIcon::ResizeVertical,
            Kind::Velocity,
        ),
    ] {
        let out = hover(tool, pos);
        assert_eq!(out.cursor_icon, icon, "Target at {pos:?}");
        let image = out.cursor_image.unwrap();
        let [r, g, b, _] = ctx
            .global_style()
            .visuals
            .text_color()
            .to_srgba_unmultiplied();
        let expected = theme.cursor.sprite(&ctx, kind, [r, g, b]);
        assert_eq!(image, expected.image, "Target at {pos:?}");
    }
    let margin = hover(Tool::Draw, pos2(396., 250.));
    assert_eq!(margin.cursor_icon, CursorIcon::Default);
    assert!(margin.cursor_image.is_some());
}

#[test]
fn all_tools_scale_with_dpi_and_reuse_the_native_bitmap() {
    let ctx = Context::default();
    let mut settings = Settings::default();
    assert_eq!(settings.size, 18);
    let targets = [
        (Kind::Select, [2.1, 1.5]),
        (Kind::Pencil, [1.8, 16.2]),
        (Kind::Eraser, [6.7, 14.9]),
        (Kind::Scissors, [9., 8.35]),
        (Kind::Move, [9., 9.]),
        (Kind::Stretch, [9., 9.]),
        (Kind::Copy, [1.8, 1.5]),
        (Kind::Velocity, [12.5, 9.]),
        (Kind::Curve, [9., 9.]),
        (Kind::Audition, [2., 9.]),
        (Kind::Forbidden, [9., 9.]),
    ];
    assert_eq!(targets.map(|t| t.0), editor::KINDS.map(|t| t.0));
    for (kind, target) in targets {
        assert_eq!(kind.builtin().hotspot, target);
        assert!((1..glyph::LIMIT).contains(&kind.builtin().grid_lines().len()));
    }
    for size in [16, 18, 20] {
        settings.size = size;
        for dpi in [1., 1.25, 1.5, 2.] {
            let mut seen = Vec::new();
            for (kind, target) in targets {
                let cursor = || {
                    frame(
                        &ctx,
                        &settings,
                        ViewportId::ROOT,
                        dpi,
                        Event::PointerMoved(CANVAS.center()),
                        |ui| {
                            mark(ui, CANVAS, Kind::Forbidden);
                            mark(ui, CANVAS, kind);
                        },
                    )
                    .cursor_image
                    .unwrap()
                };
                let image = cursor();
                let side = (f32::from(size) * dpi).round() as u16;
                assert_eq!(image.size, [side; 2]);
                assert_eq!(image.rgba.len(), usize::from(side).pow(2) * 4);
                for (actual, logical) in image.hotspot.into_iter().zip(target) {
                    let ideal = logical * f32::from(side) / 18.;
                    assert!(
                        (f32::from(actual) - ideal).abs() <= 0.501,
                        "{kind:?} at {side}"
                    );
                }
                // At the smallest sizes a thin stroke can straddle two pixel centers.
                assert!(image.rgba.chunks_exact(4).any(|px| px[3] >= 220));
                assert!(image.rgba.chunks_exact(4).any(|px| px[3] == 0));
                assert!(Arc::ptr_eq(&image.rgba, &cursor().rgba));
                assert!(!seen.contains(&image.rgba));
                seen.push(image.rgba);
            }
        }
    }
}

#[test]
fn detached_cursors_match_native_pixels_and_land_on_the_pointer_in_both_themes() {
    let settings = Settings::default();
    let pos = pos2(103.2, 71.6);
    for theme in [Theme::Dark, Theme::Light] {
        let ctx = Context::default();
        ctx.set_theme(theme);
        let viewport = ViewportId::from_hash_of("detached");
        for (kind, _) in editor::KINDS {
            let hover = Event::PointerMoved(pos);
            let show = |ui: &mut Ui| mark(ui, CANVAS, kind);
            let native = frame(&ctx, &settings, ViewportId::ROOT, 1.25, hover.clone(), show)
                .cursor_image
                .unwrap();
            let mut out = frame_output(&ctx, &settings, viewport, 1.25, hover, show);
            let textures = std::mem::take(&mut out.textures_delta.set);
            out.textures_delta.clear();
            assert!(out.platform_output.cursor_image.is_none());
            assert_eq!(out.platform_output.cursor_icon, CursorIcon::None);
            let mesh = out
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    Shape::Mesh(mesh) => Some(mesh),
                    _ => None,
                })
                .unwrap();
            let ImageData::Color(pixels) = &textures[&mesh.texture_id][0].image;
            let expected =
                ColorImage::from_rgba_unmultiplied(native.size.map(usize::from), &native.rgba);
            assert!(pixels.as_ref() == &expected, "{theme:?} {kind:?}");
            let rect = mesh.calc_bounds();
            let [x, y] = native.hotspot.map(f32::from);
            let landed = rect.min + vec2(x, y) / out.pixels_per_point;
            assert!(
                landed.distance(pos) < 0.001,
                "{kind:?} landed at {landed:?}"
            );
            assert!((rect.width() * out.pixels_per_point - 23.).abs() < 0.001);
        }
    }
}

#[test]
fn thin_strokes_keep_contrast_without_filling_holes_or_darkening_crossings() {
    let pixel = |image: &CustomCursorImage, x: usize, y: usize| -> [u8; 4] {
        let at = (y * usize::from(image.size[0]) + x) * 4;
        image.rgba[at..at + 4].try_into().unwrap()
    };
    for (ink, edge) in [(232, 0), (28, 255)] {
        let stretch = Kind::Stretch
            .builtin()
            .image(None, 72, [ink; 3], 100, Orientation::Original);
        assert_eq!(pixel(&stretch, 36, 27), [ink, ink, ink, 255]);
        assert_eq!(pixel(&stretch, 39, 27), [edge, edge, edge, 184]);
        assert_eq!(pixel(&stretch, 41, 27)[3], 0);
        let scissors =
            Kind::Scissors
                .builtin()
                .image(None, 72, [ink; 3], 60, Orientation::Original);
        assert_eq!(pixel(&scissors, 36, 33), [ink, ink, ink, 153]);
        assert_eq!(pixel(&scissors, 18, 55)[3], 0);
        assert_eq!(pixel(&scissors, 53, 55)[3], 0);
    }
}

#[test]
fn explicit_legacy_size_and_hotspot_only_edits_survive_theme_reopen() {
    let saved = json!({
        "size": 24, "opacity": 80, "enabled": true, "color": [47, 82, 135],
        "assets": {
            "scissors": {"hotspot": [5, 6]},
            "select": {"hotspot": [3, 3], "lines": [[3, 3, 5, 19], [5, 19, 9, 14]]}
        }
    });
    let theme = Appearance::from_json(&json!({"cursor": saved}).to_string()).unwrap();
    let restored = Appearance::from_json(&serde_json::to_string(&theme).unwrap()).unwrap();
    assert_eq!(serde_json::to_value(&restored.cursor).unwrap(), saved);
    let ctx = Context::default();
    let sprite = restored.cursor.sprite(&ctx, Kind::Scissors, [0; 3]);
    let factory =
        Kind::Scissors
            .builtin()
            .image(None, 24, [47, 82, 135], 80, Orientation::Original);
    assert_eq!(sprite.image.size, [24; 2]);
    assert_eq!(sprite.image.hotspot, [5, 6]);
    assert_eq!(sprite.image.rgba, factory.rgba);
}

#[test]
fn viewport_exit_disabled_cursors_and_text_restore_system_output() {
    let ctx = Context::default();
    let settings = Settings::default();
    for viewport in [ViewportId::ROOT, ViewportId::from_hash_of("detached")] {
        let hover = || Event::PointerMoved(CANVAS.center());
        let run = |event, text: u8| {
            frame(&ctx, &settings, viewport, 1.5, event, |ui| {
                mark(ui, CANVAS, Kind::Stretch);
                match text {
                    1 => ui.set_cursor_icon(CursorIcon::Text),
                    2 => ui.ctx().output_mut(|o| o.mutable_text_under_cursor = true),
                    3 => ui.ctx().output_mut(|o| {
                        o.ime = Some(output::IMEOutput {
                            purpose: Default::default(),
                            rect: CANVAS,
                            cursor_rect: CANVAS,
                            should_interrupt_composition: false,
                        })
                    }),
                    _ => (),
                }
            })
        };
        let active = run(hover(), 0);
        assert_eq!(active.cursor_image.is_some(), viewport == ViewportId::ROOT);
        assert_eq!(
            active.cursor_icon == CursorIcon::None,
            viewport != ViewportId::ROOT
        );
        for out in [
            run(Event::PointerMoved(pos2(401., 100.)), 0),
            run(Event::PointerGone, 0),
            run(hover(), 1),
            run(hover(), 2),
            run(hover(), 3),
        ] {
            assert!(out.cursor_image.is_none());
            assert!(matches!(
                out.cursor_icon,
                CursorIcon::Default | CursorIcon::Text
            ));
        }
        assert_eq!(run(hover(), 1).cursor_icon, CursorIcon::Text);
        let disabled = Settings {
            enabled: false,
            ..Default::default()
        };
        let out = frame(&ctx, &disabled, viewport, 1., hover(), |ui| {
            mark(ui, CANVAS, Kind::Velocity)
        });
        assert!(out.cursor_image.is_none());
        assert_eq!(out.cursor_icon, CursorIcon::ResizeVertical);
    }
}

#[test]
fn custom_assets_roundtrip_in_theme_and_leave_empty_bindings_alone() {
    let desktop = Desktop::load(json!({
        "keys": [], "layers": [], "toolbar": [], "grid": 0.5,
        "theme": {"cursor": {
            "size": 32, "opacity": 60, "color": [155, 30, 20],
            "assets": {
                "curve": {"hotspot": [6, 24], "lines": [[3, 4, 21, 4]]},
                "move": {"hotspot": [8, 7], "lines": []}
            }
        }}
    }))
    .unwrap();
    let saved = serde_json::to_value(&desktop).unwrap();
    let restored = Desktop::load(saved).unwrap();
    assert!(desktop == restored);
    assert!(restored.keys.is_empty() && restored.toolbar.is_empty() && restored.layers.is_empty());
    let theme = Appearance::from_json(&serde_json::to_string(&restored.theme).unwrap()).unwrap();
    assert_eq!(theme, restored.theme);
    let mut settings = theme.cursor;
    assert!(!settings.assets.contains_key(&Kind::Move));
    let ctx = Context::default();
    let get = |settings: &Settings| {
        frame(
            &ctx,
            settings,
            ViewportId::ROOT,
            1.5,
            Event::PointerMoved(CANVAS.center()),
            |ui| mark(ui, CANVAS, Kind::Curve),
        )
        .cursor_image
        .unwrap()
    };
    let image = get(&settings);
    assert_eq!(image.hotspot, [12, 47]);
    assert_eq!(image.size, [48; 2]);
    assert!(
        image
            .rgba
            .chunks_exact(4)
            .any(|px| px == [155, 30, 20, 153])
    );
    settings.assets.get_mut(&Kind::Curve).unwrap().hotspot = [10, 5];
    let next = get(&settings);
    assert_eq!(next.hotspot, [20, 10]);
    assert!(!Arc::ptr_eq(&image.rgba, &next.rgba));
    assert!(Appearance::from_json(r#"{"cursor":{"path":"external.png"}}"#).is_err());
}
