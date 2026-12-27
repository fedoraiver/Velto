use egui::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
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
    pub font: f32,
    pub radius: u8,
    pub padding: f32,
    pub row: f32,
    pub strip: f32,
    pub fader: f32,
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
            font: 13.,
            radius: 3,
            padding: 6.,
            row: 58.,
            strip: 108.,
            fader: 22.,
        }
    }
}
impl Theme {
    pub fn normalize(&mut self) {
        self.piano_row = self.piano_row.clamp(10., 30.);
        self.font = self.font.clamp(10., 20.);
        self.padding = self.padding.clamp(2., 12.);
        self.radius = self.radius.min(12);
        self.row = self.row.clamp(38., 152.);
        self.strip = self.strip.clamp(92., 190.);
        self.fader = self.fader.clamp(12., 40.);
    }
    pub fn apply(&self, ctx: &Context) {
        ctx.global_style_mut(|style| {
            let mut v = Visuals::dark();
            v.panel_fill = self.bg;
            v.window_fill = self.panel;
            v.faint_bg_color = self.panel;
            v.extreme_bg_color = self.bg;
            v.override_text_color = Some(self.text);
            v.window_stroke = Stroke::new(1., self.line);
            v.selection.bg_fill = self.accent.gamma_multiply(0.36);
            v.selection.stroke = Stroke::new(1., self.accent);
            v.hyperlink_color = self.accent;
            v.window_corner_radius = CornerRadius::same(self.radius);
            v.menu_corner_radius = CornerRadius::same(self.radius);
            for (w, fill) in [
                (&mut v.widgets.inactive, self.raised),
                (&mut v.widgets.noninteractive, self.panel),
                (&mut v.widgets.hovered, self.line),
                (&mut v.widgets.active, self.accent.gamma_multiply(0.5)),
                (&mut v.widgets.open, self.line),
            ] {
                w.bg_fill = fill;
                w.weak_bg_fill = fill;
                w.bg_stroke = Stroke::new(1., self.line);
                w.fg_stroke = Stroke::new(1., self.text);
                w.corner_radius = CornerRadius::same(self.radius);
                w.expansion = 0.;
            }
            style.visuals = v;
            style.spacing.item_spacing = vec2(self.padding, self.padding);
            style.spacing.button_padding = vec2(self.padding + 1., 4.);
            style.spacing.interact_size.y = self.font + 10.;
            for x in [TextStyle::Body, TextStyle::Button, TextStyle::Monospace] {
                if let Some(f) = style.text_styles.get_mut(&x) {
                    f.size = self.font;
                }
            }
        });
    }
}
