//! Physical rows are used only for layout. Track operations always use project indices.
use super::*;
use std::sync::Arc;

#[derive(Clone, Default, PartialEq)]
pub(super) struct Slots(Arc<[usize]>);

impl Slots {
    pub fn new(project: &Project, lanes: &crate::curves::Tracks) -> Self {
        if !lanes.expanded() {
            return Self::default();
        }
        let mut starts = Vec::with_capacity(project.tracks.len() + 1);
        starts.push(0);
        for track in &project.tracks {
            starts.push(starts.last().unwrap() + 1 + 2 * lanes.count(&track.id));
        }
        Self(starts.into())
    }

    // The sentinel after the last track is also the start of the blank region.
    pub fn start(&self, track: usize) -> usize {
        self.0.get(track).copied().unwrap_or(track)
    }

    pub fn height(&self, track: usize) -> usize {
        self.start(track + 1) - self.start(track)
    }

    pub fn owner(&self, row: usize) -> usize {
        if self.0.is_empty() {
            row
        } else {
            self.0.partition_point(|&start| start <= row) - 1
        }
    }

    pub fn track(&self, row: usize) -> Option<usize> {
        let index = self.owner(row);
        (self.start(index) == row).then_some(index)
    }

    pub fn placed(&self, index: usize, source: usize, target: usize) -> usize {
        let top = self.start(index);
        let height = self.height(source);
        if index == source {
            if target > source {
                self.start(target + 1) - height
            } else {
                self.start(target)
            }
        } else if source < index && index <= target {
            top - height
        } else if target <= index && index < source {
            top + height
        } else {
            top
        }
    }

    pub fn reorder(&mut self, placement: reorder::Placement) {
        if self.0.is_empty() {
            return;
        }
        let mut next = vec![0; self.0.len()];
        for index in 0..next.len() - 1 {
            let position = reorder::destination(index, placement.source, placement.position);
            next[position] = self.placed(index, placement.source, placement.position);
        }
        *next.last_mut().unwrap() = *self.0.last().unwrap();
        self.0 = next.into();
    }
}

impl Canvas {
    pub(super) fn automation_rows(&mut self, t: &Timeline, order: &reorder::Rows<'_>) {
        let clip = Rect::from_min_max(pos2(t.view.left(), t.body.top()), t.body.right_bottom());
        for (row, _) in order.visible(t) {
            self.automation.rows.push(crate::curves::TrackRow {
                source: row.source,
                button: headers::automation(t, row.top),
                clip,
                ruler: t.curve_ruler(0.),
                snap: t.snap,
                top: row.top,
                height: t.row,
                moving: order.preview.is_some(),
            });
        }
    }

    pub(crate) fn automation_hover(&mut self, pos: Pos2, track: &str, address: &str, beat: f64) {
        self.piano_hover_focus = false;
        self.hovered_panel = "arrangement";
        self.mouse = json!({"track": track, "address": address, "beat": beat, "x":pos.x,"y":pos.y});
    }

    pub(crate) fn reveal_automation(&mut self, project: &Project, track: &str, lane: usize) {
        if let Some(index) = project.tracks.iter().position(|t| t.id == track) {
            let slots = Slots::new(project, &self.automation);
            self.tracks.reveal(slots.start(index) + 2 + 2 * lane);
        }
        self.tracks.cancel_row_input();
        self.track_drag = None;
    }
}
