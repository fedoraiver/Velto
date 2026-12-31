//! Shared beat coordinates, pinned headers and revision-bound gestures.
use super::{Canvas, Dispatch, Gestures, Theme, mouse};
use crate::zoom::{self, Axis, Command, Kind};
use egui::*;
use serde_json::{Value, json};
use velto_protocol::time_snap::{SnapMode, TimeSnap};
use velto_protocol::{BeatRange, Document, Status};

mod blank;
mod scrub;
#[cfg(test)]
mod zoom_tests;

#[derive(Clone)]
struct PendingSeek {
    surface: Id,
    deadline: f64,
    beat: f64,
}

#[derive(Clone, Default)]
pub(super) struct View {
    axes: Option<(Axis, Axis)>,
    pub points_per_beat: Option<f64>,
    center_row: Option<f32>,
    selection: Option<(u64, Rect)>,
    press: Option<(Pos2, u64)>,
    secondary_press: Option<(Pos2, u64)>,
    menu: Option<(Pos2, u64)>,
    pending_seek: Option<PendingSeek>,
    scrub: Option<scrub::Drag>,
    blank_seek: Option<blank::Seek>,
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
    pub footer: Rect,
    content: Rect,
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
    beat_offset: f32,
    first_row_y: f32,
    scrub_point: Option<Pos2>,
}

pub(super) fn gesture_cancelled(input: &InputState) -> bool {
    input.key_pressed(Key::Escape) || crate::widgets::pointer_cancelled(input)
}

impl View {
    #[cfg(test)]
    pub fn zoom(&mut self, multiplier: f32) {
        let (x, _) = self.axes.as_mut().unwrap();
        let width = x.visible / multiplier;
        x.offset += (x.visible - width) * 0.5;
        x.visible = width;
    }

    pub fn zoom_selection(&mut self, revision: u64, range: BeatRange, first: usize, last: usize) {
        let rect = Rect::from_min_max(
            pos2(range.start as f32, first as f32),
            pos2(range.end as f32, (last + 1) as f32),
        );
        self.selection = rect.is_positive().then_some((revision, rect));
    }

    pub fn center(&mut self, row: f32) {
        self.center_row = Some(row);
    }

    pub fn remap_center(&mut self, map: impl FnOnce(usize) -> usize) {
        if let Some((_, y)) = self.axes {
            let previous = (y.offset + y.visible * 0.5).floor() as usize;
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

    #[cfg(test)]
    pub fn fit(&mut self) {
        self.selection = None;
        self.axes = None;
    }

    fn axes(&mut self, geometry: &Geometry, size: Vec2) -> (Axis, Axis) {
        let beats = geometry.length as f32;
        let rows = geometry.rows.max(1) as f32;
        let default_rows = size.y / geometry.row;
        let mut x = Axis {
            total: beats,
            visible: beats,
            offset: 0.,
            // Even at the end of a long project the retained 5% must remain
            // distinguishable from the end beat in the shared f32 coordinates.
            min_visible: (size.x / 512.)
                .max(beats * 32. * f32::EPSILON)
                .min(beats * 0.25),
            default_visible: beats,
        };
        let mut y = Axis {
            total: rows,
            visible: default_rows,
            offset: 0.,
            min_visible: (default_rows * 0.25).min(rows * 0.25),
            default_visible: default_rows,
        };
        if let Some((time, lanes)) = self.axes {
            // Keep the beat window, including margins. The lane zoom is relative
            // to the configured height, so resizing velocity never stretches keys.
            x.visible = time.visible;
            x.offset = time.offset;
            y.visible = lanes.visible * (default_rows / lanes.default_visible);
            y.offset = lanes.offset;
            if geometry.keep_center {
                y.offset += (lanes.visible - y.visible) * 0.5;
            }
        }
        if let Some(center) = self.center_row.take() {
            y.offset = center + 0.5 - y.visible * 0.5;
        }
        (x, y)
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
            rows,
            keep_center,
            length,
            footer,
            ..
        } = geometry;
        let (outer, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        ui.painter().rect_filled(outer, 0, theme.panel);
        // Leave the velocity divider's four-point upper hit area clear of the bar.
        let gap = if footer > 0. { zoom::BAR + 4. } else { 0. };
        let bottom = if footer > 0. { 0. } else { zoom::BAR };
        let view = Rect::from_min_max(outer.min, outer.max - vec2(zoom::BAR, bottom));
        let body = Rect::from_min_max(view.min + header, view.max - vec2(0., footer + gap));
        if body.width() < 16. || body.height() < 8. || !(length > 0. && length.is_finite()) {
            return None;
        }
        let footer = Rect::from_min_max(body.left_bottom() + vec2(0., gap), view.max);
        let mut response = ui.interact(view, ui.id().with("surface"), Sense::click_and_drag());
        let panel = if keep_center { "piano" } else { "arrangement" };
        let (mut x, mut y) = self.axes(&geometry, body.size());
        let scrub_point = self.advance_scrub(&response, body, revision, &mut x);
        let selection = self.selection.take().and_then(|(rev, rect)| {
            (rev == revision && rect.right() <= x.total && rect.bottom() <= rows as f32)
                .then_some(rect)
        });
        if selection.is_some() {
            zoom::queue(ui.ctx(), panel, Command::Selection);
        }
        let navigating = zoom::navigate(
            ui,
            Id::new(("timeline", panel)),
            panel,
            body,
            &mut x,
            &mut y,
            Kind::Axes,
            selection,
            theme,
        );
        self.axes = Some((x, y));
        let scale = body.width() / x.visible;
        let row = body.height() / y.visible;
        self.points_per_beat = Some(f64::from(scale));
        let origin = body.min - vec2(x.offset * scale, y.offset * row);
        let content = body.intersect(Rect::from_min_max(
            origin,
            body.min + vec2((x.total - x.offset) * scale, (rows as f32 - y.offset) * row),
        ));
        // A primary press can start a box anywhere in the Arrangement body.
        // Editing and secondary gestures still require their real target.
        let accepts = |pos: Pos2, include_blank: bool| {
            if include_blank && !keep_center && body.contains(pos) {
                return true;
            }
            if !view.contains(pos) || (pos.x >= body.left() && !content.x_range().contains(pos.x)) {
                return false;
            }
            if pos.y < body.top() || (footer.is_positive() && footer.contains(pos)) {
                return true;
            }
            pos.y < body.bottom() && content.y_range().contains(pos.y)
        };
        if navigating {
            self.cancel_row_input();
            response.flags = egui::response::Flags::empty();
        }
        let hover = response.hover_pos().filter(|&p| accepts(p, true));
        let (modifiers, point, pressed, cancel) = ui.input(|i| {
            (
                i.modifiers,
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                gesture_cancelled(i),
            )
        });
        if pressed && (response.is_pointer_button_down_on() || response.clicked()) {
            let origin = ui
                .input(|i| i.pointer.press_origin())
                .or(point)
                .filter(|&p| accepts(p, true));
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
            }
            .filter(|&(pos, _)| {
                // The track list has a menu even where there is no row to edit.
                accepts(pos, false)
                    || (!keep_center
                        && (view.left()..body.left()).contains(&pos.x)
                        && (body.top()..body.bottom()).contains(&pos.y))
            });
            if self.menu.is_none() {
                response.flags = egui::response::Flags::empty();
            }
        }
        if !ui.input(|i| i.pointer.secondary_down()) {
            self.secondary_press = None;
        }
        let gesture = self.press.and_then(|(origin, rev)| {
            let drag = response.dragged_by(PointerButton::Primary)
                || response.drag_stopped_by(PointerButton::Primary);
            if rev != revision || !(response.clicked() || drag) || !accepts(origin, true) {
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

        let p = ui.painter_at(view);
        p.rect_filled(body, 0, theme.bg);
        let mut style = theme.canvas;
        style.note_gap = style.note_gap.min(row * 0.5);
        style.clip_gap = style.clip_gap.min(row * 0.5);
        Some(Timeline {
            p,
            view,
            body,
            content,
            footer,
            row,
            length,
            scale,
            beat_offset: x.offset,
            first_row_y: origin.y,
            scrub_point,
            hover,
            press: self.press.map(|(origin, _)| origin),
            gesture,
            response,
            division: grid,
            style,
            menu: self
                .menu
                .filter(|(_, rev)| *rev == revision)
                .map(|(pos, _)| pos),
            snap: TimeSnap {
                mode: mode.effective(gestures.bypass_snap(modifiers)),
                step: grid,
                points_per_beat: f64::from(scale),
                origin: 0.,
            },
        })
    }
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
    pub fn content(&self) -> Rect {
        self.content
    }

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
            left: self.content.left(),
            right: self.content.right(),
            visible: velto_protocol::BeatRange {
                start: start + self.beat(self.content.left()),
                end: start + self.beat(self.content.right()),
            },
        }
    }

    pub fn x(&self, beat: f64) -> f32 {
        self.body.left() + (beat - f64::from(self.beat_offset)) as f32 * self.scale
    }

    pub fn y(&self, row: usize) -> f32 {
        self.y_at(row as f32)
    }

    pub fn y_at(&self, row: f32) -> f32 {
        self.first_row_y + row * self.row
    }

    pub fn row_at(&self, y: f32) -> usize {
        ((y - self.first_row_y) / self.row).floor() as usize
    }

    pub fn beat(&self, x: f32) -> f64 {
        (f64::from(self.beat_offset) + f64::from((x - self.body.left()) / self.scale))
            .clamp(0., self.length)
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
        self.draw_playhead(beat, theme, false);
    }

    fn playhead_x(&self, beat: f64) -> Option<f32> {
        let x = self.x(beat);
        let visible = x.clamp(self.body.left(), self.body.right());
        ((0. ..=self.length).contains(&beat) && (visible - x).abs() < 0.001).then_some(visible)
    }

    fn draw_playhead(&self, beat: f64, theme: &Theme, highlight: bool) {
        let Some(x) = self.playhead_x(beat) else {
            return;
        };
        let top = self.view.top();
        self.p
            .vline(x, top..=self.body.bottom(), (1.2, theme.accent));
        if self.footer.is_positive() {
            self.p.vline(x, self.footer.y_range(), (1.2, theme.accent));
        }
        self.p.add(Shape::convex_polygon(
            vec![
                pos2(x - 4., top),
                pos2(x + 4., top),
                pos2(x + 4., top + 5.),
                pos2(x, top + 9.),
                pos2(x - 4., top + 5.),
            ],
            if highlight {
                theme.feedback()
            } else {
                theme.accent
            },
            if highlight {
                Stroke::new(1., theme.text)
            } else {
                Stroke::NONE
            },
        ));
    }

    pub fn ruler(&self, theme: &Theme, project: &velto_protocol::Project, origin: f64) {
        let top = self.ruler_top();
        let ruler = self.curve_ruler(origin);
        let p = self.p.with_clip_rect(Rect::from_min_max(
            pos2(ruler.left, top),
            pos2(ruler.right, self.view.bottom()),
        ));
        use crate::beat_grid::{Meter, Tick};
        let meter = Meter::Project(project);
        let mut next_label = ruler.left;
        meter.ticks(
            ruler.visible,
            ruler.right - ruler.left,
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
                let line = theme.grid_line(tick.alpha());
                if self.content.is_positive() {
                    p.vline(x, self.content.y_range(), line);
                }
                if self.footer.is_positive() {
                    p.vline(x, self.footer.y_range(), line);
                }
            },
        );
        self.p
            .vline(self.body.left(), self.view.y_range(), (1., theme.line));
        self.p
            .hline(self.view.x_range(), self.body.top(), (1., theme.line));
    }
}
