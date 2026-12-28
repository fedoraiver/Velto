use super::*;
use crate::{preferences::Desktop, theme::Appearance};
use serde_json::json;

fn frame(
    ctx: &Context,
    settings: &Settings,
    viewport: ViewportId,
    dpi: f32,
    event: Event,
    mut content: impl FnMut(&mut Ui),
) -> PlatformOutput {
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
    let mut out = ctx.run_ui(input, |ui| {
        content(ui);
        finish(ui.ctx(), settings);
    });
    out.textures_delta.clear();
    out.platform_output
}

const CANVAS: Rect = Rect::from_min_max(pos2(10., 10.), pos2(200., 200.));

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
    for (tool, pos, icon) in [
        (Tool::Select, pos2(77., 130.), CursorIcon::Grab),
        (Tool::Select, pos2(102., 130.), CursorIcon::ResizeHorizontal),
        (Tool::Erase, pos2(77., 130.), CursorIcon::PointingHand),
        (Tool::Draw, pos2(77., 70.), CursorIcon::Crosshair),
        (Tool::Erase, pos2(66., 265.), CursorIcon::ResizeVertical),
    ] {
        let out = hover(tool, pos);
        assert_eq!(out.cursor_icon, icon, "Target at {pos:?}");
        assert!(out.cursor_image.is_some());
    }
    assert!(hover(Tool::Draw, pos2(396., 250.)).cursor_image.is_none());
}

#[test]
fn all_tools_scale_with_dpi_and_reuse_the_native_bitmap() {
    let ctx = Context::default();
    let settings = Settings::default();
    for dpi in [1., 1.25, 1.5, 2.] {
        let mut seen = Vec::new();
        for (kind, _) in editor::KINDS {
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
            let side = (24. * dpi) as u16;
            assert_eq!(image.size, [side; 2]);
            assert_eq!(image.rgba.len(), usize::from(side).pow(2) * 4);
            assert_eq!(
                image.hotspot,
                kind.builtin()
                    .hotspot
                    .map(|n| (f32::from(n) * dpi).round() as u16)
            );
            assert!(image.rgba.chunks_exact(4).any(|px| px[3] == 255));
            assert!(image.rgba.chunks_exact(4).any(|px| px[3] == 0));
            assert!(Arc::ptr_eq(&image.rgba, &cursor().rgba));
            assert!(!seen.contains(&image.rgba));
            seen.push(image.rgba);
        }
    }
}

#[test]
fn canvas_exit_disabled_cursors_and_text_restore_system_output() {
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
            run(Event::PointerMoved(pos2(250., 100.)), 0),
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
