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
    explicit: bool,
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
                let r = clip_rect(t, t.y(t.slots.start(lane)), clip.start, clip.length);
                if !range.overlaps(clip.start, clip.length)
                    || r.top() >= bounds.bottom()
                    || r.bottom() <= bounds.top()
                {
                    continue;
                }
                // The live preview only needs placements. Resolve note occurrences on release.
                let indices = if g.commit {
                    clip.notes
                        .iter()
                        .enumerate()
                        .filter_map(|(i, n)| {
                            range.overlaps(clip.start + n.start, n.length).then_some(i)
                        })
                        .collect()
                } else {
                    Vec::new()
                };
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
            explicit: false,
            groups,
        })
    }

    pub fn time_range(&self) -> Option<BeatRange> {
        (!self.explicit).then_some(self.range)
    }

    pub fn members(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.groups.iter().map(|g| (g.lane, g.clip))
    }

    pub fn contains(&self, lane: usize, clip: usize) -> bool {
        self.groups
            .binary_search_by_key(&(lane, clip), |g| (g.lane, g.clip))
            .is_ok()
    }

    // Disjoint selections have a bounding box for Fit, but no continuous edit range.
    fn explicit(project: &Project, revision: u64, mut groups: Vec<Group>) -> Option<Self> {
        groups.sort_by_key(|g| (g.lane, g.clip));
        groups.dedup_by(|later, first| {
            if (later.lane, later.clip) != (first.lane, first.clip) {
                return false;
            }
            first.indices.append(&mut later.indices);
            first.indices.sort_unstable();
            first.indices.dedup();
            true
        });
        let lanes = groups.first()?.lane..=groups.last()?.lane;
        let mut range = BeatRange {
            start: f64::INFINITY,
            end: 0.,
        };
        for g in &groups {
            let clip = &project.tracks[g.lane].clips[g.clip];
            range.start = range.start.min(clip.start);
            range.end = range.end.max(clip.start + clip.length);
        }
        Some(Self {
            revision,
            range,
            lanes,
            groups,
            explicit: true,
        })
    }

    pub fn extend(mut self, project: &Project, other: Option<Self>) -> Option<Self> {
        if let Some(other) = other {
            self.groups.extend(other.groups);
        }
        Self::explicit(project, self.revision, self.groups)
    }

    pub fn toggle(
        previous: Option<Self>,
        project: &Project,
        revision: u64,
        track: &Track,
        clip: &Clip,
    ) -> Option<Self> {
        let lane = project.tracks.iter().position(|t| t.id == track.id)?;
        let index = track.clips.iter().position(|c| c.uid == clip.uid)?;
        let mut groups = previous.map_or_else(Vec::new, |m| m.groups);
        if let Some(i) = groups
            .iter()
            .position(|g| (g.lane, g.clip) == (lane, index))
        {
            groups.remove(i);
        } else {
            groups.push(Group {
                lane,
                clip: index,
                indices: (0..clip.notes.len()).collect(),
            });
        }
        Self::explicit(project, revision, groups)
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
        view["range"] = json!(self.time_range());
        view["tracks"] = json!(
            self.lanes
                .clone()
                .filter(|&i| !self.explicit || self.groups.iter().any(|g| g.lane == i))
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
