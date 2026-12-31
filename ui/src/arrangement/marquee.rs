//! An arrangement drag selects occurrences, including tails crossing the left edge.
//! Resolve indices only within their originating revision, even if focus changes.
use super::*;
use velto_protocol::BeatRange;

#[cfg(test)]
#[path = "split_tests.rs"]
mod split_actions;

#[derive(Clone, Copy)]
pub(super) enum NoteChange {
    Delete,
    Duplicate,
    Transpose(i16),
    Quantize(f64),
}

impl NoteChange {
    pub fn action(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::Duplicate => "duplicate",
            Self::Transpose(_) => "update",
            Self::Quantize(_) => "quantize",
        }
    }
}

pub(super) struct Marquee {
    pub revision: u64,
    pub(super) range: BeatRange,
    pub(super) lanes: std::ops::RangeInclusive<usize>,
    groups: Vec<Group>,
}

struct Group {
    lane: usize,
    clip: usize,
    indices: Vec<usize>,
}

impl Marquee {
    fn bounds(t: &Timeline, g: timeline::Gesture) -> Rect {
        Rect::from_two_pos(g.origin, t.body.clamp(g.point)).intersect(t.body)
    }

    fn beats(t: &Timeline, bounds: Rect) -> Option<BeatRange> {
        if bounds.right() <= t.content().left() || bounds.left() >= t.content().right() {
            return None;
        }
        let range = BeatRange {
            start: t.beat(bounds.left()),
            end: t.beat(bounds.right()),
        };
        range.within(t.length).then_some(range)
    }

    pub fn preview(t: &Timeline, theme: &Theme, g: timeline::Gesture) {
        // Paint the same continuous rectangle used for hits, including margins.
        let bounds = Self::bounds(t, g);
        theme.outline(&t.p.with_clip_rect(t.body), bounds, 0);
        if let Some(range) = Self::beats(t, bounds) {
            t.range_guides(theme, range.start, range.end);
        }
    }

    pub fn drag(
        t: &Timeline,
        project: &Project,
        revision: u64,
        g: timeline::Gesture,
    ) -> Option<Self> {
        let bounds = Self::bounds(t, g);
        let range = Self::beats(t, bounds)?;
        let lanes = t.lanes_in(bounds, project.tracks.len())?;
        let mut groups = Vec::new();
        for lane in lanes.clone() {
            for (i, clip) in project.tracks[lane].clips.iter().enumerate() {
                if !range.overlaps(clip.start, clip.length)
                    || !bounds.intersects(clip_rect(
                        t,
                        t.y(t.slots.start(lane)),
                        clip.start,
                        clip.length,
                    ))
                {
                    continue;
                }
                let indices = clip
                    .notes
                    .iter()
                    .enumerate()
                    .filter_map(|(i, n)| {
                        range.overlaps(clip.start + n.start, n.length).then_some(i)
                    })
                    .collect();
                groups.push(Group {
                    lane,
                    clip: i,
                    indices,
                });
            }
        }
        Some(Self {
            revision,
            range,
            lanes,
            groups,
        })
    }

    pub fn draw(&self, t: &Timeline, theme: &Theme, order: &reorder::Rows<'_>) {
        let p = t.p.with_clip_rect(t.body);
        // A preview can separate selected tracks. Keep the stored selection
        // in project order and outline each contiguous run of visible rows.
        let mut rows = order
            .visible(t)
            .filter_map(|(row, _)| self.lanes.contains(&row.source).then_some(row.top))
            .peekable();
        while let Some(start) = rows.next() {
            let mut end = start + t.row;
            while let Some(next) = rows.next_if(|top| (*top - end).abs() < 0.01) {
                end = next + t.row;
            }
            let rect = Rect::from_min_max(
                pos2(t.x(self.range.start), start),
                pos2(t.x(self.range.end), end),
            );
            theme.outline(&p, rect, 0);
        }
    }

    pub(super) fn targets<'a>(
        &'a self,
        project: &'a Project,
    ) -> impl Iterator<Item = (&'a Track, &'a Clip, &'a [usize])> {
        self.groups.iter().map(|g| {
            let track = &project.tracks[g.lane];
            (track, &track.clips[g.clip], g.indices.as_slice())
        })
    }

    pub fn context(&self, project: &Project, view: &mut Value) {
        let mut clips = Vec::new();
        let mut ids = Vec::new();
        for (_, clip, indices) in self.targets(project) {
            clips.push(&clip.uid);
            ids.extend(indices.iter().map(|&i| &clip.notes[i].id));
        }
        view["range"] = json!(self.range);
        view["tracks"] = json!(
            self.lanes
                .clone()
                .map(|i| &project.tracks[i].id)
                .collect::<Vec<_>>()
        );
        view["clip_uids"] = json!(clips);
        view["note_ids"] = json!(ids);
    }

    pub fn request(&self, doc: &Document, change: NoteChange) -> Option<Value> {
        if doc.revision != self.revision {
            return None;
        }
        let mut edits = Vec::new();
        for (track, clip, indices) in self.targets(doc.project.as_ref()?) {
            if clip.media.is_some() {
                if matches!(change, NoteChange::Delete | NoteChange::Duplicate) {
                    let mut edit = json!({"op":"edit_clip","action":change.action(),"track":track.id,"clip":clip.uid});
                    if matches!(change, NoteChange::Duplicate) {
                        edit["start"] = json!(clip.start + (self.range.end - self.range.start));
                    }
                    edits.push(edit);
                }
                continue;
            }
            let Some(&first) = indices.first() else {
                continue;
            };
            let anchor = &clip.notes[first];
            let mut edit = piano::note_request(doc.revision, change.action(), track, clip, indices);
            edit.as_object_mut()?.remove("revision");
            edit["clip"] = json!(clip.uid);
            match change {
                NoteChange::Transpose(semitones) => {
                    edit["midi"] = json!(i16::from(anchor.midi) + semitones)
                }
                NoteChange::Quantize(grid) => edit["grid"] = json!(grid),
                NoteChange::Duplicate => {
                    edit["start"] = json!(anchor.start + (self.range.end - self.range.start))
                }
                NoteChange::Delete => {}
            }
            edits.push(edit);
        }
        (!edits.is_empty())
            .then(|| json!({"op":"transaction","revision":self.revision,"edits":edits}))
    }
}
