//! Hit-test the original rows. Only painting sees the proposed track positions.
use super::*;

pub(super) struct Drag {
    snapshot: Id,
    ids: Vec<String>,
    source: usize,
    top: f32,
    height: f32,
    previous: usize,
    cancelled: bool,
}

#[derive(Clone, Copy)]
struct Placement {
    source: usize,
    position: usize,
    pointer: Pos2,
}

#[derive(Clone, Copy)]
pub(super) struct Rows<'a> {
    pub doc: &'a Document,
    pub project: &'a Project,
    preview: Option<Placement>,
}

impl Canvas {
    pub(super) fn track_order<'a>(
        &mut self,
        t: &mut Timeline,
        doc: &'a Document,
        project: &'a Project,
    ) -> (Rows<'a>, Option<Value>) {
        let mut rows = Rows {
            doc,
            project,
            preview: None,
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
                    rows.preview = Some(Placement {
                        source,
                        position,
                        pointer: g.point,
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
    // The row number follows the preview. Audibility and clip data use the
    // source index, even when it is outside the visible portion of the list.
    pub fn visible(
        self,
        t: &Timeline,
    ) -> impl Iterator<Item = (usize, usize, &'a Track)> + use<'a> {
        let first = t.row_at(t.body.top());
        let end = t
            .row_at(t.body.bottom())
            .saturating_add(1)
            .min(self.project.tracks.len());
        (first..end).map(move |row| {
            let source = match self.preview {
                Some(p) if row == p.position => p.source,
                Some(p) if p.source <= row && row < p.position => row + 1,
                Some(p) if p.position < row && row <= p.source => row - 1,
                _ => row,
            };
            (row, source, &self.project.tracks[source])
        })
    }

    pub fn highlight(self, ui: &Ui, t: &Timeline, theme: &Theme, zh: bool) {
        let Some(p) = self.preview else { return };
        let bounds = row_bounds(t);
        let painter = t.p.with_clip_rect(bounds);
        let row = Rect::from_x_y_ranges(bounds.x_range(), t.y(p.position)..=t.y(p.position + 1));
        theme.outline(&painter, row, 0);
        let edge = if p.position > p.source {
            row.bottom()
        } else {
            row.top()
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
