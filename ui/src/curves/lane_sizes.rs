use super::*;
use crate::lane_divider::{self, Change};

// A single automatic row can fill a tall panel. Allow a drag to start from
// that size even when it exceeds the shared minimum in the Style menu.
fn manual_height(points: f32) -> f32 {
    points.clamp(72., 2048.)
}

impl Settings {
    pub(super) fn normalize_lane_heights(&mut self) {
        self.lane_heights.retain(|_, lanes| {
            for height in lanes.values_mut() {
                *height = manual_height(*height);
            }
            !lanes.is_empty()
        });
    }

    fn resize(&mut self, project: &str, id: &str, change: Change, height: f32) {
        match change {
            Change::Resize => {
                self.lane_heights
                    .entry(project.to_owned())
                    .or_default()
                    .insert(id.to_owned(), manual_height(height));
            }
            Change::Reset => {
                if let Some(lanes) = self.lane_heights.get_mut(project) {
                    lanes.remove(id);
                    if lanes.is_empty() {
                        self.lane_heights.remove(project);
                    }
                }
            }
        }
    }
}

pub(super) struct Rows<'a> {
    project: &'a str,
    default: f32,
    drag: Option<(Id, f32)>,
    offset: f32,
    viewport: Rect,
}

impl<'a> Rows<'a> {
    pub fn new(
        ui: &Ui,
        doc: &'a Document,
        project: &'a Project,
        viewport: Rect,
        default: f32,
    ) -> Self {
        Self {
            // Legacy projects receive a temporary project ID on each open.
            project: if project.id_persisted {
                &project.id
            } else {
                &doc.file
            },
            default,
            drag: lane_divider::drag(ui),
            offset: 0.,
            viewport,
        }
    }

    pub fn row(
        &mut self,
        ui: &Ui,
        id: &str,
        settings: &mut Settings,
        theme: &Theme,
        zh: bool,
    ) -> Option<Rect> {
        let height = settings
            .lane_heights
            .get(self.project)
            .and_then(|lanes| lanes.get(id))
            .copied()
            .unwrap_or(self.default);
        let divider = ui.id().with(("curve-divider", self.project, id));
        let delta = self.drag.filter(|(active, _)| *active == divider);
        let height = delta.map_or(height, |(_, dy)| manual_height(height + dy));
        let top = self.offset;
        self.offset += height;
        // A captured row still needs its release if the pointer left the viewport.
        if delta.is_none() && (self.offset < self.viewport.top() || top > self.viewport.bottom()) {
            return None;
        }
        let origin = ui.max_rect().top() + top;
        let bottom = origin + height;
        let width = ui.max_rect().x_range();
        let bar = Rect::from_x_y_ranges(width, bottom - 8. ..=bottom);
        if let Some(change) = lane_divider::interact(ui, divider, bar, theme, zh) {
            settings.resize(self.project, id, change, height);
        }
        Some(Rect::from_x_y_ranges(width, origin..=bar.top()))
    }

    pub fn finish(self, ui: &mut Ui) {
        ui.set_height(self.offset);
    }
}
