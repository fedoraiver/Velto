use super::{Outcome, Value, invalid, json};
use crate::model::{
    BeatRange, Clip, Document, Project,
    live::{MAX_VOICES, MidiAction, MidiInput, Overlap, RecordingTarget},
};
use crate::model::{curves::MAX_POINTS, midi_ports::MidiPortEvent};
use crate::session::{
    midi::controls::{Control, Controls},
    midi_ports::raw_message,
};
use std::{
    collections::{BTreeMap, HashMap},
    time::Instant,
};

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
    controls: Vec<(u64, u32, Control)>,
}

type Trigger = (String, String, String);

pub(super) struct Port {
    pub id: String,
    pub stream: u64,
    pub started: Instant,
    pub anchor: Option<(u64, u64)>,
}

pub(super) struct Take {
    pub port: Option<Port>,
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
    releases: BTreeMap<Trigger, Vec<(usize, Control)>>,
    messages: usize,
    controls: u32,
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
            port: None,
            messages: 0,
            controls: 0,
            releases: BTreeMap::new(),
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
                    controls: vec![],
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
            "input_port":self.port.as_ref().map(|port|&port.id),
            "stream":self.port.as_ref().map(|port|port.stream),
            "started_us":self.origin,"notes":self.count,"controls":self.controls,
            "messages":self.messages,"error":self.failure})
    }

    fn timestamp(&mut self, time_us: Option<u64>, now: u64) -> Result<u64, &'static str> {
        let stamp = time_us.unwrap_or(now);
        if time_us.is_some() != self.client_clock || stamp < self.last {
            return Err("Use nondecreasing timestamps on one recording clock.");
        }
        self.last = stamp;
        Ok(stamp - self.origin)
    }

    pub fn lost_stream(&mut self) {
        self.failure = Some("MIDI input disconnected, rerouted or overflowed. Discard this take.");
    }

    pub fn port_input(&mut self, event: &MidiPortEvent, arrived: Instant) {
        let Some(port) = &mut self.port else { return };
        if self.failure.is_some() || event.stream != port.stream || arrived < port.started {
            return;
        }
        let targets: Vec<_> = self
            .destinations
            .iter()
            .map(|d| d.target.track.clone())
            .collect();
        let mut input = raw_message(event, &targets);
        let mut now = self.origin;
        if !self.client_clock {
            // MIDI drivers have independent epochs. Anchor once to the first
            // callback, then retain original deltas regardless of polling lag.
            let (first, offset) = *port.anchor.get_or_insert_with(|| {
                (
                    event.timestamp_us,
                    arrived.duration_since(port.started).as_micros() as u64,
                )
            });
            let Some(stamp) = event
                .timestamp_us
                .checked_sub(first)
                .and_then(|t| t.checked_add(offset))
                .and_then(|t| t.checked_add(self.origin))
            else {
                self.failure = Some("Invalid MIDI input timestamp.");
                return;
            };
            input.time_us = None;
            now = stamp;
        }
        self.input(&input, now);
    }

    fn control(&mut self, i: usize, time: u64, control: Control) -> Result<(), &'static str> {
        if self.controls as usize >= MAX_POINTS {
            return Err("Too many recorded controls. Use at most 20,000 across destinations.");
        }
        self.controls += 1;
        self.destinations[i]
            .controls
            .push((time, self.controls, control));
        Ok(())
    }

    fn release(&mut self, key: &Trigger, time: u64) -> Result<(), &'static str> {
        if let Some(releases) = self.releases.remove(key) {
            for (i, control) in releases {
                self.control(i, time, control)?;
            }
        }
        Ok(())
    }

    pub(super) fn input(&mut self, input: &MidiInput, now: u64) {
        if self.failure.is_none() {
            self.failure = self.accept(input, now).err();
        }
    }

    fn accept(&mut self, input: &MidiInput, now: u64) -> Result<(), &'static str> {
        if self.messages >= 16_384 {
            return Err("A MIDI take accepts at most 16,384 messages.");
        }
        self.messages += 1;
        let time = self.timestamp(input.time_us, now)?;
        if input.action == MidiAction::Panic {
            let keys: Vec<_> = self
                .releases
                .keys()
                .filter(|(source, window, _)| {
                    *source == input.source && input.window.as_ref().is_none_or(|w| w == window)
                })
                .cloned()
                .collect();
            for key in keys {
                self.release(&key, time)?;
            }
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
        if input.action == MidiAction::ProgramChange {
            return Ok(());
        }
        let (Some(window), Some(trigger)) = (&input.window, &input.trigger_id) else {
            return Err("Recording input requires a window and trigger ID.");
        };
        let key = (input.source.clone(), window.clone(), trigger.clone());
        if input.action == MidiAction::NoteOff {
            self.release(&key, time)?;
            if let Some(slots) = self.held.remove(&key) {
                for (i, n) in slots {
                    self.destinations[i].notes[n].end = Some(time);
                }
            }
        } else if let Some(control) = Control::input(input) {
            let mut releases = Vec::new();
            for i in 0..self.destinations.len() {
                if !input
                    .target
                    .iter()
                    .chain(input.targets.iter().flatten())
                    .any(|t| *t == self.destinations[i].target.track)
                {
                    continue;
                }
                self.control(i, time, control)?;
                if self.port.is_none()
                    && let Some(release) = control.release(input)
                {
                    releases.push((i, release));
                }
            }
            if !releases.is_empty() {
                if self.releases.len() >= MAX_VOICES && !self.releases.contains_key(&key) {
                    return Err("Too many held MIDI controls.");
                }
                self.releases.insert(key, releases);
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
        reserved: &std::collections::HashSet<String>,
    ) -> Outcome<(Vec<Value>, usize)> {
        if let Some(message) = self.failure {
            return Err(invalid(message));
        }
        let now = if self.port.is_some() && !self.client_clock {
            now.max(self.last)
        } else {
            now
        };
        let stop = self.timestamp(time_us, now).map_err(invalid)?;
        for key in self.releases.keys().cloned().collect::<Vec<_>>() {
            self.release(&key, stop).map_err(invalid)?;
        }
        let mut controls = Controls::default();
        let origin = project.seconds_at(self.beat);
        let mut edits = Vec::new();
        for dest in self.destinations {
            let clip = placement(project, &dest.target, self.beat)?;
            let until = project.seconds_at(clip.start + clip.length);
            let local = |us| {
                let seconds = (origin + us as f64 * 1e-6).min(until);
                (project.beat_at_seconds(seconds) - clip.start).clamp(0., clip.length)
            };
            let limit = clip.start + clip.length;
            let end = (clip.start + local(stop)).min(limit);
            for (time, order, control) in dest.controls {
                let at = if time == 0 {
                    self.beat
                } else {
                    clip.start + local(time)
                };
                if at < limit
                    || (at == limit && time == stop && origin + time as f64 * 1e-6 <= until)
                {
                    // A lane whose very first message coincides with stop
                    // still needs room for its initial held value.
                    let end = if BeatRange::same_beat(at, end) && at < limit {
                        (at + 1. / 480.).min(limit)
                    } else {
                        end
                    };
                    controls.push(&dest.target.track, control, at, end, order);
                }
            }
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
        let (changes, count) = controls.edits(&project.curves, reserved).map_err(invalid)?;
        edits.extend(changes);
        Ok((edits, count))
    }
}
