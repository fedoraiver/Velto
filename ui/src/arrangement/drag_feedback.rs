//! Source positions and snapped destinations use the editor's own beat coordinates.
use super::{Gestures, Theme, Timeline, tr};
use egui::{Rect, StrokeKind, Ui};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DragFeedback {
    pub show_start: bool,
    pub show_guides: bool,
}

impl Default for DragFeedback {
    fn default() -> Self {
        Self {
            show_start: true,
            show_guides: false,
        }
    }
}

impl Gestures {
    pub(crate) fn drag_controls(&mut self, ui: &mut Ui, zh: bool) {
        for (label, options) in [
            ("Dragging notes", &mut self.note_drag),
            ("Dragging clips", &mut self.clip_drag),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.strong(tr(zh, label));
                ui.checkbox(&mut options.show_start, tr(zh, "Show starting position"));
                ui.checkbox(&mut options.show_guides, tr(zh, "Show guides"));
            });
        }
    }
}

pub(super) struct DragPreview<'a> {
    pub theme: &'a Theme,
    zh: bool,
    options: DragFeedback,
}

impl<'a> DragPreview<'a> {
    pub fn new(theme: &'a Theme, zh: bool, options: DragFeedback) -> Self {
        Self { theme, zh, options }
    }

    pub fn source(&self, t: &Timeline, rect: Rect, radius: u8) {
        if self.options.show_start && rect.intersects(t.body) {
            let p = t.p.with_clip_rect(t.body);
            // Contrast with both a filled selection and the translucent destination.
            p.rect_stroke(rect, radius, (2.5, self.theme.bg), StrokeKind::Inside);
            p.rect_stroke(rect, radius, (1.25, self.theme.text), StrokeKind::Inside);
        }
    }

    // One readout per gesture, including when dragging a selection of notes.
    pub fn range(&self, t: &Timeline, original: f64, start: f64, end: f64) {
        let Some(g) = t.gesture.filter(|g| g.drag && !g.commit) else {
            return;
        };
        let mut text = String::new();
        if self.options.show_start {
            text = format!("{} {original:.3}", tr(self.zh, "Start beat"));
        }
        if self.options.show_guides {
            t.guide_lines(self.theme, start, end);
            if !text.is_empty() {
                text.push_str(" → ");
            }
            text.push_str(&format!("{start:.3} … {end:.3}"));
        }
        if !text.is_empty() {
            let p = t.p.with_clip_rect(t.body);
            self.theme.readout(&p, t.body.clamp(g.point), text);
        }
    }
}
