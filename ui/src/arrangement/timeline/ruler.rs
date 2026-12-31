//! Section names and bar numbers share a seek/draw surface. The loop band
//! below them has its own binding target and never falls through to a seek.
use super::*;
use crate::music_controls::{loop_range, stage_loop};

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Scale,
    Start,
    End,
    Move,
}

#[derive(Clone, Copy)]
pub(super) struct Press {
    surface: Id,
    frame: u64,
    part: Part,
    range: BeatRange,
}

struct Band {
    rect: Rect,
    start: Option<Rect>,
    end: Option<Rect>,
}

impl Band {
    fn new(t: &Timeline, range: BeatRange) -> Option<Self> {
        if !range.within(t.length) || t.content.width() <= 0. {
            return None;
        }
        let visible = t.content.x_range();
        let edge = |beat| {
            let x = t.x(beat);
            let clipped = x.clamp(visible.min, visible.max);
            if (clipped - x).abs() < 0.001 {
                clipped
            } else {
                x
            }
        };
        let left = edge(range.start);
        let right = edge(range.end);
        if right < visible.min || left > visible.max {
            return None;
        }
        let start_visible = visible.contains(left);
        let end_visible = visible.contains(right);
        let mut rect = Rect::from_x_y_ranges(
            left.max(visible.min)..=right.min(visible.max),
            t.ruler_bottom..=t.body.top(),
        );
        // Even a subpixel range needs three distinct grips. Keep the actual
        // beat lines in place, and never invent an edge at a viewport cut.
        if start_visible && end_visible {
            let width = 26_f32.min(t.content.width());
            if rect.width() < width {
                let x = (rect.center().x - width * 0.5)
                    .clamp(visible.min, (visible.max - width).max(visible.min));
                rect.min.x = x;
                rect.max.x = x + width;
            }
        }
        // The track-header divider extends four points into the grid. At
        // beat zero the center of the start grip must still belong to us.
        let grip_left = (t.body.left() + 4.).max(rect.left()).min(rect.right());
        let width = ((rect.right() - grip_left) / 3.).min(8.);
        let grip = |x| Rect::from_x_y_ranges(x..=x + width, rect.y_range());
        Some(Self {
            rect,
            start: start_visible.then(|| grip(grip_left)),
            end: end_visible.then(|| grip(rect.right() - width)),
        })
    }

    fn hit(&self, pos: Pos2) -> Option<Part> {
        let r = self.rect;
        if !r.contains(pos) || pos.y >= r.bottom() {
            return None;
        }
        Some(if self.start.is_some_and(|grip| grip.contains(pos)) {
            Part::Start
        } else if self.end.is_some_and(|grip| grip.contains(pos)) {
            Part::End
        } else {
            Part::Move
        })
    }

    fn paint(&self, t: &Timeline, range: BeatRange, color: Color32, active: Option<Part>) {
        let r = self.rect.shrink2(vec2(0., 1.));
        let p = &t.p;
        p.rect_filled(r, 2, color.gamma_multiply(0.35));
        for (grip, part) in [(self.start, Part::Start), (self.end, Part::End)] {
            if let Some(grip) = grip {
                let grip = grip.shrink2(vec2(0., 1.));
                p.rect_filled(grip, 2, color.gamma_multiply(0.7));
                p.vline(
                    grip.center().x,
                    r.top() + 2. ..=r.bottom() - 2.,
                    (1.5, color),
                );
                if active == Some(part) {
                    p.rect_stroke(grip, 2, (1., color), StrokeKind::Inside);
                }
            }
        }
        if active == Some(Part::Move) {
            p.rect_stroke(r, 2, (1., color), StrokeKind::Inside);
        }
        let p = p.with_clip_rect(t.body);
        for x in [t.x(range.start), t.x(range.end)] {
            p.vline(x, t.body.y_range(), (1., color.gamma_multiply(0.45)));
        }
    }
}

impl Timeline {
    fn loop_bounds(&self, doc: &Document, status: &Status) -> BeatRange {
        let (start, end) = loop_range(&self.response.ctx, doc, status);
        BeatRange {
            start,
            end: if end == 0. { self.length } else { end },
        }
    }

    fn ruler_part(&self, pos: Pos2, range: BeatRange) -> Option<Part> {
        if !self.on_ruler(pos) {
            None
        } else if pos.y < self.ruler_bottom {
            Some(Part::Scale)
        } else {
            Band::new(self, range)?.hit(pos)
        }
    }

    pub(in crate::arrangement) fn ruler_click(
        &self,
        pos: Pos2,
        doc: &Document,
        status: &Status,
    ) -> Dispatch {
        let range = self.loop_bounds(doc, status);
        let Some(part) = self.ruler_part(pos, range) else {
            return Dispatch::Unbound;
        };
        mouse::route(
            &self.response,
            part.target(),
            (
                &status.track,
                &status.clip,
                range.start.to_bits(),
                range.end.to_bits(),
            ),
            json!({"beat":self.beat(pos.x)}),
            false,
        )
    }
}

impl View {
    fn ruler_gesture(
        &mut self,
        t: &Timeline,
        doc: &Document,
        range: BeatRange,
    ) -> Option<(Part, Gesture)> {
        let mut press = self.ruler_press.take();
        let origin = t.press.or_else(|| t.gesture.map(|g| g.origin))?;
        if !t.on_ruler(origin) {
            return None;
        }
        let ctx = &t.response.ctx;
        if ctx.input(|i| i.pointer.secondary_down() || i.pointer.middle_down()) {
            return None;
        }
        let frame = ctx.cumulative_frame_nr();
        let surface = t.response.id.with((
            ctx.viewport_id(),
            &doc.file,
            doc.project.as_ref().map(|p| &p.id),
            doc.revision,
            t.body.left().to_bits(),
            t.body.top().to_bits(),
            t.scale.to_bits(),
            t.beat_offset.to_bits(),
        ));
        if ctx.input(|i| i.pointer.primary_pressed()) {
            press = Some(Press {
                surface,
                frame,
                part: t.ruler_part(origin, range)?,
                range,
            });
        }
        let mut press = press?;
        if press.surface != surface
            || (press.part != Part::Scale && press.range != range)
            || frame > press.frame + 1
        {
            return None;
        }
        if t.press.is_some() {
            press.frame = frame;
            self.ruler_press = Some(press);
        }
        // Only the timeline's primary gesture can preview or commit. A
        // captured playhead drag and a cancelled press supply no gesture.
        Some((press.part, t.gesture?))
    }
}

impl Part {
    fn target(self) -> mouse::Target {
        match self {
            Self::Scale => mouse::Target::ArrangementRuler,
            _ => mouse::Target::ArrangementLoopBand,
        }
    }

    fn drag(self, t: &Timeline, g: Gesture, range: BeatRange) -> Option<BeatRange> {
        let x = g.point.x.clamp(t.content.left(), t.content.right());
        let delta = f64::from(g.point.x - g.origin.x) / f64::from(t.scale);
        if delta == 0. {
            return None;
        }
        let BeatRange { start, end } = range;
        let length = end - start;
        let edge = |at| t.snap.at(at + delta, Some(at));
        let minimum = match t.snap.mode {
            SnapMode::Grid | SnapMode::Relative => t.snap.step,
            _ => 0.001,
        }
        .min(length);
        let next = match self {
            Self::Scale => {
                let a = t.snapped(t.beat(g.origin.x)).clamp(0., t.length);
                let b = t.snapped(t.beat(x)).clamp(0., t.length);
                BeatRange {
                    start: a.min(b),
                    end: a.max(b),
                }
            }
            Self::Start => BeatRange {
                start: edge(start).clamp(0., (end - minimum).max(0.)),
                end,
            },
            Self::End => BeatRange {
                start,
                end: edge(end).clamp((start + minimum).min(t.length), t.length),
            },
            Self::Move => {
                let start = edge(start).clamp(0., (t.length - length).max(0.));
                BeatRange {
                    start,
                    end: (start + length).min(t.length),
                }
            }
        };
        (next.within(t.length)
            && !(BeatRange::same_beat(next.start, range.start)
                && BeatRange::same_beat(next.end, range.end)))
        .then_some(next)
    }
}

impl Canvas {
    pub(in crate::arrangement) fn arrangement_transport(
        &mut self,
        t: &Timeline,
        doc: &Document,
        status: &Status,
        theme: &Theme,
    ) -> Option<Value> {
        let range = t.loop_bounds(doc, status);
        let gesture = self.tracks.ruler_gesture(t, doc, range);
        let active = gesture
            .map(|(part, _)| part)
            .or_else(|| t.hover.and_then(|p| t.ruler_part(p, range)));
        let ctx = &t.response.ctx;
        match active {
            Some(Part::Start | Part::End) => ctx.set_cursor_icon(CursorIcon::ResizeHorizontal),
            Some(Part::Move) => ctx.set_cursor_icon(if gesture.is_some() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            }),
            _ => (),
        }
        let mut shown = range;
        let mut request = None;
        if let Some((part, g)) = gesture {
            if g.drag {
                if let Some(next) = part.drag(t, g, range) {
                    shown = next;
                    if g.commit {
                        let command = match part {
                            Part::Start => json!({"op":"set_transport","loop_start":next.start}),
                            Part::End => json!({"op":"set_transport","loop_end":next.end}),
                            _ => {
                                json!({"op":"set_transport","loop_start":next.start,"loop_end":next.end})
                            }
                        };
                        stage_loop(ctx, doc, &command);
                        request = Some(command);
                    }
                }
            } else if g.commit
                && t.ruler_part(g.point, range).map(Part::target) == Some(part.target())
            {
                request = match t.ruler_click(g.origin, doc, status) {
                    Dispatch::Unbound if part == Part::Scale => {
                        Some(json!({"op":"seek","beat":t.beat(g.point.x)}))
                    }
                    Dispatch::Local => self.deselect_clip(doc, status),
                    Dispatch::ResetLoop => {
                        shown = BeatRange {
                            start: 0.,
                            end: t.length,
                        };
                        Some(Self::reset_range(ctx, doc))
                    }
                    _ => None,
                };
            }
        }
        let slot = Rect::from_x_y_ranges(t.content.x_range(), t.ruler_bottom..=t.body.top());
        t.p.rect_filled(slot, 0, theme.bg);
        if let Some(band) = Band::new(t, shown) {
            let color = if status.looping || shown != range {
                theme.accent
            } else {
                theme.muted
            };
            band.paint(t, shown, color, active);
        }
        request
    }
}
