use super::{
    Outcome, Value, invalid, json,
    timeline::{Follow, Map, Position, Stamp},
};
use crate::model::{
    BeatRange, Clip, Document, Project,
    live::{MAX_VOICES, MidiAction, MidiInput, Overlap, RecordingTarget},
};
use crate::model::{curves::MAX_POINTS, midi_ports::MidiPortEvent};
use crate::session::count_in::CountIn;
use crate::session::{
    midi::controls::{Control, Controls},
    midi_ports::raw_message,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    time::Instant,
};

// Onsets stay in press order even when keys are released out of order.
struct Note {
    start: Stamp,
    end: Option<Stamp>,
    midi: u8,
    velocity: u8,
}

struct Destination {
    target: RecordingTarget,
    notes: Vec<Note>,
    controls: Vec<Event>,
    pending: usize,
}

struct Event {
    time: Stamp,
    end: Option<Stamp>,
    order: u32,
    control: Control,
}

type Trigger = (String, String, String);

pub(super) struct Port {
    pub id: String,
    pub stream: u64,
    pub reported_stream: u64,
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
    armed: u64,
    last: u64,
    count_in: CountIn,
    pub(super) follow: Option<Follow>,
    region: Option<BeatRange>,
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
            armed: now,
            last: origin,
            count_in: CountIn::default(),
            follow: None,
            region: None,
            destinations: targets
                .into_iter()
                .map(|target| Destination {
                    target,
                    notes: vec![],
                    controls: vec![],
                    pending: 0,
                })
                .collect(),
            held: HashMap::new(),
            failure: None,
            count: 0,
        })
    }

    pub(super) fn timing(
        &mut self,
        project: &Project,
        beats: u8,
        region: Option<BeatRange>,
        follow: Option<Follow>,
    ) -> Outcome<()> {
        self.count_in = CountIn::new(project, self.beat, beats, 1_000_000.)?;
        if let Some(r) = region {
            if !r.within(project.beats())
                || !(r.start..r.end).contains(&self.beat)
                || project.frame_at(r.end, 1_000_000.) <= project.frame_at(self.beat, 1_000_000.)
            {
                return Err(invalid(
                    "Use a project loop containing the start beat with at least one microsecond left.",
                ));
            }
        }
        self.region = region;
        self.follow = follow;
        Ok(())
    }

    pub(super) fn status(&self, project: &Project, now: u64) -> Value {
        let targets: Vec<_> = self.destinations.iter().map(|d| &d.target).collect();
        let elapsed = now.saturating_sub(self.armed).max(self.last - self.origin);
        let (remaining, current, waiting, ready) = if let Some(f) = &self.follow {
            (
                f.remaining.ceil() as u8,
                f.cursor.beat,
                !f.playing && !f.ready,
                f.ready,
            )
        } else {
            let us = elapsed.saturating_sub(self.count_in.duration());
            let current = project.beat_at_seconds(project.seconds_at(self.beat) + us as f64 * 1e-6);
            (
                self.count_in.remaining(elapsed),
                current.min(project.beats()),
                false,
                false,
            )
        };
        json!({"active":true,"take_id":self.id,"project_id":self.project_id,
            "revision":self.revision,"beat":self.beat,"targets":targets,"overlap":self.overlap,
            "count_in_beats":self.count_in.remaining(0),"count_in_remaining":remaining,
            "current_beat":current,"waiting":waiting,"ready":ready,"follow_transport":self.follow.is_some(),
            "input_port":self.port.as_ref().map(|port|&port.id),
            "stream":self.port.as_ref().map(|port|port.reported_stream),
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

    pub(super) fn lost_transport(&mut self) {
        if self.follow.as_ref().is_some_and(|f| !f.ready) {
            self.failure = Some("Transport output closed. Discard this take.");
        }
    }

    // Finish the old continuous interval before publishing a seek, pause or
    // loop edit. A later key release cannot draw a note across the jump.
    pub(super) fn transition(&mut self, cursor: Position, playing: bool, stop: bool) {
        let Some(f) = &mut self.follow else { return };
        if f.ready || self.failure.is_some() {
            return;
        }
        let time = Stamp::Transport(f.cursor);
        f.ready = stop;
        f.playing = playing && !stop;
        if !stop {
            f.cursor = cursor;
        }
        for slots in self.held.drain().map(|(_, slots)| slots) {
            for (i, n) in slots {
                self.destinations[i].notes[n].end = Some(time);
            }
        }
        for key in self.releases.keys().cloned().collect::<Vec<_>>() {
            if let Err(error) = self.release(&key, time) {
                self.failure = Some(error);
                return;
            }
        }
        for dest in &mut self.destinations {
            for event in &mut dest.controls[dest.pending..] {
                event.end = Some(time);
            }
            dest.pending = dest.controls.len();
        }
        if let Some(port) = &mut self.port {
            // Packets queued before this discontinuity do not belong to the
            // new interval. Keep the original driver timestamp anchor.
            port.started = Instant::now();
        }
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

    fn control(&mut self, i: usize, time: Stamp, control: Control) -> Result<(), &'static str> {
        if self.controls as usize >= MAX_POINTS {
            return Err("Too many recorded controls. Use at most 20,000 across destinations.");
        }
        self.controls += 1;
        self.destinations[i].controls.push(Event {
            time,
            end: None,
            order: self.controls,
            control,
        });
        Ok(())
    }

    fn release(&mut self, key: &Trigger, time: Stamp) -> Result<(), &'static str> {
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
        if self.follow.as_ref().is_some_and(|f| !f.playing || f.ready) {
            return Ok(());
        }
        let elapsed = self.timestamp(input.time_us, now)?;
        let time = if let Some(f) = &self.follow {
            if f.remaining > 0. {
                return Ok(());
            }
            Stamp::Transport(f.cursor)
        } else if let Some(us) = elapsed.checked_sub(self.count_in.duration()) {
            Stamp::Elapsed(us)
        } else {
            return Ok(());
        };
        if self.messages >= 16_384 {
            return Err("A MIDI take accepts at most 16,384 messages.");
        }
        self.messages += 1;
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
        let elapsed = self.timestamp(time_us, now).map_err(invalid)?;
        let stop = self.follow.as_ref().map_or_else(
            || Stamp::Elapsed(elapsed.saturating_sub(self.count_in.duration())),
            |follow| Stamp::Transport(follow.cursor),
        );
        for key in self.releases.keys().cloned().collect::<Vec<_>>() {
            self.release(&key, stop).map_err(invalid)?;
        }
        let mut controls = Controls::default();
        let map = Map {
            project,
            beat: self.beat,
            region: self.region,
        };
        let mut edits = Vec::new();
        for dest in self.destinations {
            let clip = placement(project, &dest.target, self.beat)?;
            let limit = clip.start + clip.length;
            let mut lanes = BTreeSet::new();
            for event in dest.controls {
                let at = map.resolve(event.time);
                let until = map.resolve(event.end.unwrap_or(stop));
                let end = at.lane_end(until).min(limit);
                if at.beat < clip.start
                    || at.beat > limit
                    || (at.beat == limit && (at.pass != until.pass || at.beat != until.beat))
                {
                    continue;
                }
                // Only a lane's first value needs room past an immediate stop.
                // A release at stop must not extend an existing interval.
                let first = lanes.insert((event.control.channel, event.control.kind));
                let end = if first && BeatRange::same_beat(at.beat, end) && at.beat < limit {
                    (at.beat + 1. / 480.).min(at.region.map_or(limit, |r| r.end.min(limit)))
                } else {
                    end
                };
                controls.push(&dest.target.track, event.control, at.beat, end, event.order);
            }
            let mut spans: HashMap<u8, Vec<BeatRange>> = HashMap::new();
            for note in dest.notes {
                let start = map.resolve(note.start);
                let end = map.resolve(note.end.unwrap_or(stop));
                for range in start
                    .split(
                        end,
                        BeatRange {
                            start: clip.start,
                            end: limit,
                        },
                        8192usize.saturating_sub(edits.len()),
                    )
                    .map_err(invalid)?
                {
                    if self.overlap == Overlap::Replace {
                        spans.entry(note.midi).or_default().push(range);
                    }
                    edits.push(
                        json!({"op":"edit_note","action":"add","track":dest.target.track,
                        "clip":clip.uid,"start":range.start,"length":range.end-range.start,
                        "midi":note.midi,"velocity":note.velocity}),
                    );
                }
            }
            if !spans.is_empty() {
                // A loop or backward seek breaks onset order. Sort and merge
                // only the deletion masks, never the performed notes.
                for mask in spans.values_mut() {
                    mask.sort_by(|a, b| a.start.total_cmp(&b.start));
                    mask.dedup_by(|next, prev| {
                        if next.start <= prev.end {
                            prev.end = prev.end.max(next.end);
                            true
                        } else {
                            false
                        }
                    });
                }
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
