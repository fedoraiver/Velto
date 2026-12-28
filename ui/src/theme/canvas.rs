//! These distances are logical points. Changing the display grid never changes snap.
use super::{State, TextRole, Theme};
use egui::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridDetail {
    Full,
    Beats,
    Bars,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyStyle {
    Realistic,
    Flat,
    Minimal,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PianoKeys {
    pub style: KeyStyle,
    pub width: f32,
    pub black_percent: u8,
    pub radius: u8,
    pub white: Color32,
    pub black: Color32,
    pub pressed: Option<Color32>,
}

impl Default for PianoKeys {
    fn default() -> Self {
        Self {
            style: KeyStyle::Realistic,
            width: 64.,
            black_percent: 60,
            radius: 2,
            white: Color32::from_rgb(232, 234, 237),
            black: Color32::from_rgb(35, 38, 43),
            pressed: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CanvasStyle {
    pub grid: GridDetail,
    pub piano_keys: PianoKeys,
    pub grid_color: Option<Color32>,
    pub waveform_color: Option<Color32>,
    pub min_spacing: f32,
    pub feedback: Option<Color32>,
    pub guides: bool,
    pub clip_gap: f32,
    pub note_gap: f32,
    pub velocity_height: Option<f32>,
    pub velocity_collapsed: bool,
    pub velocity_width: f32,
    pub step_gap: f32,
    pub step_height: Option<f32>,
    pub strip_gap: Option<f32>,
}

impl Default for CanvasStyle {
    fn default() -> Self {
        Self {
            grid: GridDetail::Full,
            piano_keys: PianoKeys::default(),
            grid_color: None,
            waveform_color: None,
            min_spacing: 7.,
            feedback: None,
            guides: true,
            clip_gap: 6.,
            note_gap: 1.,
            velocity_height: None,
            velocity_collapsed: false,
            velocity_width: 2.,
            step_gap: 3.,
            step_height: None,
            strip_gap: None,
        }
    }
}

impl CanvasStyle {
    pub(super) fn normalize(&mut self) {
        self.piano_keys.width = self.piano_keys.width.clamp(48., 160.);
        self.piano_keys.black_percent = self.piano_keys.black_percent.clamp(35, 85);
        self.piano_keys.radius = self.piano_keys.radius.min(8);
        self.min_spacing = self.min_spacing.clamp(4., 40.);
        self.clip_gap = self.clip_gap.clamp(0., 12.);
        self.note_gap = self.note_gap.clamp(0., 5.);
        self.velocity_height = self.velocity_height.map(|h| h.clamp(36., 180.));
        self.velocity_width = self.velocity_width.clamp(1., 8.);
        self.step_gap = self.step_gap.clamp(0., 8.);
        self.step_height = self.step_height.map(|h| h.clamp(16., 48.));
        self.strip_gap = self.strip_gap.map(|g| g.clamp(0., 24.));
    }
}

impl Theme {
    pub fn feedback(&self) -> Color32 {
        self.canvas
            .feedback
            .unwrap_or_else(|| self.color(State::Focus))
    }

    pub fn grid_line(&self, alpha: f32) -> Stroke {
        if self.canvas.grid == GridDetail::Off {
            return Stroke::NONE;
        }
        let color = self.canvas.grid_color.unwrap_or(self.muted);
        Stroke::new(1., color.gamma_multiply(alpha))
    }

    pub fn outline(&self, p: &Painter, rect: Rect, radius: u8) {
        let color = self.feedback();
        p.rect(
            rect,
            radius,
            color.gamma_multiply(0.14),
            Stroke::new(self.stroke.max(1.25), color),
            StrokeKind::Inside,
        );
    }

    /// Place a single readout beside an active gesture, including near the panel edges.
    pub fn readout(&self, p: &Painter, pos: Pos2, text: String) {
        let bounds = p.clip_rect();
        let galley = p.layout_no_wrap(text, self.font_id(TextRole::Value), self.text);
        let size = galley.size() + vec2(10., 4.);
        if size.x > bounds.width() || size.y > bounds.height() {
            return;
        }
        let mut start = pos + vec2(10., -size.y - 8.);
        if start.x + size.x > bounds.right() {
            start.x = pos.x - size.x - 10.;
        }
        if start.y < bounds.top() {
            start.y = pos.y + 8.;
        }
        let rect = Rect::from_min_size(start.clamp(bounds.min, bounds.max - size), size);
        p.rect(
            rect,
            self.radius,
            self.panel,
            Stroke::new(1., self.feedback()),
            StrokeKind::Inside,
        );
        p.galley(rect.min + vec2(5., 2.), galley, self.text);
    }
}
