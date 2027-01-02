//! Compile project identity and event admission on the owner thread. Each
//! fragment reuses the same note storage, including live releases at offset 0.
use super::NoteWindow;
use super::{Bus, Delay, Endpoint, Stereo, StripClock};
use super::{Channel, Graph, Instrument, MAX_VOICES, Note, Plan, Project, Status, live};
use crate::model::curves::NoteAxis;
use crate::model::time_map::Ramp;
use crate::plugins::host::{
    Schedule,
    shared::{BATCH_NOTES, Context, NOTES, Note as Event, NoteDelay, NoteOns, NotePackets, Packet},
};

#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod mpe_tests;
#[cfg(test)]
mod route_pdc;

// Keep the dry path in step even when a worker cannot take the next fragment.
// A successful exchange overwrites only the frames it actually returned.
fn prepare_fallback(instrument: bool, latency: &mut Delay, main: &mut [Stereo]) {
    if instrument {
        main.fill([0.; 2]);
    } else {
        latency.apply(main);
    }
}

fn prepare_fragment<'a>(
    instrument: bool,
    latency: &mut Delay,
    remaining: &'a mut [Stereo],
    input: &mut Bus,
    frames: usize,
) -> Option<&'a mut [Stereo]> {
    if frames == 0 {
        // The packet could not be prepared. No later fragment will run.
        prepare_fallback(instrument, latency, remaining);
        return None;
    }
    let part = &mut remaining[..frames];
    input[..frames].copy_from_slice(part);
    prepare_fallback(instrument, latency, part);
    Some(part)
}

pub(in super::super) struct Clock {
    project: Project,
    rate: f64,
    stopped: u64,
    cuts: Vec<(u64, Ramp)>,
    cycle: Option<(f64, f64)>,
}
impl Clock {
    fn context(&self, frame: u64, playing: bool) -> Context {
        let p = &self.project;
        let beat = p.beat_at_frame(frame, self.rate);
        let (numerator, denominator) = p.meter_at(beat);
        let (bar, _) = p.bar_position(beat);
        Context {
            project: frame as i64,
            playing: playing.into(),
            tempo: p.tempo_at(beat),
            quarter: p.quarter_at(beat),
            bar: p.quarter_at(p.bar_start(bar)),
            bar_number: bar.saturating_sub(1) as i32,
            numerator,
            denominator,
        }
    }

    fn span(
        &self,
        clock: Option<StripClock>,
        offset: usize,
        latency: usize,
        frames: usize,
    ) -> (u64, bool, usize) {
        clock.map_or((self.stopped, false, frames), |c| {
            c.span(offset, latency, frames)
        })
    }

    pub(in super::super) fn contexts(
        &self,
        packet: &mut Packet,
        delays: impl Iterator<Item = usize>,
        clock: Option<StripClock>,
        arrival: usize,
        offset: usize,
        mut frames: usize,
    ) -> usize {
        let b = &mut packet.block;
        if let Some((begin, end)) = self.cycle {
            b.cycling = 1;
            b.cycle_start = begin;
            b.cycle_end = end;
        }
        for (stage, delay) in delays.enumerate() {
            let (frame, playing, n) = self.span(clock, offset, arrival + delay, frames);
            frames = n;
            if playing {
                // Frame zero always starts a segment. Each delayed input can
                // be on a different side of the same tempo or meter change.
                let next = self.cuts.partition_point(|&(f, _)| f <= frame);
                packet.ramps[stage] = self.cuts[next - 1].1;
                if let Some(&(cut, _)) = self.cuts.get(next) {
                    frames = frames.min((cut - frame) as usize);
                }
            }
            b.contexts[stage] = self.context(frame, playing);
        }
        frames
    }

    fn fragment(
        &self,
        packet: &mut Packet,
        schedule: &Schedule,
        clock: Option<StripClock>,
        arrival: usize,
        offset: usize,
        frames: usize,
    ) -> usize {
        let mut frames = self.contexts(packet, schedule.delays(), clock, arrival, offset, frames);
        let b = &mut packet.block;
        if !schedule.fill(b, frames) {
            frames = frames.min(Schedule::SAFE_FRAMES);
            if !schedule.fill(b, frames) {
                return 0;
            }
        }
        frames
    }

    fn event(
        &self,
        clock: Option<StripClock>,
        offset: usize,
        delay: usize,
        event: Event,
        ons: &mut NoteOns,
    ) -> Event {
        if event.kind == Event::ON {
            if usize::from(event.slot) < MAX_VOICES {
                ons.arrangement += 1;
            } else {
                ons.live += 1;
            }
        }
        let frame = self.span(clock, event.offset as usize, delay, 1).0;
        Event {
            offset: event.offset - offset as u16,
            quarter: self
                .project
                .quarter_at(self.project.beat_at_frame(frame, self.rate)),
            ..event
        }
    }

    pub(super) fn submit(
        &self,
        worker: &mut Endpoint,
        clock: Option<StripClock>,
        arrival: usize,
        notes: Option<&[Event]>,
        main: &mut [Stereo],
        keys: &[Bus],
        returns: &mut [Bus],
        latency: &mut Delay,
    ) {
        let instrument = worker.instrument;
        let Some(mut events) = notes
            .filter(|_| worker.matches_buses(keys.len(), returns.len()))
            .and_then(|notes| NotePackets::new(notes, main.len()))
        else {
            worker.fail();
            prepare_fallback(instrument, latency, main);
            return;
        };
        let mut offset = 0;
        let note_delay = if instrument { arrival } else { 0 };
        while offset < main.len() {
            let (packet, schedule) = worker.begin();
            let frames = self.fragment(
                packet,
                schedule,
                clock,
                arrival,
                offset,
                events.limit(offset, main.len() - offset),
            );
            let block = &mut packet.block;
            let Some(part) = prepare_fragment(
                instrument,
                latency,
                &mut main[offset..],
                &mut block.samples,
                frames,
            ) else {
                worker.fail();
                return;
            };
            let end = offset + frames;
            let mut ons = NoteOns::default();
            for event in events.take_before(end) {
                block.notes[block.count as usize] =
                    self.event(clock, offset, note_delay, *event, &mut ons);
                block.count += 1;
            }
            for (input, key) in packet.aux.iter_mut().zip(keys) {
                input[..frames].copy_from_slice(&key[offset..end]);
                input[frames..].fill([0.; 2]);
            }
            worker.exchange(part, returns, offset, ons);
            offset = end;
        }
    }
}

impl Graph {
    pub(in super::super) fn attach(&mut self, mut plan: Plan, state: &Status, rate: f64) {
        for channel in &mut self.nodes.channels {
            if plan.silent.contains(&channel.track) {
                let mut midi = Midi::new();
                midi.source = LocalSource::Silent;
                channel.host_midi = Some(Box::new(midi));
            }
            for (i, slot) in channel.inserts.iter_mut().enumerate() {
                if let Some(endpoint) = plan.endpoints.remove(&(channel.track, i)) {
                    let midi = channel
                        .host_midi
                        .get_or_insert_with(|| Box::new(Midi::new()));
                    midi.attach(endpoint.instrument, slot.arrival);
                    midi.fixed_channels =
                        channel.note_target.is_some_and(|target| target.is_part());
                    channel.buffered = true;
                    slot.worker = Some(Box::new(endpoint));
                }
            }
        }
        self.nodes.host_clock = Some(std::sync::Arc::new(Clock::new(plan.project, state, rate)));
    }
}

impl Clock {
    pub(in super::super) fn new(project: Project, state: &Status, rate: f64) -> Self {
        let cycle = state.looping.then(|| {
            let end = if state.loop_end == 0. {
                project.beats()
            } else {
                state.loop_end
            };
            (
                project.quarter_at(state.loop_start),
                project.quarter_at(end),
            )
        });
        let mut cuts: Vec<_> = project
            .time_map
            .tempos
            .iter()
            .map(|t| t.beat)
            .chain(project.time_map.meters.iter().map(|m| m.beat))
            .map(|beat| project.frame_at(beat, rate))
            .chain([0])
            .collect();
        cuts.sort_unstable();
        cuts.dedup();
        let cuts = cuts
            .into_iter()
            .map(|frame| (frame, project.ramp_at_frame(frame, rate)))
            .collect();
        Self {
            stopped: project.frame_at(state.beat, rate),
            project,
            cuts,
            rate,
            cycle,
        }
    }
}

const VOICES: usize = MAX_VOICES + live::POLYPHONY;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_preview_holds_the_project_clock_across_delayed_stages() {
        let project = crate::format::parse(
            "velto 1\ntitle \"Stopped\"\ntempo 120\nmeter 4/4\nbars 3\ntrack a \"A\"\nend\nfinish",
        )
        .unwrap();
        let host = Clock::new(
            project,
            &Status {
                beat: 3.,
                ..Default::default()
            },
            48_000.,
        );
        for (offset, latency, frames) in [(0, 0, 128), (64, 1024, 64), (0, 2048, 7)] {
            let (frame, playing, n) = host.span(None, offset, latency, frames);
            let context = host.context(frame, playing);
            assert_eq!(n, frames);
            assert_eq!((context.project, context.playing), (72_000, 0));
            assert_eq!(context.quarter, 3.);
        }
    }

    #[test]
    fn host_note_metadata_distinguishes_live_and_arranged_attacks_across_fragments() {
        let p = crate::format::parse(
            "velto 1\ntitle \"Clock\"\ntempo 120\nmeter 6/8\nbars 3\ntrack a \"A\"\nend\nfinish",
        )
        .unwrap();
        let host = Clock::new(
            p,
            &Status {
                beat: 3.,
                ..Default::default()
            },
            48000.,
        );
        let strip = StripClock::new(12000 - 65, 24000, None);
        let mut ons = NoteOns::default();
        let on = Event {
            id: 0,
            offset: 65,
            kind: Event::ON,
            ..Default::default()
        };
        let first = host.event(Some(strip), 64, 0, on, &mut ons);
        assert_eq!(first.offset, 1);
        assert!((first.quarter - 0.5).abs() < 1e-12);
        let tap = Event {
            slot: MAX_VOICES as u8,
            id: MAX_VOICES as i32,
            ..on
        };
        let live = host.event(None, 64, 0, tap, &mut ons);
        assert!((live.quarter - 1.5).abs() < 1e-12);
        host.event(None, 64, 0, Event { kind: 0, ..tap }, &mut ons);
        assert_eq!((ons.arrangement, ons.live), (1, 1));
    }

    #[test]
    fn short_live_tap_reaches_host_once_and_releases_on_next_fragment() {
        let source = Instrument::default();
        // Both press and release arrived before the first callback. The
        // release envelope already has a finite end when the host sees it.
        let tap = Note {
            start: 0,
            end: 576,
            midi: 41,
            velocity: 92,
            pitch_origin: 0.,
            cycles_per_frame: 0.,
            gain: 0.,
            sound: crate::model::Sound::Sine,
        };
        let mut midi = Midi::new();
        for (fresh, expected) in [(true, Some(1)), (false, Some(0)), (false, None)] {
            midi.begin(None, 128, &source);
            midi.live_note(3, 9, tap, fresh);
            midi.finish();
            assert_eq!(midi.events.len(), usize::from(expected.is_some()));
            if let Some(on) = expected {
                let event = midi.events[0];
                assert_eq!(
                    (
                        event.offset,
                        event.slot,
                        event.channel,
                        event.key,
                        event.kind
                    ),
                    (0, MAX_VOICES as u8 + 3, 9, 41, on)
                );
            }
        }
    }

    #[test]
    fn part_note_ids_preserve_channels_across_overlaps_releases_and_reuse() {
        let note = |start, end| Note {
            start,
            end,
            midi: 60,
            velocity: 90,
            pitch_origin: 0.,
            cycles_per_frame: 0.,
            gain: 0.,
            sound: crate::model::Sound::Sine,
        };
        let mut source = Instrument::default();
        source.push(note(0, 12), 1, None);
        source.push(note(0, 24), 15, None);
        source.push(note(12, 20), 4, None);
        let mut midi = Midi::new();
        let events = |m: &Midi| {
            m.events
                .iter()
                .map(|e| (e.offset, e.slot, e.channel, e.kind))
                .collect::<Vec<_>>()
        };
        let live = MAX_VOICES as u8;
        midi.begin(Some(0), 12, &source);
        midi.live_note(0, 15, note(0, u64::MAX), true);
        midi.live_note(1, 1, note(0, u64::MAX), true);
        midi.finish();
        assert_eq!(
            events(&midi),
            [
                (0, 0, 1, 1),
                (0, 1, 15, 1),
                (0, live, 15, 1),
                (0, live + 1, 1, 1)
            ]
        );
        midi.begin(Some(12), 12, &source);
        midi.live_note(1, 1, note(0, u64::MAX), false);
        midi.finish();
        assert_eq!(
            events(&midi),
            [(0, 0, 1, 0), (0, live, 15, 0), (0, 0, 4, 1), (8, 0, 4, 0)]
        );
        midi.begin(None, 1, &source);
        midi.finish();
        assert_eq!(events(&midi), [(0, 1, 15, 0), (0, live + 1, 1, 0)]);
    }

    #[test]
    fn context_splits_at_time_map_edges_and_tracks_each_input_latency() {
        let p=crate::format::parse("velto 1\ntitle \"Clock\"\ntempo 120\nmeter 6/8\nbars 3\nmeter_point m 2 3/4\ntempo_point t 2:1 180 linear\ntempo_point u 2:2 96 step\ntrack a \"A\"\nend\nfinish").unwrap();
        let edge = p.frame_at(6., 48000.);
        let step = p.frame_at(7., 48000.);
        let state = Status {
            looping: true,
            loop_start: 2.,
            loop_end: 8.,
            ..Default::default()
        };
        let host = Clock::new(p, &state, 48000.);
        let stages = Schedule::metadata(&[0, 17]);
        let mut strip = StripClock::new(edge - 64, step + 1, Some(edge - 64));
        strip.advance(61);
        let mut b = Packet::allocate();
        assert_eq!(host.fragment(&mut b, &stages, Some(strip), 5, 0, 128), 8);
        assert_eq!(b.block.contexts[0].denominator, 8);
        assert!(b.block.contexts[0].tempo < 180.);
        assert_eq!((b.block.cycle_start, b.block.cycle_end), (1., 5.));
        assert_eq!(host.fragment(&mut b, &stages, Some(strip), 5, 8, 120), 17);
        let t = b.block.contexts[0];
        assert_eq!(
            (t.project, t.quarter, t.bar, t.tempo),
            (edge as i64, 3., 3., 180.)
        );
        assert_eq!((t.numerator, t.denominator), (3, 4));
        assert_eq!(b.block.contexts[1].denominator, 8);
        assert_eq!(b.block.contexts[1].project, edge as i64 - 17);
        for stage in 0..2 {
            let ctx = b.block.contexts[stage];
            let frame = ctx.project as u64 + 1;
            let beat = host.project.beat_at_frame(frame, host.rate);
            let ramp = &b.ramps[stage];
            let quarter = ramp.quarter_at_frame(frame, host.rate, ctx.bar, ctx.denominator);
            assert!((quarter - host.project.quarter_at(beat)).abs() < 1e-12);
            assert!((ramp.tempo_at_quarter(quarter) - host.project.tempo_at(beat)).abs() < 1e-10);
        }
        let strip = StripClock::new(step - 2, step + 1, Some(edge));
        assert_eq!(host.fragment(&mut b, &stages, Some(strip), 0, 0, 128), 2);
        assert_eq!(host.fragment(&mut b, &stages, Some(strip), 0, 2, 126), 1);
        assert_eq!(b.block.contexts[0].tempo, 96.);
        assert_eq!(b.block.contexts[1].playing, 0);
        host.fragment(&mut b, &stages, Some(strip), 0, 3, 125);
        assert_eq!(b.block.contexts[0].project, edge as i64);
        host.fragment(&mut b, &stages, None, 0, 0, 32);
        assert_eq!(b.block.contexts[0].playing, 0);
    }
}
const _: () = assert!(VOICES <= NOTES / 2);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum LocalSource {
    SynthAndMedia,
    MediaOnly,
    Silent,
}

#[derive(Clone, Copy)]
struct StoppedPart {
    output: Option<usize>,
    latency: usize,
    until_attack: Option<usize>,
}

pub(super) struct Midi {
    pub(super) source: LocalSource,
    overflow: bool,
    events: Vec<Event>,
    delay: Option<NoteDelay>,
    pub(super) rewind: bool,
    held: [Option<Event>; VOICES],
    next_frame: Option<u64>,
    next_id: i32,
    fixed_channels: bool,
    stopped_parts: [Option<StoppedPart>; 16],
    live: u64,
}

impl Midi {
    fn new() -> Self {
        Self {
            source: LocalSource::SynthAndMedia,
            overflow: false,
            events: Vec::with_capacity(BATCH_NOTES),
            delay: None,
            rewind: false,
            held: [None; VOICES],
            next_frame: None,
            next_id: 0,
            fixed_channels: false,
            stopped_parts: [None; 16],
            live: 0,
        }
    }
    fn attach(&mut self, instrument: bool, arrival: usize) {
        if instrument {
            // The plan rejects media on instruments without an audio input.
            self.source = LocalSource::MediaOnly;
            self.delay = (arrival != 0).then(|| NoteDelay::new(arrival));
        }
    }
    fn push(&mut self, e: Event) {
        if self.events.len() == BATCH_NOTES {
            // A truncated gesture must not leave a held note in the worker.
            self.overflow = true;
            return;
        }
        self.events.push(e);
    }
    fn release(&mut self, id: usize, offset: u16) {
        if let Some(note) = self.held[id].take() {
            self.push(Event {
                offset,
                kind: Event::OFF,
                flags: 0,
                velocity: 0,
                ..note
            });
        }
    }
    fn hold(&mut self, id: usize, channel: u8, n: &Note, offset: u16) {
        if let Some(part) = &mut self.stopped_parts[usize::from(channel)] {
            let due = part.latency + usize::from(offset);
            part.until_attack = Some(part.until_attack.map_or(due, |earlier| earlier.min(due)));
        }
        let event = Event {
            key: n.midi,
            velocity: n.velocity,
            channel,
            slot: id as u8,
            id: self.next_id,
            offset,
            kind: Event::ON,
            ..Default::default()
        };
        self.next_id = self.next_id.checked_add(1).unwrap_or(0);
        self.held[id] = Some(event);
        self.push(event);
    }

    fn expression(
        &mut self,
        slot: usize,
        binding: &super::NoteExpression,
        start: u64,
        offset: usize,
        frames: usize,
        attack: bool,
    ) {
        let Some(held) = self.held[slot] else { return };
        // One record per changed sample, including the attack. Other axes
        // and the first value at a seek share that record without sorting.
        let mut indices = [u16::MAX; super::BLOCK];
        if attack {
            indices[0] = (self.events.len() - 1) as u16;
        }
        binding.mpe(start, frames, attack, |at, axis, value| {
            if self.overflow {
                return;
            }
            if indices[at] == u16::MAX {
                indices[at] = self.events.len() as u16;
                self.push(Event {
                    kind: Event::EXPRESSION,
                    offset: (offset + at) as u16,
                    velocity: 0,
                    ..held
                });
                if self.overflow {
                    return;
                }
            }
            let event = &mut self.events[usize::from(indices[at])];
            if self.fixed_channels {
                event.flags |= Event::FIXED;
            }
            match axis {
                NoteAxis::Bend => {
                    event.flags |= Event::BEND;
                    event.bend = value;
                }
                NoteAxis::Pressure => {
                    event.flags |= Event::PRESSURE;
                    event.pressure = value as u8;
                }
                NoteAxis::Slide => {
                    event.flags |= Event::SLIDE;
                    event.slide = value as u8;
                }
            }
        });
    }
    pub(super) fn stop_sounds(&mut self) {
        self.events.clear();
        self.held.fill(None);
        self.live = 0;
        self.overflow = false;
        self.stopped_parts.fill(None);
        if let Some(delay) = &mut self.delay {
            delay.clear();
        }
    }

    // A shared processor cannot be reset without interrupting its siblings.
    // Each logical part has its own MIDI channel and dedicated output. Keep
    // that return closed until a new attack can reach it, including PDC.
    pub(super) fn stop_part(&mut self, channel: u8, output: Option<usize>, latency: usize) {
        self.stopped_parts[usize::from(channel)] = Some(StoppedPart {
            output,
            latency,
            until_attack: None,
        });
    }

    pub(super) fn silence_parts(&mut self, main: &mut [Stereo], returns: &mut [Bus]) {
        for slot in &mut self.stopped_parts {
            let Some(part) = slot else { continue };
            let frames = main.len();
            let count = part.until_attack.unwrap_or(frames).min(frames);
            match part.output {
                None => main[..count].fill([0.; 2]),
                Some(i) => returns[i][..count].fill([0.; 2]),
            }
            if let Some(remaining) = &mut part.until_attack {
                *remaining -= count;
                if *remaining == 0 {
                    *slot = None;
                }
            }
        }
    }

    #[cfg(test)]
    fn begin(&mut self, start: Option<u64>, frames: usize, source: &Instrument) {
        self.schedule(
            start.map(|start| NoteWindow {
                start,
                paused: false,
                shifts: &[],
            }),
            frames,
            source,
        );
    }

    pub(super) fn schedule(
        &mut self,
        window: Option<NoteWindow<'_>>,
        frames: usize,
        source: &Instrument,
    ) {
        self.events.clear();
        self.live = 0;
        let start = window.map(|w| w.start);
        // A jump can land inside a later unison in the same slot. Release
        // the previous occurrence before chasing any new expression.
        if self.rewind || start != self.next_frame {
            for i in 0..MAX_VOICES {
                self.release(i, 0)
            }
            self.rewind = false;
        }
        self.next_frame = window.map(|w| w.start + if w.paused { 0 } else { frames as u64 });
        let Some(window) = window else {
            return;
        };
        for (id, voice) in source.voices.iter().enumerate() {
            let mut spans = window.spans(id, voice, frames).peekable();
            if spans
                .peek()
                .is_none_or(|s| s.scheduled.note.start >= window.start)
            {
                self.release(id, 0)
            }
            for span in spans {
                let scheduled = span.scheduled;
                let n = &scheduled.note;
                if self.overflow {
                    break;
                }
                let attack = self.held[id].is_none();
                let offset = span.first;
                if attack {
                    if window.paused {
                        continue;
                    }
                    self.hold(id, scheduled.channel, n, offset as u16);
                }
                if !window.paused
                    && let Some(binding) = &scheduled.expression
                {
                    self.expression(
                        id,
                        binding,
                        window.start + offset as u64,
                        offset,
                        span.last - offset,
                        attack,
                    );
                }
                if span.last < frames {
                    self.release(id, span.last as u16)
                }
            }
        }
    }
    pub(super) fn finish(&mut self) {
        for i in 0..live::POLYPHONY {
            if self.live & (1 << i) == 0 {
                self.release(MAX_VOICES + i, 0)
            }
        }
        // Unstable slice sorting has no allocator fallback. A release at the
        // same offset precedes reusing a slot. IDs survive slot preemption.
        self.events
            .sort_unstable_by_key(|e| (e.offset, e.kind, e.slot));
    }

    pub(super) fn notes(&mut self, instrument: bool, frames: usize) -> Option<&[Event]> {
        if self.overflow {
            return None;
        }
        let events = self.events.as_slice();
        if instrument && let Some(delay) = &mut self.delay {
            return delay.advance(events, frames);
        }
        Some(events)
    }

    fn live_note(&mut self, id: usize, channel: u8, n: Note, fresh: bool) {
        // Keep a tap released before its first fragment for one fragment.
        // finish() then emits the matching off, even on a stopped transport.
        if fresh || n.end == u64::MAX {
            self.live |= 1 << id;
            let slot = MAX_VOICES + id;
            if fresh {
                self.release(slot, 0)
            }
            if self.held[slot].is_none() {
                self.hold(slot, channel, &n, 0)
            }
        }
    }
}

impl Channel {
    pub(in super::super) fn live_note(
        &mut self,
        id: usize,
        channel: u8,
        n: Note,
        fresh: bool,
    ) -> bool {
        let Some(midi) = &mut self.host_midi else {
            return false;
        };
        if midi.source != LocalSource::Silent {
            midi.live_note(id, channel, n, fresh);
        }
        midi.source != LocalSource::SynthAndMedia
    }
}
