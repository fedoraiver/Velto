//! Drive the actual preferences window in memory, with no connection or renderer.
use super::{Appearance, Component};
use crate::{Studio, preferences::Desktop, tr};
use egui::*;
use serde_json::json;

struct Window {
    ctx: Context,
    studio: Studio,
    size: Vec2,
}

impl Window {
    fn open(zh: bool, size: Vec2, desktop: Desktop) -> Self {
        let ctx = Context::default();
        super::install_fonts(&ctx);
        let mut studio = Studio {
            saved: Some(desktop.clone()),
            desktop,
            ..Default::default()
        };
        studio.settings.open = true;
        studio.settings.zh = zh;
        let mut window = Self { ctx, studio, size };
        if size.x < 730. {
            window.click("General");
        }
        window.click("Appearance");
        window
    }

    fn frame(&mut self, events: Vec<Event>) -> FullOutput {
        let s = &mut self.studio;
        if s.applied != Some(s.desktop.theme.base) {
            s.desktop.theme.apply(&self.ctx);
            s.applied = Some(s.desktop.theme.base);
        }
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            let command = s.settings.draw(
                ui.ctx(),
                &mut s.desktop,
                &mut s.extensions,
                &s.state,
                None,
                true,
            );
            assert!(command.is_none(), "Appearance sent {command:?}");
        });
        output.textures_delta.clear();
        output
    }

    fn click(&mut self, label: &str) -> FullOutput {
        let label = tr(self.studio.settings.zh, label);
        for _ in 0..5 {
            self.frame(vec![]);
        }
        let visible = |output: &FullOutput| {
            output.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(text) if text.galley.text() == label => {
                    let point = text.pos + text.galley.rect.center().to_vec2();
                    s.clip_rect.shrink(3.).contains(point).then_some(point)
                }
                _ => None,
            })
        };
        let mut pos = visible(&self.frame(vec![]));
        for _ in 0..8 {
            if pos.is_some() {
                break;
            }
            self.frame(vec![
                Event::PointerMoved((self.size * 0.5).to_pos2()),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0., -64.),
                    phase: TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                },
            ]);
            for _ in 0..8 {
                self.frame(vec![]);
            }
            pos = visible(&self.frame(vec![]));
        }
        let pos =
            pos.unwrap_or_else(|| panic!("Missing visible control {label} at {:?}", self.size));
        assert!(Rect::from_min_size(Pos2::ZERO, self.size).contains(pos));
        let pointer = |pressed| {
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]
        };
        self.frame(pointer(true));
        self.frame(pointer(false))
    }
}

#[test]
fn cursor_controls_save_and_reset_only_the_pointer_preferences() {
    for zh in [false, true] {
        let original = Desktop::load(json!({
            "keys": [], "layers": [], "toolbar": [], "grid": 0.5,
            "theme": {"radius": 8, "cursor": {
                "size": 36, "opacity": 65, "assets": {
                    "select": {"hotspot": [7, 8], "lines": [[2, 3, 20, 21]]}
                }
            }}
        }))
        .unwrap();
        let mut window = Window::open(zh, vec2(1250., 890.), original.clone());
        window.click("Cursors");
        window.click("Velto cursors");
        window.click("Reset this cursor");
        let saved = serde_json::to_value(&window.studio.desktop).unwrap();
        let cursor = &saved["theme"]["cursor"];
        assert_eq!(cursor["enabled"], false);
        assert_eq!(cursor["size"], 36);
        assert!(cursor.get("assets").is_none());
        let mut window = Window::open(zh, vec2(1250., 890.), Desktop::load(saved).unwrap());
        window.click("Cursors");
        window.click("Reset cursors");
        let mut expected = original;
        expected.theme.cursor = Default::default();
        assert!(window.studio.desktop == expected);
    }
}

#[test]
fn presets_and_interface_animations_preview_in_both_languages_and_reopen() {
    for (zh, size, zoom, preset) in [
        (false, vec2(1180., 780.), 75, "Paper"),
        (true, vec2(390., 270.), 200, "High contrast"),
    ] {
        let desktop = Desktop::load(json!({
            "theme":{"zoom_percent":zoom,"panel_overrides":{"mixer":{"padding":10}}},
            "keys":[], "layers":[], "toolbar":[], "grid":1.0, "future":{"value":42}
        }))
        .unwrap();
        let mut window = Window::open(zh, size, desktop.clone());
        assert!(!window.studio.can_save());
        window.click(preset);
        assert!(window.studio.desktop.theme.interface_animations);
        window.click("Interface animations");
        window.frame(vec![]);
        assert!(window.studio.can_save());
        let t = &window.studio.desktop.theme;
        assert!(!t.interface_animations);
        assert!(!t.for_panel(crate::Panel::Mixer).interface_animations);
        assert_ne!(t.bg, desktop.theme.bg);
        assert_eq!(t.zoom_percent, zoom);
        assert_eq!(t.panel_overrides, desktop.theme.panel_overrides);
        assert_eq!(window.ctx.zoom_factor(), zoom as f32 / 100.);
        assert_eq!(window.ctx.global_style().animation_time, 0.);
        assert!(!window.ctx.global_style().visuals.text_cursor.blink);
        assert_eq!(
            window.ctx.global_style().visuals.dark_mode,
            preset != "Paper"
        );
        let saved = serde_json::to_value(&window.studio.desktop).unwrap();
        assert_eq!(saved["theme"]["interface_animations"], false);
        let mut next = Window::open(zh, size, Desktop::load(saved).unwrap());
        assert!(next.studio.desktop == window.studio.desktop);
        assert_eq!(next.ctx.global_style().animation_time, 0.);
        next.click("Interface animations");
        next.frame(vec![]);
        assert!(next.ctx.global_style().animation_time > 0.);
        assert!(next.ctx.global_style().visuals.text_cursor.blink);
        let saved = serde_json::to_value(&next.studio.desktop).unwrap();
        assert_eq!(saved["theme"]["interface_animations"], true);
        assert!(Desktop::load(saved).unwrap().theme.interface_animations);
        next.studio.desktop.theme = desktop.theme.clone();
        assert!(next.studio.desktop == desktop);
    }
}

#[test]
fn local_edits_and_reset_leave_other_settings_alone() {
    let desktop = Desktop::load(json!({
        "keys":[], "layers":[], "toolbar":[], "grid":0.5,
        "theme":{"radius":7,"components":{"controls":{"radius":3}}}
    }))
    .unwrap();
    let mut window = Window::open(false, vec2(1100., 820.), desktop.clone());
    window.click("Panels");
    window.click("Corner radius");
    let t = &window.studio.desktop.theme;
    assert_eq!(
        t.for_panel(crate::Panel::Mixer)
            .component(Component::Controls)
            .radius,
        7
    );
    assert_eq!(t.component(Component::Controls).radius, 3);
    window.click("Corner radius");
    assert!(window.studio.desktop == desktop);
    window.click("Components");
    window.click("Reset component");
    assert_eq!(
        window
            .studio
            .desktop
            .theme
            .component(Component::Controls)
            .radius,
        7
    );
    window.click("Palette");
    window.click("Reset theme");
    assert_eq!(window.studio.desktop.theme, Appearance::default());
    let mut expected = desktop;
    expected.theme = Appearance::default();
    assert!(window.studio.desktop == expected);
}

#[test]
fn pasted_theme_and_clipboard_export_are_scoped_to_appearance() {
    let original = Desktop::load(json!({"keys":[],"layers":[],"grid":0.5})).unwrap();
    for (json, accepted) in [
        (
            r#"{"font":16,"zoom_percent":125,"semantic":{"focus":[9,8,7,255]}}"#,
            true,
        ),
        (r#"{"font":16,"keys":[],"trust":true}"#, false),
    ] {
        let mut window = Window::open(false, vec2(1200., 820.), original.clone());
        window.click("JSON");
        window.click("Paste theme JSON");
        window.frame(vec![Event::Paste(json.into())]);
        window.click("Apply JSON");
        let mut expected = original.clone();
        if accepted {
            expected.theme = Appearance::from_json(json).unwrap();
        }
        assert!(window.studio.desktop == expected);
        let copied = window.click("Copy theme JSON");
        let text = copied
            .platform_output
            .commands
            .iter()
            .find_map(|c| match c {
                OutputCommand::CopyText(text) => Some(text),
                _ => None,
            })
            .expect("Missing theme export");
        assert_eq!(Appearance::from_json(text).unwrap(), expected.theme);
    }
}

#[test]
fn canvas_controls_roundtrip_without_touching_snap_bindings_or_permissions() {
    for zh in [false, true] {
        let desktop = Desktop::load(json!({
            "keys":[], "layers":[], "toolbar":[], "grid":0.5,
            "theme":{"panel_overrides":{"piano":{"accent":[63,152,207,255]}}}
        }))
        .unwrap();
        let mut w = Window::open(zh, vec2(1240., 880.), desktop.clone());
        w.click("Canvas");
        w.click("Bar lines");
        w.click("Drag guides and values");
        let restored = Desktop::load(serde_json::to_value(&w.studio.desktop).unwrap()).unwrap();
        assert_eq!(restored.theme.canvas.grid, super::GridDetail::Bars);
        assert!(!restored.theme.canvas.guides);
        assert_eq!(
            restored.theme.for_panel(crate::Panel::Piano).feedback(),
            Color32::from_rgb(63, 152, 207)
        );
        assert_eq!(restored.grid, 0.5);
        assert!(restored.keys.is_empty() && restored.layers.is_empty());
        w.click("Reset canvas");
        assert!(w.studio.desktop == desktop);
    }
    for key in ["permissions", "bindings", "keys", "scripts"] {
        assert!(Appearance::from_json(&json!({"canvas":{(key):[]}}).to_string()).is_err());
    }
    let theme = Appearance::from_json(
        r#"{"canvas":{"min_spacing":-1,"clip_gap":100,
        "velocity_width":0,"velocity_height":999,"step_gap":999,"strip_gap":-4}}"#,
    )
    .unwrap();
    let c = theme.canvas;
    assert_eq!((c.min_spacing, c.clip_gap, c.velocity_width), (4., 12., 1.));
    assert_eq!(
        (c.velocity_height, c.step_gap, c.strip_gap),
        (Some(180.), 8., Some(0.))
    );
}
