//! Hit-test the original rows. Only painting sees the proposed track positions.
use super::*;

pub(super) struct Drag {
    snapshot: Id,
    ids: Vec<String>,
    source: usize,
    top: f32,
    height: f32,
    previous: usize,
    motion: Motion,
    cancelled: bool,
}

// Indexed by the ordered IDs captured at press. Use row units so a scroll
// or resize changes the viewport without changing the transition.
struct Motion {
    target: usize,
    from: Vec<f32>,
    start: f64,
    progress: f32,
}

impl Motion {
    fn settled(target: usize) -> Self {
        Self {
            target,
            from: Vec::new(),
            start: 0.,
            progress: 1.,
        }
    }

    fn advance(&mut self, source: usize, count: usize, target: usize, now: f64) -> bool {
        if target != self.target {
            // Retarget from the last painted positions, including rows that
            // are still moving back from an earlier insertion point.
            let previous = self.target;
            self.from.resize(count, 0.);
            for (i, from) in self.from.iter_mut().enumerate() {
                let end = destination(i, source, previous) as f32;
                *from = lerp(*from..=end, self.progress);
            }
            self.target = target;
            self.start = now;
        } else if self.progress == 1. {
            return false;
        }
        // Match layout::preview::Motion for tab reordering, including the
        // first frame's advance when a new target is acquired.
        let t = ((now - self.start + 1. / 60.) / 0.16).clamp(0., 1.) as f32;
        self.progress = 1. - (1. - t).powi(3);
        t < 1.
    }

    fn row(&self, index: usize, source: usize) -> f32 {
        let end = destination(index, source, self.target) as f32;
        if self.progress == 1. {
            end
        } else {
            lerp(self.from[index]..=end, self.progress)
        }
    }
}

fn destination(index: usize, source: usize, target: usize) -> usize {
    if index == source {
        target
    } else if source < index && index <= target {
        index - 1
    } else if target <= index && index < source {
        index + 1
    } else {
        index
    }
}

#[derive(Clone, Copy)]
struct Placement {
    source: usize,
    position: usize,
    pointer: Pos2,
    top: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Row {
    pub position: usize,
    pub source: usize,
    pub top: f32,
    pub lifted: bool,
}

pub(super) struct Rows<'a> {
    pub doc: &'a Document,
    pub project: &'a Project,
    preview: Option<Placement>,
    moving: Option<Vec<Row>>,
}

impl Canvas {
    pub(super) fn track_order<'a>(
        &mut self,
        t: &mut Timeline,
        doc: &'a Document,
        project: &'a Project,
        animate: bool,
    ) -> (Rows<'a>, Option<Value>) {
        let mut rows = Rows {
            doc,
            project,
            preview: None,
            moving: None,
        };
        let ctx = &t.response.ctx;
        let snapshot =
            t.response
                .id
                .with((ctx.viewport_id(), &doc.file, &project.id, doc.revision));
        if ctx.input(|i| i.pointer.primary_pressed()) {
            self.track_drag = t.press.and_then(|origin| {
                let Hit::Header(_) = hit(t, project, origin) else {
                    return None;
                };
                let source = t.row_at(origin.y);
                Some(Drag {
                    snapshot,
                    ids: project
                        .tracks
                        .iter()
                        .map(|track| track.id.clone())
                        .collect(),
                    source,
                    top: t.y(0),
                    height: t.row,
                    previous: source,
                    motion: Motion::settled(source),
                    cancelled: doc.error.is_some(),
                })
            });
        }

        // The timeline owns capture, including cancellation and revision changes.
        let Some(mut drag) = self.track_drag.take() else {
            return (rows, None);
        };
        drag.cancelled |= snapshot != drag.snapshot
            || doc.error.is_some()
            || !project.tracks.iter().map(|track| &track.id).eq(&drag.ids);
        let mut request = None;
        if let Some(g) = t.gesture.filter(|g| g.drag) {
            // Even an invalid drop belongs to this header, never to the clip or
            // selection that happens to occupy the press point in a later frame.
            t.gesture = None;
            if !drag.cancelled && row_bounds(t).contains(g.point) {
                let source = drag.source;
                let position = drag.position(g.point.y);
                if !g.commit {
                    if !animate {
                        drag.motion = Motion::settled(position);
                    } else if drag.motion.advance(
                        source,
                        drag.ids.len(),
                        position,
                        ctx.input(|i| i.time),
                    ) {
                        rows.animate(t, source, &drag.motion);
                        ctx.request_repaint();
                    }
                    rows.preview = Some(Placement {
                        source,
                        position,
                        pointer: g.point,
                        top: t.y_at(drag.motion.row(source, source)),
                    });
                } else if position != source {
                    request = Some(json!({
                        "op":"transaction", "revision":doc.revision,
                        "edits":[{"op":"edit_track", "action":"update",
                                  "track":drag.ids[source], "position":position}]
                    }));
                }
            }
        }
        if t.press.is_some() {
            if rows.preview.is_none() {
                drag.motion = Motion::settled(drag.source);
            }
            self.track_drag = Some(drag);
        }
        (rows, request)
    }
}

impl Drag {
    fn position(&mut self, y: f32) -> usize {
        // Count midpoints above the pointer, excluding the row being moved.
        let gap = (((y - self.top) / self.height).round() as usize).min(self.ids.len());
        let next = gap - usize::from(gap > self.source);
        if next.abs_diff(self.previous) == 1 {
            let boundary = next.min(self.previous);
            let row = boundary + usize::from(boundary >= self.source);
            let midpoint = self.top + (row as f32 + 0.5) * self.height;
            if (y - midpoint).abs() < 4. {
                return self.previous;
            }
        }
        self.previous = next;
        next
    }
}

fn row_bounds(t: &Timeline) -> Rect {
    Rect::from_min_max(pos2(t.view.left(), t.body.top()), t.body.right_bottom())
        .intersect(t.p.clip_rect())
}

impl<'a> Rows<'a> {
    fn animate(&mut self, t: &Timeline, source: usize, motion: &Motion) {
        // Neighbors can enter the viewport by one row from either edge.
        // The dragged track can cross the entire view. Paint it last.
        let first = t.row_at(t.body.top()).saturating_sub(1);
        let end = t
            .row_at(t.body.bottom())
            .saturating_add(2)
            .min(self.project.tracks.len());
        let mut rows = Vec::with_capacity(end.saturating_sub(first) + 1);
        for index in (first..end).filter(|&i| i != source).chain([source]) {
            let top = t.y_at(motion.row(index, source));
            if top < t.body.bottom() && top + t.row > t.body.top() {
                rows.push(Row {
                    position: destination(index, source, motion.target),
                    source: index,
                    top,
                    lifted: index == source,
                });
            }
        }
        self.moving = Some(rows);
    }

    pub fn visible<'b>(
        &'b self,
        t: &Timeline,
    ) -> impl Iterator<Item = (Row, &'a Track)> + use<'a, 'b> {
        let first = t.row_at(t.body.top());
        let end = t
            .row_at(t.body.bottom())
            .saturating_add(1)
            .min(self.project.tracks.len());
        let still = if self.moving.is_none() {
            first..end
        } else {
            0..0
        };
        let (origin, height) = (t.y(0), t.row);
        let rows = still.map(move |position| Row {
            position,
            // Invert the proposed move to recover the original track.
            source: self
                .preview
                .map_or(position, |p| destination(position, p.position, p.source)),
            top: origin + position as f32 * height,
            lifted: false,
        });
        let project = self.project;
        rows.chain(self.moving.iter().flatten().copied())
            .map(move |row| (row, &project.tracks[row.source]))
    }

    pub fn highlight(&self, ui: &Ui, t: &Timeline, theme: &Theme, zh: bool) {
        let Some(p) = self.preview else { return };
        let bounds = row_bounds(t);
        let painter = t.p.with_clip_rect(bounds);
        let row = Rect::from_x_y_ranges(bounds.x_range(), p.top..=p.top + t.row);
        theme.outline(&painter, row, 0);
        let edge = if p.position > p.source {
            t.y(p.position + 1)
        } else {
            t.y(p.position)
        };
        painter.hline(
            bounds.x_range(),
            edge.clamp(bounds.top(), bounds.bottom()),
            (3., theme.feedback()),
        );
        if t.style.guides {
            theme.readout(
                &painter,
                p.pointer,
                format!("{}  {} → {}", tr(zh, "Track"), p.source + 1, p.position + 1),
            );
        }
        cursor::mark(ui, bounds, Kind::Move);
    }
}
