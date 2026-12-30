//! Shared beat coordinates, pinned headers and revision-bound gestures.
use super::{Canvas, Dispatch, Gestures, Theme, mouse};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::time_snap::{SnapMode, TimeSnap};
use velto_protocol::{Document, Status};

#[derive(Clone)]
struct PendingSeek {
    surface: Id,
    deadline: f64,
    beat: f64,
}

#[derive(Clone, Default)]
pub(super) struct View {
    offset: Vec2,
    scale: Option<f32>,
    pub points_per_beat: Option<f64>,
    center_row: Option<f32>,
    row_metrics: Option<(f32, f32)>,
    zoom: Option<f32>,
    selection: Option<(u64, velto_protocol::BeatRange)>,
    press: Option<(Pos2, u64)>,
    secondary_press: Option<(Pos2, u64)>,
    menu: Option<(Pos2, u64)>,
    pending_seek: Option<PendingSeek>,
}

pub(super) struct Geometry {
    pub header: Vec2,
    pub footer: f32,
    pub rows: usize,
    pub row: f32,
    pub keep_center: bool,
    pub length: f64,
}

#[derive(Clone, Copy)]
pub(super) struct Gesture {
    pub origin: Pos2,
    pub point: Pos2,
    pub drag: bool,
    pub commit: bool,
    pub modifiers: Modifiers,
}

pub(super) struct Timeline {
    pub p: Painter,
    pub view: Rect,
    pub body: Rect,
    pub row: f32,
    pub length: f64,
    pub scale: f32,
    pub hover: Option<Pos2>,
    pub press: Option<Pos2>,
    pub gesture: Option<Gesture>,
    pub response: Response,
    pub menu: Option<Pos2>,
    pub snap: TimeSnap,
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

pub(super) fn gesture_cancelled(input: &InputState) -> bool {
    input.key_pressed(Key::Escape) || crate::widgets::pointer_cancelled(input)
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

    pub fn remap_center(&mut self, map: impl FnOnce(usize) -> usize) {
        if let Some((row, height)) = self.row_metrics {
            let previous = ((self.offset.y + height * 0.5) / row).floor() as usize;
            self.center(map(previous) as f32);
        }
        self.cancel_row_input();
    }

    // Stored pointer positions refer to the old rows.
    pub(super) fn cancel_row_input(&mut self) {
        self.press = None;
        self.secondary_press = None;
        self.menu = None;
    }

    pub fn fit(&mut self) {
        self.selection = None;
        self.scale = None;
        self.offset.x = 0.;
        self.zoom = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open(
        &mut self,
        ui: &mut Ui,
        geometry: Geometry,
        revision: u64,
        grid: f64,
        mode: SnapMode,
        gestures: Gestures,
        theme: &Theme,
    ) -> Option<Timeline> {
        let Geometry {
            header,
            row,
            rows,
            keep_center,
            length,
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
                gesture_cancelled(i),
            )
        });
        if pressed && (response.is_pointer_button_down_on() || response.clicked()) {
            let origin = ui.input(|i| i.pointer.press_origin()).or(point);
            self.press = origin.map(|p| (p, revision));
        }
        if cancel || !response.enabled() || self.press.is_some_and(|(_, rev)| rev != revision) {
            self.press = None;
        }
        if self.pending_seek.is_some()
            && (cancel || !response.enabled() || ui.input(|i| i.pointer.any_pressed()))
        {
            self.pending_seek = None;
        }
        if ui.input(|i| i.pointer.button_pressed(PointerButton::Secondary))
            && (response.is_pointer_button_down_on() || response.secondary_clicked())
        {
            self.secondary_press = ui
                .input(|i| i.pointer.press_origin())
                .or(point)
                .map(|p| (p, revision));
        }
        if cancel
            || !response.enabled()
            || self.secondary_press.is_some_and(|(_, rev)| rev != revision)
        {
            self.secondary_press = None;
        }
        if response.secondary_clicked() {
            self.menu = if response.long_touched() {
                point.map(|p| (p, revision))
            } else {
                self.secondary_press.take()
            };
        }
        if !ui.input(|i| i.pointer.secondary_down()) {
            self.secondary_press = None;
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
                modifiers,
            })
        });
        if gesture.is_some_and(|g| g.commit) || !ui.input(|i| i.pointer.primary_down()) {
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
        self.points_per_beat = Some(f64::from(new_scale));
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
            scale: new_scale,
            origin: body.min - self.offset,
            hover,
            press: self.press.map(|(origin, _)| origin),
            gesture,
            response,
            division: grid,
            style: theme.canvas,
            menu: self
                .menu
                .filter(|(_, rev)| *rev == revision)
                .map(|(pos, _)| pos),
            snap: TimeSnap {
                mode: mode.effective(gestures.bypass_snap(modifiers)),
                step: grid,
                points_per_beat: f64::from(new_scale),
                origin: 0.,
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

impl Canvas {
    pub(super) fn arrangement_transport(
        &mut self,
        t: &Timeline,
        doc: &Document,
        status: &Status,
        theme: &Theme,
    ) -> Option<Value> {
        let transport = t.transport(0., doc, status, theme);
        let click = t
            .gesture
            .filter(|g| g.commit && !g.drag && t.on_ruler(g.origin));
        if click.is_none() && self.tracks.pending_seek.is_none() {
            return transport;
        }
        let ctx = &t.response.ctx;
        let now = ctx.input(|i| i.time);
        let surface =
            t.response
                .id
                .with((ctx.viewport_id(), doc.revision, &status.track, &status.clip));
        if let Some(g) = click {
            match t.ruler_click(g.origin, status) {
                Dispatch::Unbound => return transport,
                Dispatch::Local => return self.deselect_clip(doc, status),
                Dispatch::ResetLoop => return Some(Self::reset_range(ctx, doc)),
                Dispatch::Pending => {
                    // The first release can still be a seek. Wait only when
                    // an eligible double-click binding owns this button.
                    let delay = ctx.options(|o| o.input_options.max_double_click_delay);
                    self.tracks.pending_seek = Some(PendingSeek {
                        surface,
                        deadline: now + delay,
                        beat: t.beat(g.point.x),
                    });
                }
                _ => return None,
            }
        }
        if let Some(seek) = self
            .tracks
            .pending_seek
            .take()
            .filter(|s| s.surface == surface)
        {
            if now >= seek.deadline {
                return Some(json!({"op":"seek","beat":seek.beat}));
            }
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(seek.deadline - now));
            self.tracks.pending_seek = Some(seek);
            return None;
        }
        transport
    }
}

impl Timeline {
    pub fn ruler_top(&self) -> f32 {
        self.body.top() - 22.
    }

    pub fn on_ruler(&self, pos: Pos2) -> bool {
        self.body.x_range().contains(pos.x) && (self.ruler_top()..self.body.top()).contains(&pos.y)
    }

    pub fn ruler_click(&self, pos: Pos2, status: &Status) -> Dispatch {
        mouse::route(
            &self.response,
            mouse::Target::ArrangementRuler,
            (&status.track, &status.clip),
            json!({"beat":self.beat(pos.x)}),
            false,
        )
    }

    pub(super) fn guide_lines(&self, theme: &Theme, start: f64, end: f64) {
        let p = self.p.with_clip_rect(self.body);
        for x in [self.x(start), self.x(end)] {
            p.vline(
                x,
                self.body.y_range(),
                (1., theme.feedback().gamma_multiply(0.6)),
            );
        }
    }

    pub fn range_guides(&self, theme: &Theme, start: f64, end: f64) {
        if self.style.guides
            && let Some(g) = self.gesture.filter(|g| !g.commit)
        {
            let p = self.p.with_clip_rect(self.body);
            self.guide_lines(theme, start, end);
            theme.readout(
                &p,
                self.body.clamp(g.point),
                format!("{start:.3} … {end:.3}"),
            );
        }
    }

    pub fn curve_ruler(&self, start: f64) -> crate::curves::Ruler {
        crate::curves::Ruler {
            snap_origin: start,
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
        self.y_at(row as f32)
    }

    pub fn y_at(&self, row: f32) -> f32 {
        self.origin.y + row * self.row
    }

    pub fn row_at(&self, y: f32) -> usize {
        ((y - self.origin.y) / self.row).floor() as usize
    }

    pub fn beat(&self, x: f32) -> f64 {
        f64::from((x - self.origin.x) / self.scale).clamp(0., self.length)
    }

    pub fn snapped(&self, beat: f64) -> f64 {
        self.snap.at(beat, None)
    }

    pub fn transport(
        &self,
        start: f64,
        doc: &Document,
        status: &Status,
        theme: &Theme,
    ) -> Option<Value> {
        let ctx = &self.response.ctx;
        let (loop_start, loop_end) = crate::music_controls::loop_range(ctx, doc, status);
        let gesture = self
            .gesture
            .filter(|g| g.origin.x >= self.body.left() && g.origin.y < self.body.top());
        if let Some(g) = gesture.filter(|g| g.drag) {
            let origin = self.beat(g.origin.x);
            let beat = self.beat(g.point.x);
            let first = self.snapped(origin.min(beat)).clamp(0., self.length);
            let last = self.snapped(origin.max(beat)).clamp(0., self.length);
            if last - first > 1e-6 {
                self.loop_region(first, last, theme.accent);
                if !g.commit || (start + first, start + last) == (loop_start, loop_end) {
                    return None;
                }
                let command =
                    json!({"op":"set_transport","loop_start":start+first,"loop_end":start+last});
                crate::music_controls::stage_loop(ctx, doc, &command);
                return Some(command);
            }
        }
        if status.looping || loop_start > 0. || loop_end > 0. {
            let first = (loop_start - start).max(0.);
            let last = if loop_end == 0. {
                self.length
            } else {
                (loop_end - start).min(self.length)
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
        gesture
            .filter(|g| g.commit)
            .map(|g| json!({"op":"seek","beat":start + self.beat(g.point.x)}))
    }

    fn loop_region(&self, first: f64, last: f64, color: Color32) {
        let top = self.ruler_top();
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

    pub fn ruler(&self, theme: &Theme, project: &velto_protocol::Project, origin: f64) {
        let top = self.ruler_top();
        let p = self.p.with_clip_rect(Rect::from_min_max(
            pos2(self.body.left(), top),
            self.view.max,
        ));
        use crate::beat_grid::{Meter, Tick};
        let meter = Meter::Project(project);
        let visible = velto_protocol::BeatRange {
            start: origin + self.beat(self.body.left()),
            end: origin + self.beat(self.body.right()),
        };
        let mut next_label = self.body.left();
        meter.ticks(
            visible,
            self.body.width(),
            self.division,
            &theme.canvas,
            |beat, tick| {
                let x = self.x(beat - origin);
                if let Tick::Bar(bar) = tick {
                    p.vline(x, top..=self.body.top(), (1., theme.line));
                    if x >= next_label {
                        let font = theme.font_id(crate::theme::TextRole::Unit);
                        let label = if bar == 1
                            || project
                                .time_map
                                .meters
                                .binary_search_by_key(&bar, |m| m.bar)
                                .is_ok()
                        {
                            let (n, d) = project.meter_at(beat);
                            format!("{bar}  {n}/{d}")
                        } else {
                            bar.to_string()
                        };
                        let bounds = p.text(
                            pos2(x + 5., top + 11.),
                            Align2::LEFT_CENTER,
                            label,
                            font,
                            theme.muted,
                        );
                        next_label = bounds.right() + 8.;
                    }
                } else if matches!(tick, Tick::Group | Tick::Accent) {
                    let color = if tick == Tick::Accent {
                        theme.accent
                    } else {
                        theme.muted
                    };
                    p.vline(x, self.body.top() - 9. ..=self.body.top(), (1.5, color));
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
