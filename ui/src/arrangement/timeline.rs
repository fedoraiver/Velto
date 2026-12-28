//! Shared beat coordinates, pinned headers and revision-bound gestures.
use super::{Gestures, Theme};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::Status;

#[derive(Default)]
pub(super) struct View {
    offset: Vec2,
    scale: Option<f32>,
    center_row: Option<f32>,
    row_metrics: Option<(f32, f32)>,
    zoom: Option<f32>,
    selection: Option<(u64, velto_protocol::BeatRange)>,
    press: Option<(Pos2, u64)>,
    menu: Option<(Pos2, u64)>,
}

pub(super) struct Geometry {
    pub header: Vec2,
    pub footer: f32,
    pub rows: usize,
    pub row: f32,
    pub keep_center: bool,
    pub length: f64,
    pub bar: u32,
}

#[derive(Clone, Copy)]
pub(super) struct Gesture {
    pub origin: Pos2,
    pub point: Pos2,
    pub drag: bool,
    pub commit: bool,
    pub double: bool,
    pub modifiers: Modifiers,
}

pub(super) struct Timeline {
    pub p: Painter,
    pub view: Rect,
    pub body: Rect,
    pub row: f32,
    pub length: f64,
    pub bar: f64,
    pub scale: f32,
    pub hover: Option<Pos2>,
    pub gesture: Option<Gesture>,
    pub response: Response,
    pub menu: Option<Pos2>,
    pub grid: f64,
    pub style: crate::theme::CanvasStyle,
    division: f64,
    origin: Pos2,
}

fn scrollbar(ui: &mut Ui, axis: usize, rect: Rect, value: &mut f32, max: f32, theme: &Theme) {
    if max <= 0. || !rect.is_positive() {
        return;
    }
    let length = rect.size()[axis];
    let size = (length * length / (length + max))
        .max(18.)
        .min(length * 0.95);
    let scale = (length - size) / max;
    let response = ui.interact(
        rect,
        ui.id().with(("scroll", axis)),
        Sense::click_and_drag(),
    );
    if response.dragged() {
        *value += response.drag_delta()[axis] / scale;
    } else if response.clicked()
        && let Some(pos) = response.interact_pointer_pos()
    {
        *value = (pos[axis] - rect.min[axis] - size / 2.) / scale;
    }
    *value = value.clamp(0., max);
    let mut thumb = rect;
    thumb.min[axis] += *value * scale;
    thumb.max[axis] = thumb.min[axis] + size;
    let color = if response.hovered() || response.dragged() {
        theme.muted
    } else {
        theme.line
    };
    ui.painter().rect_filled(thumb.shrink(1.), 3, color);
}

impl View {
    pub fn zoom(&mut self, multiplier: f32) {
        self.selection = None;
        self.zoom = Some(multiplier);
    }

    pub fn zoom_selection(&mut self, revision: u64, range: velto_protocol::BeatRange) {
        self.zoom = None;
        self.selection = Some((revision, range));
    }

    pub fn center(&mut self, row: f32) {
        self.center_row = Some(row);
    }

    pub fn fit(&mut self) {
        self.selection = None;
        self.scale = None;
        self.offset.x = 0.;
        self.zoom = None;
    }

    pub fn open(
        &mut self,
        ui: &mut Ui,
        geometry: Geometry,
        revision: u64,
        grid: f64,
        gestures: Gestures,
        theme: &Theme,
    ) -> Option<Timeline> {
        let Geometry {
            header,
            row,
            rows,
            keep_center,
            length,
            bar,
            footer,
        } = geometry;
        let (outer, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        ui.painter().rect_filled(outer, 0, theme.panel);
        let view = Rect::from_min_max(outer.min, outer.max - Vec2::splat(8.));
        let body = Rect::from_min_max(view.min + header, view.max - vec2(0., footer));
        if body.width() < 16. || body.height() < 8. || length <= 0. {
            return None;
        }
        let response = ui.interact(view, ui.id().with("surface"), Sense::click_and_drag());
        let old_metrics = self.row_metrics.replace((row, body.height()));
        // Preserve the pitch at the center while resizing a dock or changing key height.
        if keep_center
            && let Some((old_row, old_height)) = old_metrics
            && (row != old_row || body.height() != old_height)
        {
            let center = (self.offset.y + old_height * 0.5) / old_row;
            self.offset.y = center * row - body.height() * 0.5;
        }
        let hover = response.hover_pos();
        let (modifiers, point, pressed, cancel) = ui.input(|i| {
            (
                i.modifiers,
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                i.key_pressed(Key::Escape) || crate::widgets::pointer_cancelled(i),
            )
        });
        if pressed && response.is_pointer_button_down_on() {
            self.press = point.map(|p| (p, revision));
        }
        if cancel || !response.enabled() || self.press.is_some_and(|(_, rev)| rev != revision) {
            self.press = None;
        }
        if response.secondary_clicked() {
            self.menu = point.map(|p| (p, revision));
        }
        let gesture = self.press.and_then(|(origin, rev)| {
            let drag = response.dragged_by(PointerButton::Primary)
                || response.drag_stopped_by(PointerButton::Primary);
            if rev != revision || !(response.clicked() || drag) {
                return None;
            }
            Some(Gesture {
                origin,
                point: point?,
                drag,
                commit: response.clicked() || response.drag_stopped_by(PointerButton::Primary),
                double: response.double_clicked(),
                modifiers,
            })
        });
        if gesture.is_some_and(|g| g.commit) {
            self.press = None;
        }

        // Keep the beat under the pointer stationary when zooming.
        let fit = body.width() / length as f32;
        let scale = self.scale.unwrap_or(fit);
        let mut multiplier = self.zoom.take().unwrap_or(1.);
        let mut pivot = body.width() * 0.5;
        if let Some(cursor) = hover.filter(|_| gesture.is_none()) {
            let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
            if zoom != 1. {
                pivot = (cursor.x - body.left()).clamp(0., body.width());
                multiplier *= if gestures.reverse_zoom {
                    zoom.recip()
                } else {
                    zoom
                };
            }
            if modifiers.shift && scroll.x == 0. {
                self.offset.x -= scroll.y;
            } else {
                self.offset -= scroll;
            }
        }
        if response.dragged_by(PointerButton::Middle) {
            self.offset -= response.drag_delta();
            ui.set_cursor_icon(CursorIcon::Grabbing);
        }
        let limit = 512_f32.max(fit * 4.);
        let mut new_scale = (scale * multiplier).clamp(fit, limit);
        if let Some((rev, range)) = self.selection.take()
            && rev == revision
            && range.within(length)
        {
            new_scale = (body.width() * 0.9 / (range.end - range.start) as f32).clamp(fit, limit);
            self.offset.x = (range.start + range.end) as f32 * 0.5 * new_scale - body.width() * 0.5;
        } else if new_scale != scale {
            self.offset.x = (self.offset.x + pivot) * new_scale / scale - pivot;
        }
        self.scale = (new_scale > fit).then_some(new_scale);
        if let Some(center) = self.center_row.take() {
            self.offset.y = (center + 0.5) * row - body.height() * 0.5;
        }
        let max =
            (vec2(length as f32 * new_scale, row * rows as f32) - body.size()).max(Vec2::ZERO);
        self.offset = self.offset.clamp(Vec2::ZERO, max);
        scrollbar(
            ui,
            0,
            Rect::from_min_max(
                pos2(body.left(), view.bottom()),
                pos2(view.right(), outer.bottom()),
            ),
            &mut self.offset.x,
            max.x,
            theme,
        );
        scrollbar(
            ui,
            1,
            Rect::from_min_max(body.right_top(), pos2(outer.right(), body.bottom())),
            &mut self.offset.y,
            max.y,
            theme,
        );
        let p = ui.painter_at(view);
        p.rect_filled(body, 0, theme.bg);
        Some(Timeline {
            p,
            view,
            body,
            row,
            length,
            bar: bar as f64,
            scale: new_scale,
            origin: body.min - self.offset,
            hover,
            gesture,
            response,
            division: grid,
            style: theme.canvas,
            menu: self
                .menu
                .filter(|(_, rev)| *rev == revision)
                .map(|(pos, _)| pos),
            grid: if modifiers.shift && gestures.shift_bypass_snap {
                0.
            } else {
                grid
            },
        })
    }
}

#[cfg(test)]
#[test]
fn common_edits_zoom_uses_editor_beats_and_follows_focus() {
    let (doc, status) = super::tests::document();
    let mut canvas = super::Canvas::default();
    canvas.select_all(&doc, &status);
    canvas.zoom_selection(&doc, &status, "piano");
    let (revision, range) = canvas.roll.selection.unwrap();
    assert_eq!(revision, doc.revision);
    assert_eq!((range.start, range.end), (0., 2.));
    assert_eq!(canvas.roll.center_row, Some(67.));
    assert!(canvas.tracks.selection.is_none());
    canvas.zoom_selection(&doc, &status, "arrangement");
    let (_, range) = canvas.tracks.selection.unwrap();
    assert_eq!((range.start, range.end), (4., 8.));
    canvas.fit();
    canvas.deselect("piano");
    canvas.zoom_selection(&doc, &status, "piano");
    assert!(canvas.roll.selection.is_none() && canvas.tracks.selection.is_none());
}

impl Timeline {
    pub fn range_guides(&self, theme: &Theme, start: f64, end: f64) {
        if self.style.guides
            && let Some(g) = self.gesture.filter(|g| !g.commit)
        {
            let p = self.p.with_clip_rect(self.body);
            for x in [self.x(start), self.x(end)] {
                p.vline(
                    x,
                    self.body.y_range(),
                    (1., theme.feedback().gamma_multiply(0.6)),
                );
            }
            theme.readout(
                &p,
                self.body.clamp(g.point),
                format!("{start:.3} … {end:.3}"),
            );
        }
    }

    pub fn curve_ruler(&self, pattern: Option<f64>) -> crate::curves::Ruler {
        let start = pattern.unwrap_or_default();
        crate::curves::Ruler {
            pattern,
            left: self.body.left(),
            right: self.body.right(),
            visible: velto_protocol::BeatRange {
                start: start + self.beat(self.body.left()),
                end: start + self.beat(self.body.right()),
            },
        }
    }

    pub fn x(&self, beat: f64) -> f32 {
        self.origin.x + beat as f32 * self.scale
    }

    pub fn y(&self, row: usize) -> f32 {
        self.origin.y + row as f32 * self.row
    }

    pub fn row_at(&self, y: f32) -> usize {
        ((y - self.origin.y) / self.row).floor() as usize
    }

    pub fn beat(&self, x: f32) -> f64 {
        f64::from((x - self.origin.x) / self.scale).clamp(0., self.length)
    }

    pub fn snapped(&self, beat: f64) -> f64 {
        if self.grid > 0. {
            (beat / self.grid).round() * self.grid
        } else {
            beat
        }
    }

    pub fn cell(&self, x: f32) -> f64 {
        let beat = self.beat(x);
        if self.grid > 0. {
            (beat / self.grid).floor() * self.grid
        } else {
            beat
        }
    }

    pub fn transport(&self, start: f64, status: &Status, theme: &Theme) -> Option<Value> {
        if status.looping || status.loop_start > 0. || status.loop_end > 0. {
            let first = (status.loop_start - start).max(0.);
            let last = if status.loop_end == 0. {
                self.length
            } else {
                (status.loop_end - start).min(self.length)
            };
            if first < last {
                let color = if status.looping {
                    theme.accent
                } else {
                    theme.muted
                };
                self.loop_region(first, last, color);
            }
        }
        let gesture = self.gesture?;
        if gesture.origin.x < self.body.left() || gesture.origin.y >= self.body.top() {
            return None;
        }
        let beat = self.beat(gesture.point.x);
        if gesture.drag {
            let origin = self.beat(gesture.origin.x);
            let first = self.snapped(origin.min(beat)).clamp(0., self.length);
            let last = self.snapped(origin.max(beat)).clamp(0., self.length);
            if last - first > 1e-6 {
                self.loop_region(first, last, theme.accent);
                return gesture.commit.then(
                    || json!({"op":"set_transport","loop_start":start+first,"loop_end":start+last}),
                );
            }
        }
        gesture
            .commit
            .then(|| json!({"op":"seek","beat":start + beat}))
    }

    fn loop_region(&self, first: f64, last: f64, color: Color32) {
        let top = self.body.top() - 22.;
        let p = self.p.with_clip_rect(Rect::from_min_max(
            pos2(self.body.left(), top),
            self.body.max,
        ));
        let a = self.x(first);
        let b = self.x(last);
        p.rect_filled(
            Rect::from_min_max(pos2(a, top), pos2(b, self.body.top())),
            0,
            color.gamma_multiply(0.12),
        );
        p.hline(a..=b, top + 1., (2., color));
        for x in [a, b] {
            p.vline(x, top..=self.body.top(), (1., color));
            p.vline(x, self.body.y_range(), (1., color.gamma_multiply(0.45)));
        }
    }

    pub fn playhead(&self, beat: f64, theme: &Theme) {
        let x = self.x(beat);
        if beat < 0. || beat > self.length || x < self.body.left() || x > self.body.right() {
            return;
        }
        let top = self.view.top();
        self.p.vline(x, self.view.y_range(), (1.2, theme.accent));
        self.p.add(Shape::convex_polygon(
            vec![
                pos2(x - 4., top),
                pos2(x + 4., top),
                pos2(x + 4., top + 5.),
                pos2(x, top + 9.),
                pos2(x - 4., top + 5.),
            ],
            theme.accent,
            Stroke::NONE,
        ));
    }

    pub fn ruler(&self, theme: &Theme, project: Option<&velto_protocol::Project>) {
        let top = self.body.top() - 22.;
        let p = self.p.with_clip_rect(Rect::from_min_max(
            pos2(self.body.left(), top),
            self.view.max,
        ));
        use crate::beat_grid::{Meter, Tick};
        let meter = project.map_or(
            Meter::Pattern {
                origin: 0.,
                beats: self.bar,
            },
            Meter::Project,
        );
        let visible = velto_protocol::BeatRange {
            start: self.beat(self.body.left()),
            end: self.beat(self.body.right()),
        };
        let mut next_label = self.body.left();
        meter.ticks(
            visible,
            self.body.width(),
            self.division,
            &theme.canvas,
            |beat, tick| {
                let x = self.x(beat);
                if let Tick::Bar(bar) = tick {
                    p.vline(x, top..=self.body.top(), (1., theme.line));
                    if x >= next_label {
                        let font = theme.font_id(crate::theme::TextRole::Unit);
                        let bounds = p.text(
                            pos2(x + 5., top + 11.),
                            Align2::LEFT_CENTER,
                            bar,
                            font,
                            theme.muted,
                        );
                        next_label = bounds.right() + 8.;
                    }
                } else if tick == Tick::Beat {
                    p.vline(x, self.body.top() - 4. ..=self.body.top(), (1., theme.line));
                }
                p.vline(
                    x,
                    self.body.top()..=self.view.bottom(),
                    theme.grid_line(tick.alpha()),
                );
            },
        );
        self.p
            .vline(self.body.left(), self.view.y_range(), (1., theme.line));
        self.p
            .hline(self.view.x_range(), self.body.top(), (1., theme.line));
    }
}
