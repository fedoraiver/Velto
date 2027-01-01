//! Compare installed arrangements, ignoring source line shifts. Each entity
//! topic gets one bounded summary, even for a replacement of the whole file.
use super::*;
use crate::model::{Clip, Project, Track};

const IDS: usize = 16;

struct Changes<'a, T> {
    count: usize,
    sample: Vec<(&'a str, T)>,
}

impl<'a, T> Changes<'a, T> {
    fn add(&mut self, id: &'a str, value: T) {
        self.count += 1;
        if self.sample.len() < IDS {
            self.sample.push((id, value));
        }
    }
    fn summary(&self) -> Option<Value> {
        (self.count != 0).then(|| {
            let ids: Vec<_> = self.sample.iter().map(|(id, _)| id).collect();
            json!({"ids":ids,"count":self.count,"more":self.count > IDS})
        })
    }
}

// Iterate both versions in display order, keeping the reported sample deterministic.
fn compare<'a, T: Copy>(
    old: impl Iterator<Item = (&'a str, T)> + Clone,
    new: impl Iterator<Item = (&'a str, T)> + Clone,
    equal: impl Fn(T, T) -> bool,
) -> Changes<'a, T> {
    let mut changes = Changes {
        count: 0,
        sample: Vec::new(),
    };
    // Most edits keep the ID sequence intact. Avoid allocating a full index
    // of all expanded notes for a mix change or a velocity adjustment.
    if old
        .clone()
        .map(|(id, _)| id)
        .eq(new.clone().map(|(id, _)| id))
    {
        for ((id, before), (_, after)) in old.zip(new) {
            if !equal(before, after) {
                changes.add(id, after);
            }
        }
        return changes;
    }
    let mut previous: HashMap<_, _> = old.clone().collect();
    for (id, value) in new {
        if previous.remove(id).is_none_or(|v| !equal(v, value)) {
            changes.add(id, value);
        }
    }
    if !previous.is_empty() {
        for (id, value) in old {
            if previous.contains_key(id) {
                changes.add(id, value);
            }
        }
    }
    changes
}

fn tracks(p: Option<&Project>) -> impl Iterator<Item = (&str, (usize, &Track))> + Clone {
    p.into_iter()
        .flat_map(|p| p.tracks.iter().enumerate())
        .map(|(i, t)| (t.id.as_str(), (i, t)))
}

fn clips(p: Option<&Project>) -> impl Iterator<Item = (&str, (&str, &Clip))> + Clone {
    tracks(p).flat_map(|(id, (_, t))| t.clips.iter().map(move |c| (c.uid.as_str(), (id, c))))
}

fn media(
    p: Option<&Project>,
) -> impl Iterator<Item = (&str, &crate::model::media::Source)> + Clone {
    p.into_iter()
        .flat_map(|p| &p.media)
        .map(|s| (s.id.as_str(), s))
}

fn same_track((i, a): (usize, &Track), (j, b): (usize, &Track)) -> bool {
    i == j
        && a.name == b.name
        && a.sound == b.sound
        && a.color == b.color
        && a.gain_db == b.gain_db
        && a.pan == b.pan
        && a.automation == b.automation
        && a.mute == b.mute
        && a.solo == b.solo
        && a.frozen_clips.is_empty() == b.frozen_clips.is_empty()
        && a.same_versions(b)
        && a.output == b.output
        && a.sends == b.sends
        && a.inserts == b.inserts
        && a.key_maps == b.key_maps
        && a.midi_channel == b.midi_channel
        && a.midi_chain == b.midi_chain
}

fn same_clip((t, a): (&str, &Clip), (u, b): (&str, &Clip)) -> bool {
    t == u
        && a.id == b.id
        && a.pattern == b.pattern
        && a.media == b.media
        && a.start == b.start
        && a.length == b.length
}

fn notes(p: Option<&Project>) -> impl Iterator<Item = (&str, &crate::model::Note)> + Clone {
    clips(p).flat_map(|(_, (_, c))| c.notes.iter().map(|n| (n.id.as_str(), n)))
}

impl Runtime {
    pub(in crate::session) fn compare_project(&mut self, old: Option<&Project>, new: &Project) {
        let new = Some(new);
        fn groups(p: Option<&Project>) -> &[crate::model::track_groups::TrackGroup] {
            p.map_or(&[], |p| &p.track_groups)
        }
        let mut regrouped: std::collections::HashSet<&String> = std::collections::HashSet::new();
        if !groups(old)
            .iter()
            .zip(groups(new))
            .all(|(a, b)| a.same_definition(b))
            || groups(old).len() != groups(new).len()
        {
            let mut previous: HashMap<_, _> = groups(old).iter().map(|g| (&g.id, g)).collect();
            for group in groups(new) {
                if let Some(prior) = previous.remove(&group.id) {
                    if prior.same_definition(group) {
                        continue;
                    }
                    regrouped.extend(&prior.tracks);
                }
                regrouped.extend(&group.tracks);
            }
            for removed in previous.values() {
                regrouped.extend(&removed.tracks);
            }
        }
        let tracks = compare(tracks(old), tracks(new), |a, b| {
            same_track(a, b) && !regrouped.contains(&a.1.id)
        });
        let media = compare(media(old), media(new), |a, b| {
            a.path == b.path
                && a.duration_seconds == b.duration_seconds
                && a.sample_rate == b.sample_rate
                && a.frames == b.frames
        });
        let clips = compare(clips(old), clips(new), same_clip);
        let notes = compare(notes(old), notes(new), |a, b| a == b);
        self.delta.clear();
        if let Some(data) = tracks.summary() {
            self.delta.push(("track", data));
        }
        if let Some(data) = media.summary() {
            self.delta.push(("media", data));
        }
        if let Some(data) = clips.summary() {
            self.delta.push(("clip", data));
        }
        if let Some(mut data) = notes.summary() {
            let sources: Vec<_> = notes.sample.iter().map(|(_, n)| &n.source_id).collect();
            data["source_ids"] = json!(sources);
            self.delta.push(("note", data));
        }
    }
}
