//! Arrangement and Mixer capture their own gestures and share the released order.
use super::*;
use crate::{preview, theme::Transition};
use std::sync::Arc;

pub(crate) fn cancelled(input: &InputState) -> bool {
    timeline::gesture_cancelled(input)
        || input.pointer.secondary_down()
        || input.pointer.middle_down()
}

fn key(doc: &Document) -> Id {
    Id::new((
        "track-order",
        &doc.file,
        doc.project.as_ref().map(|p| &p.id),
    ))
}

#[derive(Clone)]
struct Snapshot {
    project: Id,
    revision: u64,
    ids: Arc<[String]>,
}

impl Snapshot {
    fn matches(&self, doc: &Document) -> bool {
        doc.error.is_none()
            && self.revision == doc.revision
            && self.project == key(doc)
            && doc.project.as_ref().is_some_and(|project| {
                project
                    .tracks
                    .iter()
                    .map(|track| &track.id)
                    .eq(self.ids.iter())
            })
    }
}

#[derive(Clone)]
pub(crate) struct Drag {
    pub(crate) owner: Id,
    snapshot: Snapshot,
    pub(crate) source: usize,
    origin: f32,
    stride: f32,
    previous: usize,
    motion: Motion,
    cancelled: bool,
}

// Indexed by the ordered IDs captured at press. Use slot units so a scroll
// or resize changes the viewport without changing the transition.
#[derive(Clone)]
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
        self.progress = Transition::Reorder.progress(now - self.start);
        self.progress < 1.
    }

    fn slot(&self, index: usize, source: usize) -> f32 {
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
pub(crate) struct Placement {
    pub(crate) source: usize,
    pub(crate) position: usize,
}

impl Placement {
    pub(crate) fn slot(self, index: usize) -> usize {
        destination(index, self.source, self.position)
    }

    pub(crate) fn edge(self) -> usize {
        self.position + usize::from(self.position > self.source)
    }

    pub(crate) fn label(self, zh: bool) -> String {
        format!(
            "{}  {} → {}",
            tr(zh, "Track"),
            self.source + 1,
            self.position + 1
        )
    }
}

pub(crate) fn pending(ctx: &Context, doc: &Document) -> Option<Placement> {
    let key = key(doc);
    let (snapshot, placement) = preview::get::<(Snapshot, Placement)>(ctx, key)?;
    if snapshot.matches(doc) {
        Some(placement)
    } else {
        preview::clear(ctx, key);
        None
    }
}

// A sibling panel may have already painted this pass before the owner
// processes the release. Only that case needs a second layout pass.
pub(crate) fn observe_release(ctx: &Context, doc: &Document) {
    if ctx.input(|i| i.pointer.primary_released()) {
        let pass = (ctx.viewport_id(), ctx.cumulative_pass_nr());
        ctx.data_mut(|d| d.insert_temp(key(doc), pass));
    }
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
    guide: Option<(Pos2, f32)>,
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
        let ctx = &t.response.ctx;
        let mut rows = Rows {
            doc,
            project,
            preview: pending(ctx, doc),
            guide: None,
            moving: None,
        };
        let owner = t.response.id.with(ctx.viewport_id());
        let input = owner.with("row-input");
        if rows.preview.is_some() {
            self.track_drag = None;
            // A second drag cannot use the old document's lane indices.
            t.gesture = t.gesture.filter(|g| !g.drag || g.origin.y < t.body.top());
            if t.press.is_some() || t.menu.is_some() || ctx.input(|i| i.pointer.secondary_down()) {
                ctx.data_mut(|d| d.insert_temp(input, true));
            }
            return (rows, None);
        }
        // A press on a preview must not resolve against another track on rollback.
        if ctx.data_mut(|d| d.remove_temp::<bool>(input)).is_some()
            && !ctx.input(|i| i.pointer.any_pressed())
        {
            self.tracks.cancel_row_input();
            t.press = None;
            t.gesture = None;
            t.menu = None;
        }
        if ctx.input(|i| i.pointer.primary_pressed()) {
            self.track_drag = t.press.and_then(|origin| {
                let Hit::Header(_) = hit(t, &rows, origin) else {
                    return None;
                };
                let source = t.row_at(origin.y);
                Some(Drag::new(owner, doc, project, source, t.y(0), t.row))
            });
        }

        // The timeline owns capture, including cancellation and revision changes.
        let Some(mut drag) = self.track_drag.take() else {
            observe_release(ctx, doc);
            return (rows, None);
        };
        drag.cancelled |= owner != drag.owner || !drag.snapshot.matches(doc);
        if let Some(g) = t.gesture.filter(|g| g.drag) {
            // Even an invalid drop belongs to this header, never to the clip or
            // selection that happens to occupy the press point in a later frame.
            t.gesture = None;
            if !drag.cancelled && row_bounds(t).contains(g.point) {
                let source = drag.source;
                let placement = drag.placement(g.point.y);
                if !g.commit {
                    if drag.advance(ctx, placement, animate) {
                        rows.animate(t, source, &drag.motion);
                    }
                    rows.guide = Some((g.point, t.y_at(drag.slot(source))));
                    rows.preview = Some(placement);
                } else {
                    let command = drag.release(ctx, doc, placement);
                    rows.preview = command.as_ref().map(|_| placement);
                    return (rows, command);
                }
            }
        }
        if t.press.is_some() {
            if rows.preview.is_none() {
                drag.motion = Motion::settled(drag.source);
            }
            self.track_drag = Some(drag);
        }
        (rows, None)
    }
}

impl Drag {
    pub(crate) fn new(
        owner: Id,
        doc: &Document,
        project: &Project,
        source: usize,
        origin: f32,
        stride: f32,
    ) -> Self {
        Self {
            owner,
            snapshot: Snapshot {
                project: key(doc),
                revision: doc.revision,
                ids: project.tracks.iter().map(|t| t.id.clone()).collect(),
            },
            source,
            origin,
            stride,
            previous: source,
            motion: Motion::settled(source),
            cancelled: doc.error.is_some(),
        }
    }

    pub(crate) fn valid(&self, doc: &Document) -> bool {
        !self.cancelled && self.snapshot.matches(doc)
    }

    pub(crate) fn placement(&mut self, point: f32) -> Placement {
        // Count original midpoints before the pointer, excluding the moving track.
        let gap =
            (((point - self.origin) / self.stride).round() as usize).min(self.snapshot.ids.len());
        let next = gap - usize::from(gap > self.source);
        if next.abs_diff(self.previous) == 1 {
            let boundary = next.min(self.previous);
            let row = boundary + usize::from(boundary >= self.source);
            let midpoint = self.origin + (row as f32 + 0.5) * self.stride;
            if (point - midpoint).abs() >= 4. {
                self.previous = next;
            }
        } else {
            self.previous = next;
        }
        Placement {
            source: self.source,
            position: self.previous,
        }
    }

    pub(crate) fn advance(&mut self, ctx: &Context, placement: Placement, animate: bool) -> bool {
        if !animate {
            self.motion = Motion::settled(placement.position);
        } else if self.motion.advance(
            self.source,
            self.snapshot.ids.len(),
            placement.position,
            ctx.input(|i| i.time),
        ) {
            ctx.request_repaint();
            return true;
        }
        false
    }

    pub(crate) fn slot(&self, index: usize) -> f32 {
        self.motion.slot(index, self.source)
    }

    pub(crate) fn release(
        self,
        ctx: &Context,
        doc: &Document,
        placement: Placement,
    ) -> Option<Value> {
        if placement.position == self.source || !self.valid(doc) {
            return None;
        }
        let command = json!({
            "op":"transaction", "revision":doc.revision,
            "edits":[{"op":"edit_track", "action":"update",
                      "track":self.snapshot.ids[self.source], "position":placement.position}]
        });
        let key = self.snapshot.project;
        preview::stage(
            ctx,
            key,
            &command,
            preview::Until::Document(doc.revision),
            (self.snapshot, placement),
        );
        let pass = (ctx.viewport_id(), ctx.cumulative_pass_nr());
        if ctx.data(|d| d.get_temp::<(ViewportId, u64)>(key)) == Some(pass) {
            ctx.request_discard("Show the released track order in both panels");
        }
        Some(command)
    }
}

fn row_bounds(t: &Timeline) -> Rect {
    Rect::from_min_max(pos2(t.view.left(), t.body.top()), t.body.right_bottom())
        .intersect(t.p.clip_rect())
}

impl<'a> Rows<'a> {
    pub fn track_at(&self, position: usize) -> Option<&'a Track> {
        // Capture uses the original geometry. Once released, hover and clicks
        // must refer to the track now displayed at the pointer.
        let index = match self.preview {
            Some(p) if self.guide.is_none() => destination(position, p.position, p.source),
            _ => position,
        };
        self.project.tracks.get(index)
    }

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
            let top = t.y_at(motion.slot(index, source));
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
        let Some((pointer, top)) = self.guide else {
            return;
        };
        let bounds = row_bounds(t);
        let painter = t.p.with_clip_rect(bounds);
        let row = Rect::from_x_y_ranges(bounds.x_range(), top..=top + t.row);
        theme.outline(&painter, row, 0);
        let edge = t.y(p.edge());
        painter.hline(
            bounds.x_range(),
            edge.clamp(bounds.top(), bounds.bottom()),
            (3., theme.feedback()),
        );
        if t.style.guides {
            theme.readout(&painter, pointer, p.label(zh));
        }
        cursor::mark(ui, bounds, Kind::Move);
    }
}
