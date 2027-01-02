//! Compile dependency levels before publication. Each strip writes only its
//! own result. Destinations then pull edges in the original stable order.
use super::controls::{Compiler, Expression, Fader, Midi, NoteExpression, Receiver, StripClock};
use super::modulation::Runtime;
use super::{Click, MAX_VOICES, Note, Project, Status, ara, live, media};
use crate::model::{Routing, Track, routing::Tap};
use crate::plugins::host::{
    Plan,
    shared::{Bus, Endpoint},
};
use std::{collections::BTreeMap, sync::Arc};
mod dependencies;
mod hosted;
mod lane;
mod levels;
mod metering;
mod parts;
mod schedule;
mod transport;
pub(super) use hosted::Clock;
use hosted::{LocalSource, Midi as HostMidi};
pub(super) use levels::LevelMeters;
pub(crate) use metering::{TrackMeters, annotate_track_load};
use parts::NoteTarget;
use schedule::Schedule;
pub(super) use transport::Fade;
use transport::{NoteWindow, Shift};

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
}

#[derive(Default)]
struct Instrument {
    channel: Option<u8>,
    voices: Vec<Voice>,
    midi: Midi,
    media: media::Timeline,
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

    fn render(
        &self,
        window: NoteWindow<'_>,
        rate: f64,
        out: &mut [Stereo],
        receiver: &Receiver,
    ) -> bool {
        let controls = receiver.block(self.channel.unwrap_or(1));
        let mut scratch = None;
        let mut active = false;
        for (id, voice) in self.voices.iter().enumerate() {
            for span in window.spans(id, voice, out.len()) {
                let ScheduledNote {
                    note, expression, ..
                } = span.scheduled;
                if !active {
                    out.fill([0.; 2]);
                    active = true;
                }
                let first = span.first;
                let last = span.last;
                let controls = if let Some(binding) = expression {
                    let block = scratch.get_or_insert_with(|| [Expression::default(); BLOCK]);
                    let until = if window.paused { first + 1 } else { last };
                    binding.prepare(
                        window.start + first as u64,
                        controls.map(|channel| &channel[first..until]),
                        &mut block[first..until],
                    );
                    if window.paused {
                        let value = block[first];
                        block[first..last].fill(value);
                    }
                    Some(&*block)
                } else {
                    controls
                };
                for (offset, frame) in out[first..last].iter_mut().enumerate() {
                    let at = window.start + (first + offset) as u64;
                    let expression =
                        controls.map_or(Expression::default(), |block| block[first + offset]);
                    let pitch_age =
                        expression.pitch_time(at) - note.pitch_origin + span.shift.pitch;
                    let age_frame = at + span.shift.elapsed;
                    let value = note.sample(age_frame, pitch_age, rate)
                        * note.gain
                        * expression.gain(age_frame - note.start, rate);
                    frame[0] += value;
                    frame[1] += value;
                }
            }
        }
        active
    }
}

pub(super) struct Channel {
    pub(super) note_target: Option<NoteTarget>,
    instrument: Arc<Instrument>,
    shifts: Box<[Shift]>,
    controls: Receiver,
    host_midi: Option<Box<HostMidi>>,
    buffer: Box<Bus>,
    post: Box<Bus>,
    peak: Stereo,
    measured_ns: [u64; 2],
    active: bool,
    fader: Option<Arc<Fader>>,
    modulated: bool,
    vca: super::vca::Gain,
    fader_delay: Delay,
    latency: usize,
    source_delay: Delay,
    inserts: Vec<Insert>,
    outputs: Vec<Output>,
    buffered: bool,
    track: usize,
}

/// All storage belongs to the plan. Advance even on silent fragments so a
/// short voice or the end of a selection can drain through a longer delay.
#[derive(Default)]
pub(super) struct Delay {
    frames: Box<[Stereo]>,
    next: usize,
    invalid: usize,
}

impl Delay {
    pub(super) fn new(frames: usize) -> Self {
        Self {
            frames: vec![[0.; 2]; frames].into_boxed_slice(),
            next: 0,
            invalid: 0,
        }
    }

    // Invalidate the ring in constant time. Every stale frame is overwritten
    // once before the corresponding position can be read again.
    pub(super) fn clear(&mut self) {
        self.invalid = self.frames.len();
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
        if self.invalid == 0 {
            output
        } else {
            self.invalid -= 1;
            [0.; 2]
        }
    }

    pub(super) fn apply(&mut self, buffer: &mut [Stereo]) {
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
    // (insert position, zero-based buffer slot) in the receiving and sending strips.
    sidechain: Option<(usize, usize)>,
    aux_return: Option<(usize, usize)>,
    pre: bool,
    gain: f32,
    delay: Delay,
    fade: Fade,
}

fn bus_slot(buses: &[u32], address: usize) -> usize {
    buses
        .binary_search_by_key(&address, |&bus| bus as usize)
        .expect("routing collects every connected bus before graph compilation")
}

pub(super) fn coefficients([db, pan]: Stereo) -> Stereo {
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
        fader: Fader,
        midi: Midi,
    ) -> Self {
        let timing = &route.timing[track];
        let inserts = t
            .inserts
            .iter()
            .take(route.required_inserts[track])
            .zip(&timing.inserts)
            .map(|(slot, time)| Insert {
                worker: None,
                arrival: time.arrival,
                keys: vec![[[0.; 2]; BLOCK]; time.input_buses.len()],
                returns: vec![[[0.; 2]; BLOCK]; time.output_buses.len()],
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
                    sidechain: e.target.zip(e.sidechain).map(|(track, slot)| {
                        let insert = &route.timing[track].inserts[slot];
                        (slot, bus_slot(&insert.input_buses, e.input_bus))
                    }),
                    aux_return: e.output_bus.map(|(slot, bus)| {
                        (slot, bus_slot(&timing.inserts[slot].output_buses, bus))
                    }),
                    pre: send.is_some_and(|s| s.tap == Tap::Pre),
                    gain: send.map_or(1., |s| 10f32.powf(s.gain_db / 20.)),
                    delay: Delay::new(e.delay_frames),
                    fade: Fade::default(),
                }
            })
            .collect();
        Self {
            note_target,
            controls: midi.receiver(),
            instrument: Arc::new(Instrument {
                midi,
                channel: t.midi_channel,
                ..Default::default()
            }),
            shifts: Box::default(),
            host_midi: None,
            buffer: Box::new([[0.; 2]; BLOCK]),
            post: Box::new([[0.; 2]; BLOCK]),
            peak: [0.; 2],
            measured_ns: [0; 2],
            active: false,
            // A processor retained only for other parts has no main strip to meter.
            fader: (route.channels[track] || route.sources[track]).then(|| Arc::new(fader)),
            modulated: false,
            vca: Default::default(),
            fader_delay: Delay::new(timing.fader_delay),
            latency: timing.output_latency,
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
        (&mut self.buffer[..frames], self.controls.block(channel))
    }

    fn source(&mut self, start: Option<u64>, paused: Option<u64>, rate: f64, frames: usize) {
        if let Some(at) = paused {
            self.controls.hold(&self.instrument.midi, at, frames);
        } else {
            self.controls.prepare(&self.instrument.midi, start, frames);
        }
        for insert in &mut self.inserts {
            for bus in insert.keys.iter_mut().chain(insert.returns.iter_mut()) {
                bus[..frames].fill([0.; 2]);
            }
        }
        let window = start.or(paused).map(|start| NoteWindow {
            start,
            paused: paused.is_some(),
            shifts: &self.shifts,
        });
        let mut source = LocalSource::SynthAndMedia;
        if let Some(midi) = &mut self.host_midi {
            source = midi.source;
            if source == LocalSource::Silent {
                self.active = false;
                return;
            }
            midi.schedule(window, frames, &self.instrument);
        }
        self.active = window.is_some_and(|window| {
            let input = &mut self.buffer[..frames];
            let active = source == LocalSource::SynthAndMedia
                && self.instrument.render(window, rate, input, &self.controls);
            start.map_or(active, |at| self.instrument.media.mix(at, input, active))
        });
        if let Some(at) = paused {
            for shift in &mut self.shifts {
                shift.advance(at, frames);
            }
        }
    }

    fn process(&mut self, frames: usize, clock: Option<StripClock>, host_clock: Option<&Clock>) {
        self.peak = [0.; 2];
        if !self.active && !self.buffered {
            return;
        }
        self.input(frames);
        let main = &mut self.buffer[..frames];
        if let Some(midi) = &mut self.host_midi {
            if midi.source == LocalSource::Silent {
                main.fill([0.; 2]);
            }
            midi.finish()
        }
        for slot in &mut self.inserts {
            slot.align.apply(main);
            if let Some(worker) = &mut slot.worker {
                let midi = self.host_midi.as_mut().unwrap();
                // Other parts' notes must not reach effects on the owner's main output.
                let notes =
                    if !worker.instrument && self.note_target.is_some_and(NoteTarget::is_part) {
                        Some(&[][..])
                    } else {
                        midi.notes(worker.instrument, frames)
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
                if worker.instrument && self.note_target.is_some_and(NoteTarget::is_part) {
                    midi.silence_parts(main, &mut slot.returns);
                }
                continue;
            }
            // An empty slot has a separate aligned key inlet and no effect.
            // Its reserved pipeline latency applies once, after the join.
            slot.latency.apply(main);
        }
        // The owner applies a modulated fader after its upstream detectors.
        if !self.modulated {
            self.apply_fader(frames, clock, |_, gains| gains);
        }
    }

    pub(super) fn detector(&self, post: bool, frame: usize) -> f32 {
        if !self.active || self.fader.is_none() {
            return 0.;
        }
        let [l, r] = if post {
            self.post[frame]
        } else {
            self.buffer[frame]
        };
        l.abs().max(r.abs())
    }

    pub(super) fn apply_fader(
        &mut self,
        frames: usize,
        clock: Option<StripClock>,
        mut transform: impl FnMut(usize, Stereo) -> Stereo,
    ) {
        let peak = &mut self.peak;
        let main = &self.buffer[..frames];
        if let Some(fader) = &self.fader {
            for (offset, (frame, input)) in self.post.iter_mut().zip(main.iter()).enumerate() {
                let at = clock.and_then(|c| c.at(offset, self.latency));
                let gain = self.vca.apply(transform(offset, fader.at(at)), at);
                if !self.active {
                    continue;
                }
                let input = self.fader_delay.push(*input);
                for i in 0..2 {
                    // Long chains of boosted buses must remain finite, even
                    // before an opposing channel or hard pan reaches the master.
                    let sample = (input[i] * gain[i]).clamp(-1e30, 1e30);
                    peak[i] = peak[i].max(sample.abs().min(1.));
                    frame[i] = sample;
                }
            }
        }
    }

    // Only the receiving strip advances its incoming edge delays. Inactive
    // delayed strips were made active by process() to drain their tails.
    fn route(&mut self, edge: usize, target: Option<&mut Channel>, master: &mut [Stereo]) {
        let output = &mut self.outputs[edge];
        if !self.active && !output.fade.active() {
            output.fade = Fade::default();
            return;
        }
        let frames = master.len();
        let input = match output.aux_return {
            Some((slot, index)) => &self.inserts[slot].returns[index][..frames],
            None if output.pre => &self.buffer[..frames],
            None => &self.post[..frames],
        };
        let dest = match target {
            None => master,
            Some(channel) => match output.sidechain {
                None => channel.input(frames),
                Some((slot, index)) => &mut channel.inserts[slot].keys[index][..frames],
            },
        };
        for (frame, &input) in dest.iter_mut().zip(input) {
            let sample = output.delay.push(if self.active { input } else { [0.; 2] });
            let sample = output.fade.apply(sample);
            for i in 0..2 {
                frame[i] += (sample[i] * output.gain).clamp(-1e30, 1e30);
            }
        }
    }
}

#[derive(Default)]
struct Master {
    gain: f32,
    click: Option<Click>,
    click_delay: Delay,
    freeze: bool,
}

impl Master {
    fn render(&mut self, start: Option<u64>, paused: bool, rate: f64, out: &mut [Stereo]) {
        if self.freeze {
            // A floating-point freeze is an intermediate strip signal. Its
            // fader and the master limiter still follow it during playback.
            return;
        }
        for (i, frame) in out.iter_mut().enumerate() {
            let click = self
                .click
                .as_ref()
                .zip(start)
                .map_or(0., |(c, frame)| c.sample(frame + i as u64, rate));
            let click = if paused {
                0.
            } else {
                self.click_delay.push([click; 2])[0]
            };
            *frame = frame.map(|value| (value + click) * self.gain);
        }
    }
}

#[derive(Default)]
struct Nodes {
    modulation: Runtime,
    clock: Option<StripClock>,
    paused: Option<u64>,
    next_input: Option<u64>,
    host_clock: Option<Arc<Clock>>,
    ara: Option<(usize, ara::Renderer)>,
    channels: Vec<Channel>,
    master: Master,
    peaks: Vec<Stereo>,
}

#[derive(Default)]
pub(super) struct Graph {
    nodes: Nodes,
    schedule: Schedule,
    pub(super) outputs: super::channels::BusOutputs,
    level_delays: Vec<Delay>,
    levels: Option<levels::Capture>,
    pub(super) routes: BTreeMap<live::TrackId, usize>,
}

fn channel_slots(routing: &Routing) -> (Vec<usize>, Vec<usize>) {
    let mut slots = vec![0usize; routing.order.len()];
    let order: Vec<_> = routing
        .order
        .iter()
        .copied()
        .filter(|&i| routing.required[i])
        .collect();
    for (slot, &index) in order.iter().enumerate() {
        slots[index] = slot;
    }
    (order, slots)
}

#[test]
fn hosted_freeze_taps_only_the_isolated_output_before_mix_and_limiting() {
    let project = crate::format::parse(
        r#"velto 1
title "Freeze routing"
tempo 120
meter 4/4
bars 1
track key "Detector"
    send key post target:fx -6
end
track target "Target"
    insert fx 0
    gain -12
end
plugin_device fx target fx clap org.example.Comp - on
finish"#,
    )
    .unwrap();
    let mut route = project.routing().unwrap();
    let make_graph = |route: &Routing| {
        // Inspect the routing metadata without scheduling any processing.
        let (order, slots) = channel_slots(route);
        let mut compiler = Compiler::new(&project, 48000.).unwrap();
        let mut graph = Graph::default();
        for index in order {
            let controls = compiler.track(index, route).unwrap();
            graph.nodes.channels.push(Channel::new(
                index,
                &project.tracks[index],
                route,
                &slots,
                None,
                controls.fader,
                controls.midi,
            ));
        }
        graph
    };
    let mut mix = make_graph(&route);
    assert!(mix.prepare_freeze().is_err());
    assert!(!mix.nodes.master.freeze);
    route.isolate(&project.tracks, 1, false);
    let mut stem = make_graph(&route);
    assert!(!stem.nodes.channels[1].outputs[0].pre);
    stem.prepare_freeze().unwrap();
    assert!(stem.nodes.master.freeze);
    assert!(stem.nodes.channels[1].outputs[0].pre);
    assert!(!stem.nodes.channels[0].outputs[0].pre);

    let original = [[1.25, -1.5], [0.5, -0.25]];
    let mut frozen = original;
    stem.finish_output(&mut frozen);
    assert_eq!(frozen, original);
    let mut ordinary = original;
    mix.finish_output(&mut ordinary);
    assert_eq!(ordinary, [[1., -1.], [0.5, -0.25]]);
}

#[test]
fn sparse_routes_precompute_compact_buffer_slots_for_each_direction() {
    let project = crate::format::parse(
        r#"velto 1
title "Sparse buses"
tempo 120
meter 4/4
bars 1
track dest "Destination"
  insert first 0
  insert comp 0
end
track src "Source"
  insert rack 0
  send a rack:4294967295 dest:comp:17 0
  send b rack:35 dest:comp:64 0
  send c rack:4294967295 dest:comp:64 0
end
plugin_device rack src rack vst2 DEADBEEF - on
plugin_device comp dest comp clap org.example.Comp - on
finish"#,
    )
    .unwrap();
    let routing = project.routing().unwrap();
    let (_, slots) = channel_slots(&routing);
    let mut compiler = Compiler::new(&project, 48000.).unwrap();
    let mut channel = |track| {
        let controls = compiler.track(track, &routing).unwrap();
        Channel::new(
            track,
            &project.tracks[track],
            &routing,
            &slots,
            None,
            controls.fader,
            controls.midi,
        )
    };
    let source = channel(1);
    let dest = channel(0);
    assert_eq!(source.inserts[0].returns.len(), 2);
    assert!(source.inserts[0].keys.is_empty());
    assert_eq!(dest.inserts[1].keys.len(), 2);
    assert!(dest.inserts[1].returns.is_empty());
    assert!(dest.inserts[0].keys.is_empty());
    assert!(source.outputs[0].aux_return.is_none());
    assert!(source.outputs[0].sidechain.is_none());
    for (edge, output, input) in [(1, 1, 0), (2, 0, 1), (3, 1, 1)] {
        assert_eq!(source.outputs[edge].target, Some(slots[0]));
        assert_eq!(source.outputs[edge].aux_return, Some((0, output)));
        assert_eq!(source.outputs[edge].sidechain, Some((1, input)));
    }
}

/// Describe the same dependency levels without compiling samples or starting
/// workers. Convert slot indices back to project track indices for clients.
pub(crate) fn channel_levels(routing: &Routing) -> Vec<Vec<usize>> {
    let (order, slots) = channel_slots(routing);
    let mut levels = if let Some(plan) = routing.modulation_plan() {
        super::modulation::levels(plan, routing, &slots)
    } else {
        dependencies::Dependencies::from_targets(order.iter().map(|&track| {
            routing.edges[track]
                .iter()
                .filter(|edge| edge.enabled)
                .map(|edge| edge.target.map(|target| slots[target]))
        }))
        .levels
    };
    for slot in levels.iter_mut().flatten() {
        *slot = order[*slot];
    }
    levels
}

impl Graph {
    pub(super) fn prepare_freeze(&mut self) -> Result<(), String> {
        // Stem isolation leaves exactly one main output. Tap the signal
        // after inserts, leaving all fader automation and sidechain taps
        // untouched, including curves used as drivers by another lane.
        let mut outputs = self
            .nodes
            .channels
            .iter_mut()
            .flat_map(|channel| &mut channel.outputs)
            .filter(|output| output.target.is_none());
        let output = outputs.next().ok_or("Missing track freeze output.")?;
        if outputs.next().is_some() {
            return Err("Freeze requires one isolated stereo output.".into());
        }
        output.pre = true;
        self.nodes.master.freeze = true;
        Ok(())
    }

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
        offline: bool,
    ) -> Result<Self, String> {
        let (order, slots) = channel_slots(&routing);
        let modulation = Runtime::compile(p, &routing, &slots, rate, frame)?;
        let vcas = super::vca::Plan::compile(p, rate)?;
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
            let mut target = NoteTarget::resolve(slots[index], controls.part, &owners);
            if let (Some(part), Some(target)) = (controls.part, target.as_mut())
                && part.output > 1
            {
                let owner = order[target.slot];
                target.return_slot = routing.timing[owner].inserts[0]
                    .output_buses
                    .binary_search(&(part.output - 1))
                    .ok();
            }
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
                            onset.midi,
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
            let modulated = modulation.controls(index);
            if !modulated {
                controls.fader.prepare(coefficients);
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
            channel.modulated = modulated;
            channel.vca = vcas.for_track(index);
            if let Some(timeline) = media.get(index) {
                Arc::get_mut(&mut channel.instrument).unwrap().media = timeline.clone();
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
                Arc::get_mut(&mut channels[slot].instrument)
                    .unwrap()
                    .push(note, channel, expression);
            }
        }
        for node in &mut channels {
            node.shifts = vec![Shift::default(); node.instrument.voices.len()].into_boxed_slice();
        }
        let master = Master {
            freeze: false,
            gain: 10f32.powf(state.master_gain / 20.),
            click: state.metronome.then(|| Click::compile(p, rate)),
            click_delay: Delay::new(if state.metronome {
                routing.latency_frames
            } else {
                0
            }),
        };
        let schedule = Schedule::compile(&channels, offline, &modulation);
        // Prepare before either control-side or device-side priming.
        let level_delays = if offline || routing.latency_frames == 0 {
            Vec::new()
        } else {
            levels::alignment(&channels, routing.latency_frames)
        };
        Ok(Self {
            nodes: Nodes {
                modulation,
                clock: (state.playing && frame < loop_end)
                    .then(|| StripClock::new(frame, loop_end, state.looping.then_some(loop_start))),
                paused: None,
                next_input: None,
                host_clock: None,
                ara: None,
                channels,
                master,
                peaks: vec![[0.; 2]; p.tracks.len()],
            },
            schedule,
            outputs: Default::default(),
            level_delays,
            levels: None,
            routes,
        })
    }

    pub(super) fn output_slot(&self, track: usize) -> Option<usize> {
        self.nodes
            .channels
            .iter()
            .position(|channel| channel.track == track)
    }

    pub(super) fn begin_block(&mut self, frames: usize, rate: f64) {
        self.outputs.begin_block();
        let release = (-6. * frames as f32 / rate as f32).exp();
        for peak in &mut self.nodes.peaks {
            *peak = peak.map(|x| x * release);
        }
    }

    pub(super) fn attach_ara(
        &mut self,
        renderer: ara::Renderer,
        project: &Project,
        state: &Status,
        rate: f64,
        hosted: bool,
    ) -> Result<(), String> {
        let slot = self
            .nodes
            .channels
            .iter()
            .position(|channel| channel.track == renderer.track)
            .ok_or("Missing ARA source track.")?;
        if !hosted {
            self.nodes.host_clock = Some(Arc::new(Clock::new(project.clone(), state, rate)));
        }
        self.nodes.ara = Some((slot, renderer));
        Ok(())
    }

    pub(super) fn prime_ara(&mut self, frames: usize) -> usize {
        let Some((_, renderer)) = &mut self.nodes.ara else {
            return 0;
        };
        renderer.prime(self.nodes.host_clock.as_deref().unwrap(), frames)
    }

    pub(super) fn has_ara(&self) -> bool {
        self.nodes.ara.is_some()
    }

    pub(super) fn allow_ara_audition(&mut self) {
        if let Some((_, renderer)) = &mut self.nodes.ara {
            renderer.audition = true;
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
        // The scheduler has joined all strips. Their post-fader buffers are
        // independent of master gain and the output clamp.
        self.outputs.capture(out.len(), |slot| {
            let channel = &self.nodes.channels[slot];
            (channel.active && channel.fader.is_some()).then_some(&channel.post[..out.len()])
        });
        self.finish_output(out);
    }

    fn finish_output(&mut self, out: &mut [Stereo]) {
        // Meter before limiting. A float freeze still has a fader and master
        // stage ahead of it on playback, so preserve its full range.
        self.capture_levels(out);
        if self.nodes.master.freeze {
            return;
        }
        for frame in out {
            *frame = frame.map(|sample| sample.clamp(-1., 1.));
        }
    }

    pub(super) fn rewind(&mut self) {
        self.nodes.next_input = None;
        for node in &mut self.nodes.channels {
            node.shifts.fill(Shift::default());
            if let Some(midi) = &mut node.host_midi {
                midi.rewind = true
            }
        }
    }

    pub(super) fn peaks(&self) -> &[Stereo] {
        &self.nodes.peaks
    }

    pub(super) fn modulation(&self) -> &[f32] {
        &self.nodes.modulation.readings
    }

    pub(super) fn passive_connections(&self) -> &[usize] {
        &self.nodes.modulation.passive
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
