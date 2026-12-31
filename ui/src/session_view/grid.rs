use super::{Direction, Lanes, Status, Theme};
use crate::{
    arrangement::{freeze_names::FreezeNames, track_color},
    layout,
    theme::TextRole,
    widgets::hint,
};
use egui::*;
use serde_json::{Value, json};
use std::ops::Range;
use velto_protocol::{Clip, Project, Track};

pub(super) struct Matrix<'a> {
    project: &'a Project,
    status: &'a Status,
    theme: &'a Theme,
    names: FreezeNames<'a>,
}

// Include partially visible cells without walking the offscreen part of a track.
fn visible(start: f32, end: f32, extent: f32, count: usize) -> Range<usize> {
    let first = (start / extent).floor() as usize;
    let last = (end / extent).ceil() as usize;
    first.min(count)..last.min(count)
}

impl<'a> Matrix<'a> {
    pub(super) fn new(
        project: &'a Project,
        status: &'a Status,
        theme: &'a Theme,
        zh: bool,
    ) -> Self {
        Self {
            project,
            status,
            theme,
            names: FreezeNames::new(project, zh),
        }
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui,
        direction: Direction,
        lanes: Option<Lanes>,
        rows: &[(usize, f32)],
    ) -> Option<Value> {
        let horizontal = direction == Direction::Rows;
        let tracks = &self.project.tracks;
        let slots = tracks.iter().map(|t| t.clips.len()).max().unwrap_or(0);
        let width = (self.theme.font * 7.).max(86.);
        let height = lanes.map_or((self.theme.font + 18.).max(32.), |l| l.height);
        let header = if horizontal {
            (ui.available_width() * 0.34).clamp(44., width)
        } else {
            height
        };
        let size = if horizontal {
            vec2(
                header + width * slots as f32,
                lanes.map_or(height * tracks.len() as f32, |l| l.body.height()),
            )
        } else {
            vec2(width * tracks.len() as f32, header + height * slots as f32)
        };
        let area = if lanes.is_some() {
            ScrollArea::horizontal()
        } else {
            ScrollArea::both()
        };
        area.id_salt(("session", &self.project.id, horizontal, lanes.is_some()))
            .content_margin(0.)
            .min_scrolled_width(0.)
            .min_scrolled_height(0.)
            .auto_shrink(false)
            .show_viewport(ui, |ui, viewport| {
                ui.set_min_size(size);
                let origin = ui.max_rect().min;
                let window = viewport.translate(origin.to_vec2());
                let mut strip = window;
                let mut grid = window;
                let visible_slots = if horizontal {
                    strip.max.x = (window.left() + header).min(window.right());
                    grid.min.x = strip.right();
                    visible(viewport.left(), viewport.right() - header, width, slots)
                } else {
                    strip.max.y = (window.top() + header).min(window.bottom());
                    grid.min.y = strip.bottom();
                    visible(viewport.top(), viewport.bottom() - header, height, slots)
                };
                let headers = layout::child(
                    ui,
                    strip,
                    ui.id().with("headers"),
                    Layout::top_down(Align::Min),
                );
                let cells = layout::child(
                    ui,
                    grid,
                    ui.id().with("clips"),
                    Layout::top_down(Align::Min),
                );
                let mut request = None;
                let mut track = |index: usize, pos: f32| {
                    let track = &tracks[index];
                    let rect = if horizontal {
                        Rect::from_min_size(pos2(window.left(), pos), vec2(header, height))
                    } else {
                        Rect::from_min_size(pos2(pos, window.top()), vec2(width, header))
                    };
                    if self.cell(&headers, rect, track, None) {
                        request = Some(json!({"op":"select","track":track.id}));
                    }
                    // Slot numbers mean only the existing order within this track.
                    // Empty space has no selection, launch or editing behavior.
                    for slot in visible_slots.clone() {
                        let min = if horizontal {
                            pos2(origin.x + header + slot as f32 * width, pos)
                        } else {
                            pos2(pos, origin.y + header + slot as f32 * height)
                        };
                        let rect = Rect::from_min_size(min, vec2(width, height));
                        if let Some(clip) = track.clips.get(slot) {
                            if self.cell(&cells, rect, track, Some(clip)) {
                                request = Some(json!({
                                    "op":"select","track":track.id,"clip":clip.uid
                                }));
                            }
                        } else {
                            cells.painter().rect_stroke(
                                inset(rect),
                                self.theme.radius,
                                (self.theme.stroke, self.theme.line),
                                StrokeKind::Inside,
                            );
                        }
                    }
                };
                if lanes.is_some() {
                    for &(index, y) in rows {
                        track(index, y);
                    }
                } else if horizontal {
                    for index in visible(viewport.top(), viewport.bottom(), height, tracks.len()) {
                        track(index, origin.y + index as f32 * height);
                    }
                } else {
                    for index in visible(viewport.left(), viewport.right(), width, tracks.len()) {
                        track(index, origin.x + index as f32 * width);
                    }
                }
                request
            })
            .inner
    }

    fn cell(&self, ui: &Ui, bounds: Rect, track: &Track, clip: Option<&Clip>) -> bool {
        let rect = inset(bounds);
        if !ui.is_rect_visible(rect) {
            return false;
        }
        let id = ui
            .id()
            .with((&self.project.id, &track.id, clip.map(|c| &c.uid)));
        let response = ui
            .interact(rect, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let selected = self.status.track.as_ref() == Some(&track.id)
            && clip.is_none_or(|c| self.status.clip.as_ref() == Some(&c.id));
        let color = track_color(track);
        let t = self.theme;
        let painter = ui.painter_at(rect);
        let fill = if selected {
            0.32
        } else if response.hovered() {
            0.24
        } else if clip.is_some() {
            0.16
        } else {
            0.06
        };
        painter.rect_filled(rect, t.radius, t.bg.lerp_to_gamma(color, fill));
        let stroke = if selected {
            Stroke::new(t.stroke.max(1.5), t.feedback())
        } else {
            Stroke::new(t.stroke, t.line.lerp_to_gamma(color, 0.45))
        };
        painter.rect_stroke(rect, t.radius, stroke, StrokeKind::Inside);
        if clip.is_none() {
            painter.vline(rect.left() + 2., rect.y_range(), (3., color));
        }
        let label = match clip {
            None => track.name.as_str(),
            Some(c) => c.media.as_ref().map_or(c.id.as_str(), |region| {
                self.names.clip(track, &region.source)
            }),
        };
        if rect.height() >= 12. {
            painter.text(
                rect.left_center() + vec2(7., 0.),
                Align2::LEFT_CENTER,
                label,
                t.font_id(TextRole::Parameter),
                t.text,
            );
        }
        response.widget_info(|| {
            WidgetInfo::selected(
                WidgetType::SelectableLabel,
                response.enabled(),
                selected,
                label,
            )
        });
        let clicked = response.clicked();
        if response.hovered() || !response.enabled() {
            let details = match clip {
                Some(c) => format!("{} · {}\n{} · {}", track.name, track.id, label, c.uid),
                None => format!("{} · {}", track.name, track.id),
            };
            hint(response, details);
        }
        clicked
    }
}

fn inset(rect: Rect) -> Rect {
    rect.shrink2(vec2(2., (rect.height() * 0.1).min(2.)))
}
