//! Stored appearance → panel-local theme → egui styles and custom painters.
//! Only the base theme sets global zoom. Panel overrides never mutate the context.
mod canvas;
mod editor;
mod fonts;
mod hover;
#[cfg(test)]
mod hover_tests;
#[cfg(test)]
mod input_tests;
mod mute_solo;
mod style;
mod window_title;

pub(crate) use self::mute_solo::TrackSwitch;
use crate::layout::Panel;
pub use canvas::{CanvasStyle, GridDetail, KeyStyle};
pub use editor::Editor;
use egui::*;
pub(crate) use fonts::StartupFonts;
#[cfg(test)]
pub(crate) use fonts::install_fonts;
pub(crate) use hover::{close_colors, pointer_state};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub use style::{State, TextRole};

pub const ZOOM_PERCENT: std::ops::RangeInclusive<u16> = 75..=200;

pub(crate) enum Transition {
    Reorder,
    Split,
}

impl Transition {
    pub(crate) fn progress(self, elapsed_seconds: f64) -> f32 {
        let duration = match self {
            Self::Reorder => 0.16,
            Self::Split => 0.205,
        };
        // Show the first step as soon as the pointer acquires a target.
        let t = ((elapsed_seconds + 1. / 60.) / duration).clamp(0., 1.) as f32;
        1. - (1. - t).powi(3)
    }
}

/// Desktop appearance settings, including cursor and panel overrides.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    #[serde(flatten)]
    pub base: Theme,
    pub cursor: crate::cursor::Settings,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub panel_overrides: BTreeMap<String, PanelOverride>,
}

impl std::ops::Deref for Appearance {
    type Target = Theme;
    fn deref(&self) -> &Theme {
        &self.base
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PanelOverride {
    pub bg: Option<Color32>,
    pub panel: Option<Color32>,
    pub text: Option<Color32>,
    pub accent: Option<Color32>,
    pub radius: Option<u8>,
    pub padding: Option<f32>,
}

impl Appearance {
    pub fn normalize(&mut self) {
        self.base.normalize();
        self.cursor.normalize();
        self.panel_overrides.retain(|_, layer| {
            layer.radius = layer.radius.map(|r| r.min(12));
            layer.padding = layer.padding.map(|p| p.clamp(2., 12.));
            *layer != PanelOverride::default()
        });
    }

    pub fn for_panel(&self, panel: Panel) -> Theme {
        let mut t = self.base;
        if self.panel_overrides.is_empty() {
            return t;
        }
        if let Some(layer) = self.panel_overrides.get(&panel.id()) {
            t.bg = layer.bg.unwrap_or(t.bg);
            t.panel = layer.panel.unwrap_or(t.panel);
            t.text = layer.text.unwrap_or(t.text);
            t.accent = layer.accent.unwrap_or(t.accent);
            t.padding = layer.padding.unwrap_or(t.padding);
            t.radius = layer.radius.unwrap_or(t.radius);
            for component in Component::ALL {
                let patch = t.components.get_mut(component);
                patch.text = layer.text.or(patch.text);
                patch.radius = layer.radius.or(patch.radius);
            }
        }
        t
    }

    pub fn from_json(json: &str) -> Result<Self, String> {
        let mut appearance: Self = serde_json::from_str(json).map_err(|e| e.to_string())?;
        appearance.normalize();
        Ok(appearance)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Typography {
    pub title: Option<f32>,
    pub parameter: Option<f32>,
    pub value: Option<f32>,
    pub unit: Option<f32>,
    pub timecode: Option<f32>,
    pub icon: Option<f32>,
    pub proportional_values: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Semantic {
    pub hover: Option<Color32>,
    pub pressed: Option<Color32>,
    pub selected: Option<Color32>,
    pub focus: Option<Color32>,
    pub error: Option<Color32>,
    pub mute: Option<Color32>,
    pub solo: Option<Color32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SourceSyntax {
    pub keyword: Option<Color32>,
    pub identifier: Option<Color32>,
    pub number: Option<Color32>,
    pub string: Option<Color32>,
    pub comment: Option<Color32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Component {
    Controls,
    Tabs,
    Timecode,
}

impl Component {
    pub const ALL: [Self; 3] = [Self::Controls, Self::Tabs, Self::Timecode];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ComponentOverride {
    pub fill: Option<Color32>,
    pub text: Option<Color32>,
    pub radius: Option<u8>,
    pub stroke: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Components {
    pub controls: ComponentOverride,
    pub tabs: ComponentOverride,
    pub timecode: ComponentOverride,
}

impl Components {
    pub fn get_mut(&mut self, component: Component) -> &mut ComponentOverride {
        match component {
            Component::Controls => &mut self.controls,
            Component::Tabs => &mut self.tabs,
            Component::Timecode => &mut self.timecode,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ComponentStyle {
    pub fill: Color32,
    pub text: Color32,
    pub radius: u8,
    pub stroke: Stroke,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub bg: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub piano_row: f32,
    pub velocity_lane: bool,
    pub zoom_percent: u16,
    pub font: f32,
    pub radius: u8,
    pub padding: f32,
    pub row: f32,
    pub strip: f32,
    pub fader: f32,
    pub stroke: f32,
    pub shadow: u8,
    pub interface_animations: bool,
    pub disabled_alpha: f32,
    pub typography: Typography,
    pub semantic: Semantic,
    pub source_syntax: SourceSyntax,
    pub components: Components,
    pub canvas: CanvasStyle,
}
impl Default for Theme {
    fn default() -> Self {
        Self {
            bg: Color32::from_rgb(23, 25, 28),
            panel: Color32::from_rgb(32, 35, 39),
            raised: Color32::from_rgb(44, 48, 53),
            line: Color32::from_rgb(56, 60, 66),
            text: Color32::from_rgb(226, 230, 234),
            muted: Color32::from_rgb(156, 165, 175),
            accent: Color32::from_rgb(123, 181, 225),
            success: Color32::from_rgb(120, 198, 158),
            warning: Color32::from_rgb(245, 174, 118),
            piano_row: 13.,
            velocity_lane: true,
            zoom_percent: 100,
            font: 13.,
            radius: 3,
            padding: 6.,
            row: 58.,
            strip: 108.,
            fader: 22.,
            stroke: 1.,
            shadow: 12,
            interface_animations: true,
            disabled_alpha: 0.55,
            typography: Typography::default(),
            semantic: Semantic::default(),
            source_syntax: SourceSyntax::default(),
            components: Components::default(),
            canvas: CanvasStyle::default(),
        }
    }
}
impl Theme {
    pub(crate) fn transitions_enabled(&self, ui: &Ui) -> bool {
        self.interface_animations && ui.style().animation_time > 0.
    }

    pub fn source_color(&self, kind: velto_protocol::source::Kind) -> Color32 {
        use velto_protocol::source::Kind;
        match kind {
            Kind::Keyword => self.source_syntax.keyword.unwrap_or(self.accent),
            Kind::Identifier => self.source_syntax.identifier.unwrap_or(self.text),
            Kind::Number => self.source_syntax.number.unwrap_or(self.warning),
            Kind::String => self.source_syntax.string.unwrap_or(self.success),
            Kind::Comment => self.source_syntax.comment.unwrap_or(self.muted),
        }
    }

    pub fn normalize(&mut self) {
        self.canvas.normalize();
        self.zoom_percent = self
            .zoom_percent
            .clamp(*ZOOM_PERCENT.start(), *ZOOM_PERCENT.end());
        self.piano_row = self.piano_row.clamp(10., 30.);
        self.font = self.font.clamp(10., 20.);
        self.padding = self.padding.clamp(2., 12.);
        self.radius = self.radius.min(12);
        self.row = self.row.clamp(38., 152.);
        self.strip = self.strip.clamp(92., 190.);
        self.fader = self.fader.clamp(12., 40.);
        self.stroke = self.stroke.clamp(0., 3.);
        self.shadow = self.shadow.min(32);
        self.disabled_alpha = self.disabled_alpha.clamp(0.2, 0.9);
        for role in TextRole::CUSTOM {
            let size = self.typography.size_mut(role);
            *size = size.map(|n| n.clamp(9., 24.));
        }
        for component in Component::ALL {
            let layer = self.components.get_mut(component);
            layer.radius = layer.radius.map(|n| n.min(12));
            layer.stroke = layer.stroke.map(|n| n.clamp(0., 3.));
        }
    }

    pub fn component(&self, component: Component) -> ComponentStyle {
        let (patch, fill, text) = match component {
            Component::Controls => (self.components.controls, self.raised, self.text),
            Component::Tabs => (self.components.tabs, self.panel, self.text),
            Component::Timecode => (self.components.timecode, self.bg, self.accent),
        };
        ComponentStyle {
            fill: patch.fill.unwrap_or(fill),
            text: patch.text.unwrap_or(text),
            radius: patch.radius.unwrap_or(self.radius),
            stroke: Stroke::new(patch.stroke.unwrap_or(self.stroke), self.line),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::Desktop;
    use serde_json::json;

    #[test]
    fn overrides_follow_panel_ids_and_survive_desktop_reload() {
        let desktop = Desktop::load(json!({
            "theme": {
                "font": 14, "zoom_percent": 175, "radius": 4, "padding": 8,
                "accent": [42, 176, 200, 255],
                "typography": {"timecode": 19, "value": 16},
                "semantic": {"hover": [11, 12, 13, 255]},
                "components": {"controls": {"radius": 8, "stroke": 1.5}},
                "panel_overrides": {
                    "mixer": {"accent": [210, 180, 100, 255], "radius": 11, "padding": 10},
                    "custom.8": {"text": [29, 30, 31, 255]}
                }
            },
            "keys": [], "layers": [], "toolbar": [], "grid": 0.5,
            "other_client": {"density": "compact"}
        }))
        .unwrap();
        let saved = serde_json::to_value(&desktop).unwrap();
        assert_eq!(saved["theme"]["font"], 14.);
        assert!(saved["theme"].get("base").is_none());
        assert_eq!(saved["other_client"]["density"], "compact");
        let restored = Desktop::load(saved).unwrap();
        assert!(desktop == restored);
        let t = &restored.theme;
        let mixer = t.for_panel(Panel::Mixer);
        let piano = t.for_panel(Panel::Piano);
        assert_eq!(piano, t.base);
        assert_eq!(piano.component(Component::Controls).radius, 8);
        assert_eq!(piano.component(Component::Tabs).radius, 4);
        assert_eq!(mixer.component(Component::Controls).radius, 11);
        assert_eq!(mixer.component(Component::Controls).stroke.width, 1.5);
        assert_eq!(mixer.color(State::Focus), Color32::from_rgb(210, 180, 100));
        assert_eq!(piano.color(State::Focus), Color32::from_rgb(42, 176, 200));
        assert_eq!(mixer.color(State::Hover), Color32::from_rgb(11, 12, 13));
        assert_eq!(mixer.font_id(TextRole::Timecode), FontId::monospace(19.));
        assert_eq!(mixer.font_id(TextRole::Unit), FontId::proportional(12.));
        assert_eq!(
            t.for_panel(Panel::Custom(8)).text,
            Color32::from_rgb(29, 30, 31)
        );
        let ctx = Context::default();
        t.apply(&ctx);
        let mut local = ctx.global_style().as_ref().clone();
        mixer.apply_style(&mut local);
        assert_eq!(local.spacing.item_spacing, Vec2::splat(10.));
        assert_eq!(local.visuals.widgets.active.bg_stroke.color, mixer.accent);
        assert_eq!(
            local.drag_value_text_style.resolve(&local),
            FontId::monospace(16.)
        );
        assert_eq!(ctx.global_style().spacing.item_spacing, Vec2::splat(8.));
    }

    #[test]
    fn import_checks_scope_and_normalizes_all_layers() {
        for bad in [
            r#"{"interface_animations":"off"}"#,
            r#"{"zoom_percent":100,"keys":[]}"#,
            r#"{"scripts":{"trusted":true}}"#,
            r#"{"components":{"controls":{"command":"run"}}}"#,
            r#"{"panel_overrides":{"mixer":{"permissions":["write"]}}}"#,
            r#"{"accent":"blue"}"#,
            "[]",
            "{",
        ] {
            assert!(Appearance::from_json(bad).is_err(), "Accepted {bad}");
        }
        let t = Appearance::from_json(
            r#"{
            "zoom_percent": 500, "font": 50, "shadow": 78, "stroke": -4,
            "typography":{"unit": 1}, "disabled_alpha": 1.2,
            "components":{"timecode":{"stroke": 8}},
            "panel_overrides":{"piano":{"radius": 66, "padding": 0}}
        }"#,
        )
        .unwrap();
        assert_eq!(t.zoom_percent, 200);
        assert_eq!((t.font, t.shadow, t.stroke), (20., 32, 0.));
        assert_eq!(t.disabled_alpha, 0.9);
        assert_eq!(t.font_id(TextRole::Unit).size, 9.);
        assert_eq!(t.component(Component::Timecode).stroke.width, 3.);
        let piano = t.for_panel(Panel::Piano);
        assert_eq!((piano.radius, piano.padding), (12, 2.));
        assert_eq!(
            Appearance::from_json(r#"{"zoom_percent":20}"#)
                .unwrap()
                .zoom_percent,
            75
        );
    }

    #[test]
    fn interface_zoom_uses_saved_preferences_without_global_keyboard_fallback() {
        let ctx = Context::default();
        let desktop = Desktop::load(json!({"keys":[],"theme":{"zoom_percent":125}})).unwrap();
        let restored = Desktop::load(serde_json::to_value(desktop).unwrap()).unwrap();
        restored.theme.apply(&ctx);
        assert!(!ctx.options(|o| o.zoom_with_keyboard));
        for key in [Key::Minus, Key::Equals, Key::Num0] {
            let mut output = ctx.run_ui(
                RawInput {
                    events: vec![Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::COMMAND,
                    }],
                    ..Default::default()
                },
                |_| {},
            );
            output.textures_delta.clear();
            assert_eq!(ctx.zoom_factor(), 1.25);
        }
        assert_eq!(
            Desktop::load(json!({"theme":{}}))
                .unwrap()
                .theme
                .zoom_percent,
            100
        );
    }
}
