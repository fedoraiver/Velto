use super::{Outcome, Value, invalid, json};
use crate::model::{
    BeatRange, Clip, Document, Project,
    live::{MAX_VOICES, MidiAction, MidiInput, Overlap, RecordingTarget},
};
use std::collections::HashMap;

// Onsets stay in press order even when keys are released out of order.
struct Note {
    start: u64,
    end: Option<u64>,
    midi: u8,
    velocity: u8,
}

struct Destination {
    target: RecordingTarget,
    notes: Vec<Note>,
}

type Trigger = (String, String, String);

pub(super) struct Take {
    pub(super) id: u64,
    pub(super) project_id: String,
    pub(super) revision: u64,
    beat: f64,
    overlap: Overlap,
    client_clock: bool,
    origin: u64,
    last: u64,
    destinations: Vec<Destination>,
    held: HashMap<Trigger, Vec<(usize, usize)>>,
    failure: Option<&'static str>,
    count: usize,
}

fn placement<'a>(project: &'a Project, target: &RecordingTarget, beat: f64) -> Outcome<&'a Clip> {
    project.tracks.iter().find(|track| track.id == target.track)
        .and_then(|track| track.clips.iter().find(|clip| clip.uid == target.clip_uid))
        .filter(|clip| (clip.start..clip.start + clip.length).contains(&beat))
        .ok_or_else(|| invalid("Each recording target must identify a placement on its track containing the start beat."))
}

impl Take {
    pub(super) fn arm(
        doc: &Document,
        targets: Vec<RecordingTarget>,
        beat: f64,
        overlap: Overlap,
        time_us: Option<u64>,
        now: u64,
    ) -> Outcome<Self> {
        let project = doc
            .project
            .as_ref()
            .ok_or_else(|| invalid("No valid project."))?;
        if !(1..=MAX_VOICES).contains(&targets.len()) {
            return Err(invalid("Arm 1 to 64 distinct tracks."));
        }
        for (i, target) in targets.iter().enumerate() {
            if targets[..i].iter().any(|t| t.track == target.track) {
                return Err(invalid("Arm at most one placement per track."));
            }
            placement(project, target, beat)?;
        }
        let origin = time_us.unwrap_or(now);
        Ok(Self {
            id: 0,
            project_id: project.id.clone(),
            revision: doc.revision,
            beat,
            overlap,
            client_clock: time_us.is_some(),
            origin,
            last: origin,
            destinations: targets
                .into_iter()
                .map(|target| Destination {
                    target,
                    notes: vec![],
                })
                .collect(),
            held: HashMap::new(),
            failure: None,
            count: 0,
        })
    }

    pub(super) fn status(&self) -> Value {
        let targets: Vec<_> = self.destinations.iter().map(|d| &d.target).collect();
        json!({"active":true,"take_id":self.id,"project_id":self.project_id,
            "revision":self.revision,"beat":self.beat,"targets":targets,"overlap":self.overlap,
            "started_us":self.origin,"notes":self.count,"error":self.failure})
    }

    fn timestamp(&mut self, time_us: Option<u64>, now: u64) -> Result<u64, &'static str> {
        let stamp = time_us.unwrap_or(now);
        if time_us.is_some() != self.client_clock || stamp < self.last {
            return Err("Use nondecreasing timestamps on one recording clock.");
        }
        self.last = stamp;
        Ok(stamp - self.origin)
    }

    pub(super) fn input(&mut self, input: &MidiInput, now: u64) {
        if self.failure.is_none() {
            self.failure = self.accept(input, now).err();
        }
    }

    fn accept(&mut self, input: &MidiInput, now: u64) -> Result<(), &'static str> {
        let time = self.timestamp(input.time_us, now)?;
        if input.action == MidiAction::Panic {
            self.held.retain(|(source, window, _), slots| {
                if *source != input.source || input.window.as_ref().is_some_and(|w| w != window) {
                    return true;
                }
                for &(i, n) in slots.iter() {
                    self.destinations[i].notes[n].end = Some(time);
                }
                false
            });
            return Ok(());
        }
        if input.action != MidiAction::NoteOff && !input.action.is_note() {
            return Ok(());
        }
        let (Some(window), Some(trigger)) = (&input.window, &input.trigger_id) else {
            return Err("Recording input requires a window and trigger ID.");
        };
        let key = (input.source.clone(), window.clone(), trigger.clone());
        if input.action == MidiAction::NoteOff {
            if let Some(slots) = self.held.remove(&key) {
                for (i, n) in slots {
                    self.destinations[i].notes[n].end = Some(time);
                }
            }
        } else if !self.held.contains_key(&key) {
            let velocity = input.velocity.ok_or("Missing note velocity.")?;
            if self.held.len() >= MAX_VOICES {
                return Err("Too many held MIDI triggers.");
            }
            let mut slots = Vec::new();
            for (i, dest) in self.destinations.iter_mut().enumerate() {
                if !input
                    .target
                    .iter()
                    .chain(input.targets.iter().flatten())
                    .any(|id| *id == dest.target.track)
                {
                    continue;
                }
                for &midi in input.pitches() {
                    if self.count >= 8192 {
                        return Err("Too many recorded notes for one transaction.");
                    }
                    self.count += 1;
                    slots.push((i, dest.notes.len()));
                    dest.notes.push(Note {
                        start: time,
                        end: None,
                        midi,
                        velocity,
                    });
                }
            }
            self.held.insert(key, slots);
        }
        Ok(())
    }

    pub(super) fn edits(
        mut self,
        project: &Project,
        time_us: Option<u64>,
        now: u64,
    ) -> Outcome<Vec<Value>> {
        if let Some(message) = self.failure {
            return Err(invalid(message));
        }
        let stop = self.timestamp(time_us, now).map_err(invalid)?;
        let origin = project.seconds_at(self.beat);
        let mut edits = Vec::new();
        for dest in self.destinations {
            let clip = placement(project, &dest.target, self.beat)?;
            let until = project.seconds_at(clip.start + clip.length);
            let local = |us| {
                let seconds = (origin + us as f64 * 1e-6).min(until);
                (project.beat_at_seconds(seconds) - clip.start).clamp(0., clip.length)
            };
            let mut spans: HashMap<u8, Vec<BeatRange>> = HashMap::new();
            for note in dest.notes {
                let range = BeatRange {
                    start: local(note.start),
                    end: local(note.end.unwrap_or(stop)),
                };
                if !range.within(clip.length) {
                    continue;
                }
                if self.overlap == Overlap::Replace {
                    // Coalesce only the deletion mask. Overlapping performed
                    // notes keep their individual velocities and releases.
                    let mask = spans.entry(note.midi).or_default();
                    if let Some(prev) = mask.last_mut()
                        && range.start <= prev.end
                    {
                        prev.end = prev.end.max(range.end);
                    } else {
                        mask.push(range);
                    }
                }
                edits.push(
                    json!({"op":"edit_note","action":"add","track":dest.target.track,
                    "clip":clip.uid,"start":range.start,"length":range.end-range.start,
                    "midi":note.midi,"velocity":note.velocity}),
                );
            }
            if !spans.is_empty() {
                let ids: Vec<_> = clip
                    .notes
                    .iter()
                    .filter(|n| {
                        spans.get(&n.midi).is_some_and(|mask| {
                            let next = mask.partition_point(|s| {
                                s.end <= n.start || BeatRange::same_beat(s.end, n.start)
                            });
                            mask.get(next)
                                .is_some_and(|s| s.overlaps(n.start, n.length))
                        })
                    })
                    .map(|n| &n.id)
                    .collect();
                if !ids.is_empty() {
                    edits.push(
                        json!({"op":"edit_note","action":"delete","track":dest.target.track,
                        "clip":clip.uid,"note_ids":ids}),
                    );
                }
            }
        }
        Ok(edits)
    }
}
