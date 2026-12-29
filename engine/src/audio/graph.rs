//! Resolve track connections on the control thread, then compile a serial
//! schedule. Every node owns its state and destination indices remain stable
//! until the entire playback plan is replaced.
use super::controls::{Compiler, Expression, Fader, Midi, NoteExpression, Receiver, StripClock};
use super::{Click, MAX_VOICES, Note, Project, Status, live, media};
use crate::model::{Routing, Track, routing::Tap};
use crate::plugins::host::{
    Plan,
    shared::{Block, Bus, Endpoint},
};
use std::collections::BTreeMap;
mod hosted;
mod parts;
use hosted::{Clock, Midi as HostMidi};
use parts::NoteTarget;

pub(super) const BLOCK: usize = 128;
pub(super) type Stereo = [f32; 2];

struct ScheduledNote {
    note: Note,
    channel: u8,
    expression: Option<Box<NoteExpression>>,
}

#[derive(Default)]
struct Voice {
    notes: Vec<ScheduledNote>,
    next: usize,
    loop_next: usize,
}

#[derive(Default)]
struct Instrument {
    channel: Option<u8>,
    voices: Vec<Voice>,
    controls: Receiver,
}

impl Instrument {
    fn push(&mut self, note: Note, channel: u8, expression: Option<Box<NoteExpression>>) {
        let i = self
            .voices
            .iter()
            .position(|v| v.notes.last().is_none_or(|n| n.note.end <= note.start))
            .unwrap_or(self.voices.len());
        if i == self.voices.len() {
            self.voices.push(Voice::default());
        }
        self.voices[i].notes.push(ScheduledNote {
            note,
            channel,
            expression,
        });
    }

    fn render(&mut self, start: u64, rate: f64, out: &mut [Stereo]) -> bool {
        let controls = self.controls.block(self.channel.unwrap_or(1));
        let mut scratch = None;
        let end = start + out.len() as u64;
        let mut active = false;
        for voice in &mut self.voices {
            while let Some(ScheduledNote {
                note, expression, ..
            }) = voice.notes.get(voice.next)
            {
                if note.start >= end {
                    break;
                }
                if !active {
                    out.fill([0.; 2]);
                    active = true;
                }
                let first = note.start.saturating_sub(start) as usize;
                let last = (note.end.min(end) - start) as usize;
                let controls = if let Some(binding) = expression {
                    let block = scratch.get_or_insert_with(|| [Expression::default(); BLOCK]);
                    binding.prepare(
                        start + first as u64,
                        controls.map(|channel| &channel[first..last]),
                        &mut block[first..last],
                    );
                    Some(&*block)
                } else {
                    controls
                };
                for (offset, frame) in out[first..last].iter_mut().enumerate() {
                    let at = start + (first + offset) as u64;
                    let expression =
                        controls.map_or(Expression::default(), |block| block[first + offset]);
                    let pitch_age = expression.pitch_time(at) - note.pitch_origin;
                    let value = note.sample(at, pitch_age, rate)
                        * note.gain
                        * expression.gain(at - note.start, rate);
                    frame[0] += value;
                    frame[1] += value;
                }
                if note.end > end {
                    break;
                }
                voice.next += 1;
            }
        }
        active
    }
}

pub(super) struct Channel {
    pub(super) note_target: Option<NoteTarget>,
    instrument: Instrument,
    host_midi: Option<Box<HostMidi>>,
    media: media::Timeline,
    buffer: Box<[Stereo; BLOCK]>,
    active: bool,
    fader: Option<Fader>,
    latency: usize,
    midi: Midi,
    source_delay: Delay,
    inserts: Vec<Insert>,
    outputs: Vec<Output>,
    buffered: bool,
    track: usize,
}

/// All storage belongs to the plan. Advance even on silent fragments so a
/// short voice or the end of a selection can drain through a longer delay.
#[derive(Default)]
struct Delay {
    frames: Box<[Stereo]>,
    next: usize,
}

impl Delay {
    fn new(frames: usize) -> Self {
        Self {
            frames: vec![[0.; 2]; frames].into_boxed_slice(),
            next: 0,
        }
    }

    fn push(&mut self, input: Stereo) -> Stereo {
        if self.frames.is_empty() {
            return input;
        }
        let output = std::mem::replace(&mut self.frames[self.next], input);
        self.next += 1;
        if self.next == self.frames.len() {
            self.next = 0;
        }
        output
    }

    fn apply(&mut self, buffer: &mut [Stereo]) {
        if !self.frames.is_empty() {
            for frame in buffer {
                *frame = self.push(*frame);
            }
        }
    }
}

struct Insert {
    worker: Option<Box<Endpoint>>,
    arrival: usize,
    keys: Vec<Bus>,
    returns: Vec<Bus>,
    align: Delay,
    latency: Delay,
}

struct Output {
    target: Option<usize>,
    sidechain: Option<usize>,
    input_bus: usize,
    output_bus: Option<(usize, usize)>,
    pre: bool,
    gain: f32,
    delay: Delay,
}

fn coefficients([db, pan]: Stereo) -> Stereo {
    let linear = 10f32.powf(db / 20.);
    // Unity at center preserves stereo signals routed through a bus.
    if pan == 0. {
        [linear; 2]
    } else {
        let (right, left) = ((pan + 1.) * std::f32::consts::FRAC_PI_4).sin_cos();
        let scale = linear * std::f32::consts::SQRT_2;
        [left.max(0.) * scale, right * scale]
    }
}

impl Channel {
    fn new(
        track: usize,
        t: &Track,
        route: &Routing,
        slots: &[usize],
        note_target: Option<NoteTarget>,
        mut fader: Fader,
        midi: Midi,
    ) -> Self {
        fader.prepare(coefficients);
        let timing = &route.timing[track];
        let inserts = t
            .inserts
            .iter()
            .take(route.required_inserts[track])
            .zip(&timing.inserts)
            .map(|(slot, time)| Insert {
                worker: None,
                arrival: time.arrival,
                // Bus zero uses the strip itself. Only reserve buffers through
                // the highest connected auxiliary index, including any gaps.
                keys: vec![[[0.; 2]; BLOCK]; time.input_mask.max(1).ilog2() as usize],
                returns: vec![[[0.; 2]; BLOCK]; time.output_mask.max(1).ilog2() as usize],
                align: Delay::new(time.main_delay),
                latency: Delay::new(slot.latency_frames),
            })
            .collect();
        let mut buffered = timing.output_latency != 0;
        let outputs = route.edges[track]
            .iter()
            .filter(|e| e.enabled)
            .map(|e| {
                let send = e.send.map(|k| &t.sends[k]);
                buffered |= e.delay_frames != 0;
                Output {
                    target: e.target.map(|j| slots[j]),
                    sidechain: e.sidechain,
                    pre: send.is_some_and(|s| s.tap == Tap::Pre),
                    input_bus: e.input_bus,
                    output_bus: e.output_bus,
                    gain: send.map_or(1., |s| 10f32.powf(s.gain_db / 20.)),
                    delay: Delay::new(e.delay_frames),
                }
            })
            .collect();
        Self {
            note_target,
            media: media::Timeline::default(),
            instrument: Instrument {
                controls: midi.receiver(),
                channel: t.midi_channel,
                ..Default::default()
            },
            host_midi: None,
            buffer: Box::new([[0.; 2]; BLOCK]),
            active: false,
            // A processor retained only for other parts has no main strip to meter.
            fader: (route.channels[track] || route.sources[track]).then_some(fader),
            latency: timing.output_latency,
            midi,
            source_delay: Delay::new(timing.source_delay),
            inserts,
            outputs,
            buffered,
            track,
        }
    }

    pub(super) fn input(&mut self, frames: usize) -> &mut [Stereo] {
        let input = &mut self.buffer[..frames];
        if !self.active {
            input.fill([0.; 2]);
            self.active = true;
        }
        input
    }

    pub(super) fn live_input(
        &mut self,
        frames: usize,
        channel: u8,
    ) -> (&mut [Stereo], Option<&[Expression; BLOCK]>) {
        self.input(frames);
        (
            &mut self.buffer[..frames],
            self.instrument.controls.block(channel),
        )
    }

    fn process(
        &mut self,
        index: usize,
        rest: &mut [Channel],
        master: &mut [Stereo],
        peak: &mut Stereo,
        clock: Option<StripClock>,
        host_clock: Option<&Clock>,
    ) {
        if !self.active && !self.buffered {
            return;
        }
        let frames = master.len();
        self.input(frames);
        let main = &mut self.buffer[..frames];
        if let Some(midi) = &mut self.host_midi {
            if midi.silent {
                main.fill([0.; 2]);
            }
            midi.finish()
        }
        for slot in &mut self.inserts {
            slot.align.apply(main);
            if let Some(worker) = &mut slot.worker {
                let midi = self.host_midi.as_ref().unwrap();
                // Other parts' notes must not reach effects on the owner's main output.
                let notes =
                    if !worker.instrument && self.note_target.is_some_and(NoteTarget::is_part) {
                        &[][..]
                    } else {
                        if midi.overflow {
                            worker.fail()
                        }
                        &midi.events[..midi.count]
                    };
                host_clock.unwrap().submit(
                    worker,
                    clock,
                    slot.arrival,
                    notes,
                    main,
                    &slot.keys,
                    &mut slot.returns,
                    &mut slot.latency,
                );
                continue;
            }
            // An empty slot has a separate aligned key inlet and no effect.
            // Its reserved pipeline latency applies once, after the join.
            slot.latency.apply(main);
        }
        let mut post = [[0.; 2]; BLOCK];
        if let Some(fader) = &self.fader {
            for (offset, (frame, input)) in post.iter_mut().zip(main.iter()).enumerate() {
                let gain = fader.at(clock.and_then(|c| c.at(offset, self.latency)));
                for i in 0..2 {
                    // Long chains of boosted buses must remain finite, even
                    // before an opposing channel or hard pan reaches the master.
                    let sample = (input[i] * gain[i]).clamp(-1e30, 1e30);
                    peak[i] = peak[i].max(sample.abs().min(1.));
                    frame[i] = sample;
                }
            }
        }
        for output in &mut self.outputs {
            let input = match output.output_bus {
                Some((slot, bus)) => &self.inserts[slot].returns[bus - 1][..frames],
                None if output.pre => &*main,
                None => &post[..frames],
            };
            let dest = match output.target {
                None => &mut *master,
                Some(target) => {
                    let channel = &mut rest[target - index - 1];
                    match output.sidechain {
                        None => channel.input(frames),
                        Some(slot) => {
                            &mut channel.inserts[slot].keys[output.input_bus - 1][..frames]
                        }
                    }
                }
            };
            for (frame, &input) in dest.iter_mut().zip(input) {
                let sample = output.delay.push(input);
                for i in 0..2 {
                    frame[i] += (sample[i] * output.gain).clamp(-1e30, 1e30);
                }
            }
        }
    }
}

#[derive(Default)]
struct Master {
    gain: f32,
    click: Option<Click>,
    click_delay: Delay,
}

impl Master {
    fn render(&mut self, start: Option<u64>, rate: f64, out: &mut [Stereo]) {
        for (i, frame) in out.iter_mut().enumerate() {
            let click = self
                .click
                .as_ref()
                .zip(start)
                .map_or(0., |(c, frame)| c.sample(frame + i as u64, rate));
            let click = self.click_delay.push([click; 2])[0];
            *frame = frame.map(|value| ((value + click) * self.gain).clamp(-1., 1.));
        }
    }
}

enum Job {
    Instrument(usize),
    Live,
    Channel(usize),
    Master,
}

/// No scheduling decisions are made in the callback. Every source can run
/// independently, then each strip runs after all producers feeding its bus.
#[derive(Default)]
struct SerialSchedule {
    jobs: Vec<Job>,
}

impl SerialSchedule {
    fn compile(channels: &[Channel]) -> Self {
        let mut jobs = Vec::with_capacity(2 * channels.len() + 2);
        for i in 0..channels.len() {
            jobs.push(Job::Instrument(i));
        }
        jobs.push(Job::Live);
        for i in 0..channels.len() {
            jobs.push(Job::Channel(i));
        }
        jobs.push(Job::Master);
        Self { jobs }
    }

    fn run(
        &self,
        nodes: &mut Nodes,
        start: Option<u64>,
        rate: f64,
        out: &mut [Stereo],
        mut live: Option<&mut live::Voices>,
    ) {
        out.fill([0.; 2]);
        for job in &self.jobs {
            match *job {
                Job::Instrument(i) => {
                    let node = &mut nodes.channels[i];
                    // Project curves never open or send to a physical port.
                    node.instrument
                        .controls
                        .prepare(&node.midi, start, out.len());
                    for insert in &mut node.inserts {
                        for bus in insert.keys.iter_mut().chain(insert.returns.iter_mut()) {
                            bus[..out.len()].fill([0.; 2]);
                        }
                    }
                    if let Some(midi) = &mut node.host_midi {
                        midi.begin(start, out.len(), &node.instrument);
                        if midi.instrument {
                            node.active = false;
                            continue;
                        }
                    }
                    node.active = start.is_some_and(|start| {
                        let input = &mut node.buffer[..out.len()];
                        let active = node.instrument.render(start, rate, input);
                        node.media.mix(start, input, active)
                    });
                }
                Job::Live => {
                    if let Some(voices) = live.take() {
                        voices.render(rate, out.len(), &mut nodes.channels);
                    }
                    for node in &mut nodes.channels {
                        if !node.source_delay.frames.is_empty() {
                            node.input(out.len());
                            node.source_delay.apply(&mut node.buffer[..out.len()]);
                        }
                    }
                }
                Job::Channel(i) => {
                    let (done, rest) = nodes.channels.split_at_mut(i + 1);
                    let node = &mut done[i];
                    node.process(
                        i,
                        rest,
                        out,
                        &mut nodes.peaks[node.track],
                        nodes.clock,
                        nodes.host_clock.as_deref(),
                    );
                }
                Job::Master => nodes.master.render(start, rate, out),
            }
        }
        if let Some(clock) = &mut nodes.clock {
            clock.advance(out.len());
        }
    }
}

#[derive(Default)]
struct Nodes {
    clock: Option<StripClock>,
    host_clock: Option<Box<Clock>>,
    channels: Vec<Channel>,
    master: Master,
    peaks: Vec<Stereo>,
}

#[derive(Default)]
pub(super) struct Graph {
    nodes: Nodes,
    schedule: SerialSchedule,
    pub(super) routes: BTreeMap<live::TrackId, usize>,
}

impl Graph {
    pub(super) fn compile(
        p: &Project,
        state: &Status,
        rate: f64,
        frame: u64,
        loop_start: u64,
        loop_end: u64,
        routing: Routing,
        media: Vec<media::Timeline>,
        hosted: Option<&Plan>,
    ) -> Result<Self, String> {
        let mut slots = vec![0usize; p.tracks.len()];
        let order: Vec<_> = routing
            .order
            .iter()
            .copied()
            .filter(|&i| routing.required[i])
            .collect();
        for (slot, &index) in order.iter().enumerate() {
            slots[index] = slot;
        }
        let mut compiler = Compiler::new(p, rate)?;
        let owners = parts::owners(p, &routing, &slots, |i| {
            hosted
                .and_then(|plan| plan.endpoints.get(&(i, 0)))
                .is_some_and(|endpoint| endpoint.instrument)
        });
        let mut channels = Vec::with_capacity(order.len());
        let mut routes = BTreeMap::new();
        let mut notes = Vec::new();
        for &index in &order {
            let t = &p.tracks[index];
            let source = routing.sources[index];
            let mut controls = compiler.track(index, &routing)?;
            let target = NoteTarget::resolve(slots[index], controls.part, &owners);
            if source {
                routes.insert(live::TrackId::new(&t.id), slots[index]);
            }
            if let Some(target) = target.filter(|_| source) {
                for clip in &t.clips {
                    for note in &clip.notes {
                        let onset = controls.take_onset(p, rate, clip, note);
                        if onset.end <= onset.start || onset.velocity == 0 {
                            continue;
                        }
                        let mut voice = Note::new(
                            onset.start,
                            onset.end,
                            note.midi,
                            onset.velocity,
                            t.sound,
                            rate,
                        );
                        voice.pitch_origin = onset.pitch_origin;
                        notes.push((
                            index,
                            onset.id,
                            voice,
                            target.slot,
                            target.channel(controls.channel),
                            onset.expression,
                        ));
                    }
                }
            }
            let mut channel = Channel::new(
                index,
                t,
                &routing,
                &slots,
                target,
                controls.fader,
                controls.midi,
            );
            if let Some(timeline) = media.get(index) {
                channel.media = timeline.clone();
            }
            channels.push(channel);
        }
        // Admission is global and deterministic even with more than 64
        // simultaneous notes or when a user moves a track in the arrangement.
        notes.sort_by(|(i, left, a, ..), (j, right, b, ..)| {
            a.start
                .cmp(&b.start)
                .then_with(|| p.tracks[*i].id.cmp(&p.tracks[*j].id))
                .then_with(|| left.cmp(right))
        });
        let mut until = [0; MAX_VOICES];
        for (_, _, note, slot, channel, expression) in notes {
            if let Some(free) = until.iter_mut().find(|u| **u <= note.start) {
                *free = note.end;
                channels[slot].instrument.push(note, channel, expression);
            }
        }
        for channel in &mut channels {
            for voice in &mut channel.instrument.voices {
                voice.next = voice.notes.partition_point(|n| n.note.end <= frame);
                voice.loop_next = voice.notes.partition_point(|n| n.note.end <= loop_start);
            }
        }
        let master = Master {
            gain: 10f32.powf(state.master_gain / 20.),
            click: state.metronome.then(|| Click::compile(p, rate)),
            click_delay: Delay::new(if state.metronome {
                routing.latency_frames
            } else {
                0
            }),
        };
        let schedule = SerialSchedule::compile(&channels);
        Ok(Self {
            nodes: Nodes {
                clock: (state.playing && frame < loop_end)
                    .then(|| StripClock::new(frame, loop_end, state.looping.then_some(loop_start))),
                host_clock: None,
                channels,
                master,
                peaks: vec![[0.; 2]; p.tracks.len()],
            },
            schedule,
            routes,
        })
    }

    pub(super) fn begin_block(&mut self, frames: usize, rate: f64) {
        let release = (-6. * frames as f32 / rate as f32).exp();
        for peak in &mut self.nodes.peaks {
            *peak = peak.map(|x| x * release);
        }
    }

    pub(super) fn render(
        &mut self,
        start: Option<u64>,
        rate: f64,
        out: &mut [Stereo],
        live: Option<&mut live::Voices>,
    ) {
        self.schedule.run(&mut self.nodes, start, rate, out, live);
    }

    pub(super) fn rewind(&mut self) {
        for node in &mut self.nodes.channels {
            if let Some(midi) = &mut node.host_midi {
                midi.rewind = true
            }
            for voice in &mut node.instrument.voices {
                voice.next = voice.loop_next;
            }
        }
    }

    pub(super) fn peaks(&self) -> &[Stereo] {
        &self.nodes.peaks
    }

    pub(super) fn clear_peaks(&mut self) {
        self.nodes.peaks.fill([0.; 2]);
    }

    #[cfg(test)]
    pub(super) fn voice_count(&self) -> usize {
        self.nodes
            .channels
            .iter()
            .map(|n| n.instrument.voices.len())
            .sum()
    }
}
