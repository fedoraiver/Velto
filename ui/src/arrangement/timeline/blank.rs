//! Arrangement margins are valid selection origins, never synthetic beats or tracks.
use super::*;
use crate::arrangement::{Tool, reorder, selected};
use std::ops::RangeInclusive;

impl Timeline {
    pub(in crate::arrangement) fn beat_at(&self, x: f32) -> Option<f64> {
        self.content.x_range().contains(x).then(|| self.beat(x))
    }

    pub(in crate::arrangement) fn lane_at(&self, y: f32) -> Option<usize> {
        // Check the signed coordinate before row_at can saturate to row zero.
        (self.content.top()..self.content.bottom())
            .contains(&y)
            .then(|| self.row_at(y))
    }

    pub(in crate::arrangement) fn lanes_in(
        &self,
        bounds: Rect,
        count: usize,
    ) -> Option<RangeInclusive<usize>> {
        let top = bounds.top().max(self.content.top());
        let bottom = bounds.bottom().min(self.content.bottom());
        if bottom < top || (bottom == top && bounds.height() > 0.) {
            return None;
        }
        // A child automation row has no clip. Round the leading edge up to
        // the next track and the trailing edge down to the previous track.
        let row = self.lane_at(top)?;
        let owner = self.slots.owner(row);
        let first = owner + usize::from(self.slots.start(owner) != row);
        let mut last = self
            .slots
            .owner(self.row_at(bottom))
            .min(count.checked_sub(1)?);
        if bottom > top && self.y(self.slots.start(last)) >= bottom {
            last = last.checked_sub(1)?;
        }
        (first <= last).then_some(first..=last)
    }
}

#[derive(Clone)]
pub(super) struct Seek {
    frame: u64,
    surface: Id,
    before: Id,
    after: Id,
    beat: f64,
}

fn selection(status: &Status) -> Id {
    Id::new((status.track.as_deref(), status.clip.as_deref()))
}

fn surface(t: &Timeline, doc: &Document, status: &Status) -> Id {
    // The surface ID already includes the file and project. A stopped
    // transport moving between frames is another seek, not playback progress.
    t.response.id.with((
        t.response.ctx.viewport_id(),
        doc.revision,
        (!status.playing).then(|| status.beat.to_bits()),
    ))
}

impl View {
    pub(in crate::arrangement) fn blank_click(
        &mut self,
        t: &Timeline,
        order: &reorder::Rows<'_>,
        status: &Status,
        pos: Pos2,
    ) -> Option<Value> {
        let beat = t.beat_at(pos.x);
        let track = t
            .lane_at(pos.y)
            .and_then(|row| t.slots.track(row))
            .and_then(|i| order.track_at(i));
        // With no row, retain the current track only to clear a focused clip.
        let Some(track) = track.or_else(|| selected(order.doc, status).map(|(track, _)| track))
        else {
            return beat.map(|beat| json!({"op":"seek","beat":beat}));
        };
        if let Some(beat) = beat {
            // Selection and transport use separate session commands. The panel
            // can return only one request per frame, so seek on the next one.
            let ctx = &t.response.ctx;
            self.blank_seek = Some(Seek {
                frame: ctx.cumulative_frame_nr(),
                surface: surface(t, order.doc, status),
                before: selection(status),
                after: Id::new((Some(track.id.as_str()), None::<&str>)),
                beat,
            });
            ctx.request_repaint();
        }
        Some(json!({"op":"select","track":track.id}))
    }

    pub(in crate::arrangement) fn take_blank_seek(
        &mut self,
        t: &Timeline,
        doc: &Document,
        status: &Status,
        tool: Tool,
    ) -> Option<Value> {
        let ctx = &t.response.ctx;
        let frame = ctx.cumulative_frame_nr();
        let pending = self.blank_seek.as_ref()?;
        let owner = surface(t, doc, status);
        if pending.frame == frame && pending.surface == owner {
            return None;
        }
        let seek = self.blank_seek.take()?;
        let current = selection(status);
        if frame != seek.frame + 1
            || seek.surface != owner
            || (current != seek.before && current != seek.after)
            || tool != Tool::Select
            || !t.response.enabled()
            || ctx.text_edit_focused()
            || Popup::is_any_open(ctx)
            || ctx.input(|i| {
                gesture_cancelled(i)
                    || i.pointer.any_pressed()
                    || i.events.iter().any(|e| {
                        matches!(
                            e,
                            Event::Key { pressed: true, .. }
                                | Event::MouseWheel { .. }
                                | Event::Zoom(_)
                                | Event::Text(_)
                                | Event::Paste(_)
                        )
                    })
            })
        {
            return None;
        }
        Some(json!({"op":"seek","beat":seek.beat}))
    }
}
