//! The device preview and offline renderer share one sample mixer.
pub(crate) mod ara;
pub(crate) mod capture;
pub(crate) mod channels;
pub(crate) mod codecs;
mod controls;
pub(crate) mod devices;
mod drain;
pub(crate) mod export_format;
mod graph;
#[cfg(test)]
mod graph_tests;
pub(crate) mod live;
pub(crate) mod loudness;
pub(crate) mod media;
mod midi_chain;
mod modulation;
mod performance;
pub(crate) mod realtime_export;
mod vca;
pub(crate) mod wav;
use graph::{BLOCK, Graph, Stereo};
pub(crate) use graph::{annotate_track_load, channel_levels};

use crate::model::devices::{BusOutput, DeviceStatus, StreamInfo};
use crate::model::{Project, Routing, Sound, Status};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use triple_buffer::{Input, Output, TripleBuffer, triple_buffer};

const MAX_VOICES: usize = 64;

pub fn validate_routing(project: &Project) -> Result<(), (usize, String)> {
    project.routing().map(|_| ())
}

#[derive(Clone, Copy)]
struct Note {
    midi: u8,
    velocity: u8,
    start: u64,
    end: u64,
    pitch_origin: f64,
    cycles_per_frame: f64,
    gain: f32,
    sound: Sound,
}

impl Note {
    fn new(start: u64, end: u64, midi: u8, velocity: u8, sound: Sound, rate: f64) -> Self {
        Self {
            midi,
            velocity,
            start,
            end,
            pitch_origin: start as f64,
            cycles_per_frame: 440. * 2f64.powf((midi as f64 - 69.) / 12.) / rate,
            gain: 0.18 * (velocity as f32 / 127.) * std::f32::consts::FRAC_1_SQRT_2,
            sound,
        }
    }

    fn sample(&self, frame: u64, pitch_age: f64, rate: f64) -> f32 {
        let age = frame - self.start;
        let phase = (pitch_age * self.cycles_per_frame).fract() as f32;
        let wave = match self.sound {
            Sound::Sine => (phase * std::f32::consts::TAU).sin(),
            Sound::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
            Sound::Saw => 2.0 * phase - 1.0,
            Sound::Square => {
                if phase < 0.5 {
                    0.75
                } else {
                    -0.75
                }
            }
            Sound::Noise => {
                let x = (frame as u32).wrapping_mul(0x9e3779b9);
                let hash = (x ^ (x >> 16)).wrapping_mul(0x85ebca6b);
                (hash as i32 as f32 / 2147483648.) / (1. + 40. * age as f32 / rate as f32)
            }
        };
        let attack = age as f64 / (0.004 * rate);
        let release = (self.end - frame - 1) as f64 / (0.012 * rate);
        wave * attack.min(release).min(1.0) as f32
    }
}

struct Click {
    ticks: Vec<(u64, bool)>,
}

impl Click {
    fn compile(p: &Project, rate: f64) -> Self {
        let ticks = (0..p.beats() as u32)
            .map(|i| {
                let beat = f64::from(i);
                let offset = p.bar_position(beat).1 as u32 - 1;
                let accents = p.grouping_at(beat).accent_lengths();
                (
                    p.frame_at(beat, rate),
                    crate::model::time_map::Grouping::starts(accents, offset),
                )
            })
            .collect();
        Self { ticks }
    }

    fn sample(&self, frame: u64, rate: f64) -> f32 {
        // At most 131072 precomputed ticks. The first is always at frame zero.
        let next = self.ticks.partition_point(|&(at, _)| at <= frame);
        let (at, accented) = self.ticks[next - 1];
        let age = (frame - at) as f64 / rate;
        if !(0.0..0.03).contains(&age) {
            return 0.;
        }
        let (frequency, level) = if accented {
            (1600., 0.26)
        } else {
            (1100., 0.17)
        };
        let envelope = (age / 0.001).min(1.) * (1. - age / 0.03).powi(3);
        (level * envelope * (age * frequency * std::f64::consts::TAU).sin()) as f32
    }
}

#[derive(Default)]
struct Playback {
    graph: Graph,
    priming: usize,
    media_warning: Option<String>,
    media_stream: media::Stream,
    input_frame: u64,
    latency: usize,
    drain: drain::Drain,
    host_tail: usize,
    frame: u64,
    length: u64,
    playing: bool,
    looping: bool,
    loop_start: u64,
    loop_end: u64,
    wraps: u64,
}

impl Playback {
    #[cfg(test)]
    fn project(p: &Project, state: &Status, rate: f64) -> Result<Self, String> {
        let routing = p.routing().map_err(|(_, message)| message)?;
        Self::routed(
            p,
            state,
            rate,
            routing,
            None,
            media::Input::Preview(&mut media::Pool::default()),
        )
    }

    #[cfg(test)]
    fn routed(
        p: &Project,
        state: &Status,
        rate: f64,
        routing: Routing,
        range_end: Option<u64>,
        sources: media::Input<'_>,
    ) -> Result<Self, String> {
        Self::compiled(
            p, state, rate, routing, range_end, sources, None, None, None, false,
        )
    }

    fn compiled(
        p: &Project,
        state: &Status,
        rate: f64,
        routing: Routing,
        range_end: Option<u64>,
        sources: media::Input<'_>,
        hosted: Option<&crate::plugins::host::Plan>,
        worker: Option<&crate::plugins::host::ara::Worker>,
        output: Option<&StreamInfo>,
        skip_chase: bool,
    ) -> Result<Self, String> {
        let length = p.frame_at(p.beats(), rate).max(1);
        let mut frame = p.frame_at(state.beat, rate).min(length);
        let mut loop_start = 0;
        // Bound the input schedule before priming, even for exports shorter
        // than the path latency. Only the delay lines drain past this point.
        let mut loop_end = range_end.unwrap_or(length).min(length);
        if state.looping && (state.loop_start > 0. || state.loop_end > 0.) {
            if state.loop_end > 0. {
                loop_end = p.frame_at(state.loop_end, rate).clamp(1, length);
            }
            loop_start = p.frame_at(state.loop_start, rate).min(loop_end - 1);
            if state.playing && !(loop_start..loop_end).contains(&frame) {
                frame = loop_start;
            }
        }
        let first = if state.looping { loop_start } else { frame };
        let offline = matches!(sources, media::Input::Export(..));
        let playing = state.playing && frame < loop_end;
        let clock = playing.then(|| {
            controls::StripClock::new(frame, loop_end, state.looping.then_some(loop_start))
        });
        let ara =
            ara::Renderer::prepare(p, &routing, worker, &sources, rate, first..loop_end, clock)?;
        let latency = routing.latency_frames + ara.as_ref().map_or(0, |r| r.latency);
        let media = if playing {
            sources.compile(
                p,
                &routing,
                rate,
                first..loop_end,
                frame,
                state.looping,
                ara.as_ref().and(worker).map(|worker| worker.instance()),
            )?
        } else {
            media::Plan::default()
        };
        let physical = output
            .filter(|_| !offline && state.devices.settings.outputs_for(&p.id).next().is_some())
            .map(|info| (info, channels::alignment(&routing)));
        let mut graph = Graph::compile(
            p,
            state,
            rate,
            frame,
            loop_start,
            loop_end,
            routing,
            media.tracks,
            hosted,
            offline,
        )?;
        if skip_chase {
            graph.skip_chase(frame);
        }
        if let Some((info, alignment)) = physical {
            graph.outputs = channels::BusOutputs::prepare(
                p,
                &state.devices.settings,
                info,
                &alignment,
                |track| graph.output_slot(track),
            )?;
        }
        if let Some(mut renderer) = ara {
            renderer.level = media.ara_level;
            graph.attach_ara(renderer, p, state, rate, hosted.is_some())?;
        }
        let mut plan = Self {
            graph,
            priming: 0,
            media_warning: media.warning,
            media_stream: media.stream,
            input_frame: frame,
            latency,
            drain: drain::Drain::default(),
            host_tail: 0,
            frame,
            length,
            playing,
            looping: state.looping,
            loop_start,
            loop_end,
            wraps: 0,
        };
        // Prime scheduled sources on the control thread. Transport and exported
        // ranges stay in output time. Live input starts only in the callback.
        if (hosted.is_some() || plan.graph.has_ara()) && plan.playing {
            // The callback is the only SPSC producer, even during a seek.
            // Prime in device time and hold the reported playhead at entry.
            plan.priming = latency;
        } else if plan.playing && latency != 0 {
            let mut discard = [[0.; 2]; BLOCK];
            let mut remaining = latency;
            while remaining > 0 {
                let n = remaining.min(BLOCK);
                plan.media_stream.wait(plan.input_frame, n)?;
                plan.graph.outputs.begin_block();
                plan.feed(rate, &mut discard[..n], None);
                remaining -= n;
            }
            plan.graph.clear_peaks();
        }
        plan.media_stream.prime(plan.input_frame)?;
        Ok(plan)
    }

    fn feed(&mut self, rate: f64, mut out: &mut [Stereo], mut live: Option<&mut live::Voices>) {
        while !out.is_empty() {
            if self.input_frame >= self.loop_end {
                if !self.looping {
                    self.graph.render(None, rate, out, live);
                    return;
                }
                self.input_frame = self.loop_start;
                self.graph.rewind();
            }
            let n = (self.loop_end - self.input_frame).min(out.len() as u64) as usize;
            if !self.media_stream.ready(self.input_frame, n) {
                self.playing = false;
                out.fill([0.; 2]);
                return;
            }
            let (part, rest) = out.split_at_mut(n);
            self.graph
                .render(Some(self.input_frame), rate, part, live.as_deref_mut());
            self.media_stream.consumed(self.input_frame, n);
            self.input_frame += n as u64;
            out = rest;
        }
    }

    /// Split on exact sample boundaries even if a single block crosses a loop
    /// more than once. No audio-device assumptions enter the graph scheduler.
    fn render(&mut self, rate: f64, out: &mut [Stereo]) {
        self.mix(rate, out, None);
    }

    fn fragment_len(&self, available: usize) -> usize {
        let remaining = self.loop_end - self.frame;
        // Input may wrap before output because of routing latency. Account
        // for that prefix before a missing first page can stop playback.
        let until_wrap = if self.looping && self.input_frame < self.loop_end {
            remaining.min(self.loop_end - self.input_frame)
        } else {
            remaining
        };
        until_wrap.min(available.min(BLOCK) as u64) as usize
    }

    fn mix(&mut self, rate: f64, mut out: &mut [Stereo], mut live: Option<&mut live::Voices>) {
        self.graph.begin_block(out.len(), rate);
        while self.playing && self.priming != 0 && !out.is_empty() {
            let n = self.priming.min(out.len()).min(BLOCK);
            // Advance only the clip renderer until its first sample is due.
            // Then prime routed delays with all sources on the same frame.
            let lead = self.graph.prime_ara(n);
            if lead != 0 {
                out[..lead].fill([0.; 2]);
                self.graph.outputs.skip(lead);
                self.priming -= lead;
                out = &mut out[lead..];
                continue;
            }
            let (part, rest) = out.split_at_mut(n);
            self.feed(rate, part, live.as_deref_mut());
            part.fill([0.; 2]);
            self.priming -= n;
            out = rest;
        }
        self.graph.start_levels();
        while self.playing && !out.is_empty() {
            let (part, rest) = out.split_at_mut(self.fragment_len(out.len()));
            self.drain.schedule(
                part.len(),
                live.as_ref().is_some_and(|v| v.active()),
                self.latency + self.host_tail,
            );
            self.feed(rate, part, live.as_deref_mut());
            if !self.playing {
                rest.fill([0.; 2]);
                return;
            }
            self.frame += part.len() as u64;
            if self.frame == self.loop_end {
                if self.looping {
                    self.frame = self.loop_start;
                    self.wraps = self.wraps.saturating_add(1);
                } else {
                    self.playing = false;
                    if live.is_some() {
                        self.graph.allow_ara_audition();
                    }
                    self.drain.remaining = self.drain.remaining.max(self.host_tail);
                }
            }
            out = rest;
        }
        if let Some(voices) = live {
            for part in out.chunks_mut(BLOCK) {
                let frames =
                    self.drain
                        .schedule(part.len(), voices.active(), self.latency + self.host_tail);
                if frames != 0 {
                    self.graph
                        .render(None, rate, &mut part[..frames], Some(voices));
                }
                part[frames..].fill([0.; 2]);
            }
        } else {
            out.fill([0.; 2]);
        }
    }

    #[cfg(test)]
    fn step(&mut self, rate: f64) -> Stereo {
        let mut sample = [[0.; 2]];
        self.render(rate, &mut sample);
        sample[0]
    }
}

// A plan owns its own return path. Publishing a replacement immediately
// switches the reader to its initial state, so a late block from an older
// plan cannot overwrite a seek or copy meters in the wrong track order.
#[derive(Clone)]
struct Report {
    frame: u64,
    wraps: u64,
    playing: bool,
    active: bool,
    transport: u64,
    cuts: u64,
    live_events: u64,
    editor_events: u64,
    peaks: Stereo,
    tracks: Vec<Stereo>,
    modulation: Vec<f32>,
    passive_connections: Vec<usize>,
}

impl Report {
    fn draining(&self, published: u64, editor_events: u64) -> bool {
        self.live_events != published || self.editor_events != editor_events || self.active
    }
}

#[test]
fn idle_output_waits_for_the_last_live_event_and_its_tail() {
    let mut report = Report {
        frame: 0,
        wraps: 0,
        playing: false,
        active: false,
        transport: 0,
        cuts: 0,
        live_events: 0,
        editor_events: 0,
        peaks: [0.; 2],
        tracks: vec![],
        modulation: vec![],
        passive_connections: vec![],
    };
    assert!(!report.draining(0, 0));
    assert!(report.draining(0, 1));
    report.editor_events = 1;
    assert!(!report.draining(0, 1));
    // A press and release were published between successive reports.
    assert!(report.draining(2, 1));
    report.live_events = 2;
    report.active = true;
    assert!(report.draining(2, 1));
    report.active = false;
    assert!(!report.draining(2, 1));
}

struct Plan {
    control: performance::Control,
    playback: Playback,
    reports: Input<Report>,
    editor_events: Option<Arc<AtomicU64>>,
}

/// The device swaps plans only before a block. Crossfade hot edits and seeks
/// from the previous rendered frame without retaining or dropping the old graph.
struct Device {
    performance: performance::Receiver,
    route: (usize, Option<usize>),
    realtime_export: realtime_export::Callback,
    plans: Output<Option<Plan>>,
    separation: Output<Option<media::separation::Audition>>,
    live: live::Voices,
    buffer: [Stereo; BLOCK],
    last: Stereo,
    from: Stereo,
    fade: f32,
    peaks: Stereo,
}

impl Device {
    fn adopt_plan(&mut self) -> bool {
        // Only this reader clears the update flag. Signal the old producer
        // before returning its slot, without dropping the graph or joining.
        if !self.plans.updated() {
            return false;
        }
        if let Some(old) = self.plans.output_buffer() {
            old.playback.media_stream.retire();
            old.playback.graph.retire_levels();
        }
        self.plans.update()
    }

    fn write<T: SizedSample + FromSample<f32>>(
        &mut self,
        out: &mut [T],
        channels: usize,
        rate: f64,
    ) {
        for block in out.chunks_mut(BLOCK * channels) {
            let monitor_changed = self.realtime_export.update(&mut self.live);
            if !monitor_changed
                && self
                    .realtime_export
                    .write(block, channels, rate, self.route, &mut self.live)
            {
                self.last = [0.; 2];
                self.fade = 0.;
                continue;
            }
            let count = block.len() / channels;
            let release = (-6. * count as f32 / rate as f32).exp();
            self.peaks = self.peaks.map(|x| x * release);
            let changed = self.adopt_plan();
            let Some(Plan {
                control,
                playback,
                reports,
                editor_events,
            }) = self.plans.output_buffer_mut()
            else {
                block.fill(T::EQUILIBRIUM);
                continue;
            };
            if changed {
                self.from = self.last;
                self.fade = if self.last == [0.; 2] { 0. } else { 1. };
            }
            self.performance.begin(
                control,
                playback,
                &mut self.live,
                changed || monitor_changed,
                rate,
            );
            if let Some(issued) = editor_events {
                playback.drain.observe(
                    issued.load(Ordering::Acquire),
                    rate as usize,
                    playback.latency,
                    playback.host_tail,
                );
            }
            let priming = if playback.playing {
                playback.priming.min(count)
            } else {
                0
            };
            playback.mix(rate, &mut self.buffer[..count], Some(&mut self.live));
            media::separation::mix(
                &mut self.separation,
                &mut self.buffer[..count],
                rate,
                playback.playing,
            );
            for (frame, &new) in block.chunks_exact_mut(channels).zip(&self.buffer) {
                self.fade = (self.fade - 1. / (rate as f32 * 0.004)).max(0.);
                for (i, sample) in new.into_iter().enumerate() {
                    self.last[i] = self.from[i] * self.fade + sample * (1. - self.fade);
                    self.peaks[i] = self.peaks[i].max(self.last[i].abs());
                }
                frame.fill(T::EQUILIBRIUM);
                channels::write_frame(frame, self.route, self.last);
            }
            playback.graph.outputs.write(block, channels, priming);
            let report = reports.input_buffer_mut();
            self.performance.acknowledge(control, report);
            report.frame = playback.frame;
            report.wraps = playback.wraps;
            report.playing = playback.playing;
            report.live_events = self.live.received;
            report.editor_events = playback.drain.editor_events;
            report.active = playback.playing || playback.drain.remaining > 0 || self.live.active();
            report.peaks = if report.active { self.peaks } else { [0.; 2] };
            report.tracks.copy_from_slice(playback.graph.peaks());
            report
                .modulation
                .copy_from_slice(playback.graph.modulation());
            playback.graph.publish_levels(report.active);
            reports.publish();
        }
    }
}

pub struct Audio {
    performance: performance::Sender,
    skip_chase: bool,
    _stream: Option<cpal::Stream>,
    pub(crate) realtime_export: realtime_export::Port,
    plans: Input<Option<Plan>>,
    pub(crate) separation: Input<Option<media::separation::Audition>>,
    reports: Option<Output<Report>>,
    media_monitor: media::Monitor,
    pub(crate) track_meters: Option<graph::TrackMeters>,
    levels: graph::LevelMeters,
    editor_events: Option<Arc<AtomicU64>>,
    wraps: u64,
    pub(crate) live: live::Input,
    stats: Arc<devices::Stats>,
    info: Option<StreamInfo>,
    active_bus_outputs: Vec<BusOutput>,
    pub(crate) monitor: Input<Option<capture::Monitor>>,
    rate: f64,
}

impl Audio {
    fn pair(rate: f64) -> (Self, Device) {
        let (port, callback) = realtime_export::pair();
        let (plans, receiver) = TripleBuffer::default().split();
        let (monitor, subscriber) = TripleBuffer::default().split();
        let (separation, review) = TripleBuffer::default().split();
        let (live, voices) = live::queue(rate, subscriber);
        let (performance, commands) = performance::pair();
        let audio = Self {
            performance,
            skip_chase: false,
            _stream: None,
            realtime_export: port,
            plans,
            separation,
            reports: None,
            media_monitor: media::Monitor::default(),
            track_meters: None,
            levels: graph::LevelMeters::default(),
            editor_events: None,
            wraps: 0,
            live,
            stats: Arc::default(),
            info: None,
            active_bus_outputs: Vec::new(),
            monitor,
            rate,
        };
        let device = Device {
            performance: commands,
            route: (0, Some(1)),
            realtime_export: callback,
            plans: receiver,
            separation: review,
            live: voices,
            buffer: [[0.; 2]; BLOCK],
            last: [0.; 2],
            from: [0.; 2],
            fade: 0.,
            peaks: [0.; 2],
        };
        (audio, device)
    }

    #[cfg(test)]
    pub(crate) fn input_only() -> Self {
        // Leave the event queue unconsumed. No device, callback or rendering.
        Self::pair(48000.).0
    }

    #[cfg(test)]
    pub fn without_device(rate: f64) -> (Self, impl FnMut()) {
        let (audio, mut device) = Self::pair(rate);
        (audio, move || device.write(&mut [0f32; 2], 2, rate))
    }

    pub(crate) fn sample_rate(&self) -> u32 {
        self.rate as u32
    }

    pub(crate) fn stream_info(&self) -> Option<StreamInfo> {
        let mut info = self.info.clone()?;
        self.stats.update(&mut info);
        Some(info)
    }

    pub(crate) fn report_output(&self, status: &mut DeviceStatus) {
        status.output = self.stream_info();
        status
            .active_bus_outputs
            .clone_from(&self.active_bus_outputs);
    }

    /// The command reply precedes the next device poll. Only the published
    /// plan knows which of the configured sends the current mix admitted.
    pub(crate) fn report_published_plan(&mut self, state: &mut Status, warning: Option<String>) {
        state.audio_error = warning;
        self.report_output(&mut state.devices);
        self.levels.collect_retired(&mut state.levels);
    }

    fn open<T: SizedSample + FromSample<f32>>(
        device: cpal::Device,
        mut info: StreamInfo,
    ) -> Result<Self, String> {
        let config = devices::config(&info);
        let rate = config.sample_rate as f64;
        let channels = config.channels as usize;
        let (mut audio, mut renderer) = Self::pair(rate);
        renderer.route = channels::Layout::new(info.channels, &info.route)?.offsets;
        let stats = audio.stats.clone();
        let errors = stats.clone();
        let stream = device
            .build_output_stream(
                config,
                move |out: &mut [T], _callback| {
                    #[cfg(not(target_os = "macos"))]
                    if !out.len().is_multiple_of(channels) || stats.failed.load(Ordering::Relaxed) {
                        stats.failed.store(true, Ordering::Relaxed);
                        out.fill(T::EQUILIBRIUM);
                        return;
                    }
                    #[cfg(target_os = "windows")]
                    {
                        let stamp = _callback.timestamp();
                        stats.timing(stamp.callback, stamp.playback);
                    }
                    #[cfg(target_os = "macos")]
                    {
                        if !stats.accepts_buffer(out.len(), channels) {
                            out.fill(T::EQUILIBRIUM);
                            return;
                        }
                        stats.timing(devices::coreaudio::now(), _callback.timestamp().callback);
                    }
                    stats
                        .frames
                        .store((out.len() / channels) as u32, Ordering::Relaxed);
                    renderer.write(out, channels, rate)
                },
                move |e| errors.error(e),
                None,
            )
            .map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        devices::coreaudio::verify_opened(devices::Direction::Output, &device, &info)?;
        info.buffer_frames = devices::buffer_frames(&stream);
        #[cfg(not(target_os = "macos"))]
        devices::Direction::Output.recheck(&device, &info)?;
        audio.info = Some(info);
        stream.play().map_err(|e| e.to_string())?;
        audio._stream = Some(stream);
        Ok(audio)
    }

    #[cfg(test)]
    pub fn update(&mut self, p: &Project, state: &Status) -> Result<(), String> {
        self.update_hosted(
            p,
            state,
            &Default::default(),
            &mut media::Pool::default(),
            None,
        )
        .map(|_| ())
    }

    pub(crate) fn update_hosted(
        &mut self,
        p: &Project,
        state: &Status,
        hosts: &crate::plugins::host::Hosts,
        pool: &mut media::Pool,
        ara: Option<&crate::plugins::host::ara::Worker>,
    ) -> Result<Option<String>, String> {
        let plan = hosts.prepare(p, self.sample_rate())?;
        let project = plan.as_ref().map_or(p, |plan| &plan.project);
        let routing = project.routing().map_err(|(_, message)| message)?;
        let mut playback = Playback::compiled(
            project,
            state,
            self.rate,
            routing,
            None,
            media::Input::Preview(pool),
            plan.as_ref(),
            ara,
            self.info.as_ref(),
            self.skip_chase,
        )?;
        self.skip_chase = false;
        let control = self
            .performance
            .bind(p, plan.as_ref().is_some_and(|p| !p.endpoints.is_empty()));
        // Scope the notification and its acknowledgement to this published
        // plan. An old worker cannot keep a replacement graph awake.
        self.editor_events = (playback.graph.has_ara()
            || plan
                .as_ref()
                .is_some_and(|plan| plan.endpoints.values().any(|e| e.instrument)))
        .then(|| Arc::new(AtomicU64::new(0)));
        if let Some(plan) = plan {
            playback.host_tail = plan.tail_frames.min(30 * self.sample_rate() as usize);
            playback.graph.attach(plan, state, self.rate);
        }
        let warning = playback.media_warning.take();
        self.track_meters = Some(playback.graph.track_meters(p));
        playback
            .graph
            .attach_levels(&mut self.levels, p, self.rate as u32);
        self.media_monitor = playback.media_stream.monitor();
        self.live.reconcile(p);
        // Republish from the same playhead and pass, even when inputs are
        // many short loops apart or a gain change replaces the plan.
        playback.wraps = self.wraps;
        let (reports, reader) = triple_buffer(&Report {
            frame: playback.frame,
            wraps: playback.wraps,
            playing: playback.playing,
            active: playback.playing,
            transport: 0,
            cuts: 0,
            live_events: 0,
            editor_events: 0,
            peaks: [0.; 2],
            tracks: vec![[0.; 2]; p.tracks.len()],
            modulation: playback.graph.modulation().to_vec(),
            passive_connections: playback.graph.passive_connections().to_vec(),
        });
        self.reports = Some(reader);
        self.active_bus_outputs = playback.graph.outputs.report(&state.devices.settings);
        self.realtime_export.invalidate();
        self.plans.write(Some(Plan {
            control,
            playback,
            reports,
            editor_events: self.editor_events.clone(),
        }));
        // Publication can also supersede a plan the device never adopted.
        // The returned slot is exclusively ours again.
        if let Some(old) = self.plans.input_buffer_mut() {
            old.playback.media_stream.retire();
            old.playback.graph.retire_levels();
        }
        Ok(warning)
    }

    pub(crate) fn wake_editor(&self) {
        if let Some(issued) = &self.editor_events {
            issued.fetch_add(1, Ordering::Release);
        }
    }

    pub(crate) fn draining(&mut self) -> bool {
        let editor_events = self
            .editor_events
            .as_ref()
            .map_or(0, |v| v.load(Ordering::Relaxed));
        self.reports.as_mut().is_some_and(|reader| {
            let report = reader.read();
            self.performance.pending(report) || report.draining(self.live.published, editor_events)
        })
    }

    pub fn refresh(&mut self, status: &mut Status, project: &Project) -> u64 {
        let Some(reader) = &mut self.reports else {
            return self.wraps;
        };
        let report = reader.read();
        // Opening a live stream at rest must not round a seek to a device frame.
        if let Some(transition) = self.performance.acknowledge(report) {
            if transition || status.playing || report.playing {
                status.beat = project
                    .beat_at_frame(report.frame, self.rate)
                    .min(project.beats());
            }
            status.playing = report.playing;
        }
        if let Some(error) = self.media_monitor.error() {
            status.audio_error = Some(error);
        }
        status.peaks = report.peaks;
        status.track_peaks.clear();
        status.modulation.clear();
        if report.active {
            status.track_peaks.extend_from_slice(&report.tracks);
            status.modulation.extend_from_slice(&report.modulation);
            modulation::refresh(project, status, &report.passive_connections);
        }
        self.levels
            .refresh(&mut status.levels, project, report.active);
        self.wraps = report.wraps;
        self.wraps
    }

    pub fn at_end(&self, project: &Project, beat: f64) -> bool {
        // A rounded end frame can map back to a time just short of the project duration.
        project.frame_at(beat, self.rate) >= project.frame_at(project.beats(), self.rate)
    }

    pub fn failed(&self) -> bool {
        self.stats.failed.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        crate::format::parse("velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\npattern p 1\nnote 1:1 A4 1\nnote 1:2 B4 2\nend\ntrack t \"T\"\nsound square\npan -1\nclip c 1:1 p\nend\nfinish").unwrap()
    }

    #[test]
    fn regional_loop_enters_sustained_note_and_repeats_the_same_samples() {
        let state = Status {
            playing: true,
            looping: true,
            loop_start: 1.5,
            loop_end: 1.75,
            ..Default::default()
        };
        let mut plan = Playback::project(&project(), &state, 1000.).unwrap();
        assert_eq!(plan.frame, 750);
        assert_eq!(plan.graph.voice_count(), 1);
        let first: Vec<_> = (0..125).map(|_| plan.step(1000.)).collect();
        assert!(first.iter().any(|s| s[0] != 0.));
        assert_eq!(plan.frame, 750);
        for frame in first {
            assert_eq!(frame, plan.step(1000.));
        }
        assert!(plan.playing);
    }

    #[test]
    fn click_marks_beats_without_metering_muted_tracks() {
        let mut p = project();
        p.tracks[0].mute = true;
        let state = Status {
            playing: true,
            metronome: true,
            ..Default::default()
        };
        let mut plan = Playback::project(&p, &state, 48000.).unwrap();
        let samples: Vec<_> = (0..26000).map(|_| plan.step(48000.)[0].abs()).collect();
        let peak = |i| samples[i..i + 1440].iter().copied().fold(0., f32::max);
        assert!(peak(0) > peak(24000));
        assert!(peak(24000) > 0.08);
        assert!(samples[1440..24000].iter().all(|v| *v == 0.));
    }

    #[test]
    fn master_gain_changes_output_after_track_meter() {
        let (mut audio, mut step) = Audio::without_device(48000.);
        let project = project();
        let mut state = Status {
            playing: true,
            master_gain: -6.,
            beat: 0.5,
            ..Default::default()
        };
        audio.update(&project, &state).unwrap();
        step();
        audio.refresh(&mut state, &project);
        assert_eq!(state.track_peaks.len(), 1);
        assert!(state.track_peaks[0][0] > 0.);
        assert!((state.peaks[0] / state.track_peaks[0][0] - 0.501187).abs() < 0.0001);
        assert_eq!(state.peaks[1], 0.);
        state.playing = false;
        audio.update(&project, &state).unwrap();
        step();
        audio.refresh(&mut state, &project);
        assert_eq!(state.peaks, [0.; 2]);
        assert!(state.track_peaks.is_empty());
    }

    #[test]
    fn hot_reload_uses_latest_snapshot_and_ignores_stale_reports() {
        let (mut audio, mut device) = Audio::pair(1000.);
        let p = project();
        let mut state = Status {
            playing: true,
            ..Default::default()
        };
        for beat in [0.2, 0.4] {
            state.beat = beat;
            audio.update(&p, &state).unwrap();
        }
        assert!(device.adopt_plan());
        assert!(!device.adopt_plan());
        let old = device.plans.output_buffer_mut().as_mut().unwrap();
        assert_eq!(old.playback.frame, 200);
        state.beat = 0.6;
        audio.update(&p, &state).unwrap();
        old.reports.input_buffer_mut().playing = false;
        old.reports.publish();
        audio.refresh(&mut state, &p);
        assert!(state.playing);
        assert_eq!(state.beat, 0.6);
        assert!(device.adopt_plan());
        assert_eq!(
            device
                .plans
                .output_buffer()
                .as_ref()
                .unwrap()
                .playback
                .frame,
            300
        );
    }

    #[test]
    fn seek_into_note_and_loop_across_end() {
        let mut source = project();
        source.tracks[0].clips[0].notes[1].length = 3.;
        let mut p = Playback::project(
            &source,
            &Status {
                beat: 3.9,
                playing: true,
                looping: true,
                ..Default::default()
            },
            1000.,
        )
        .unwrap();
        assert_eq!(p.graph.voice_count(), 1);
        let [l, r] = p.step(1000.);
        assert!(l.abs() > 0.01 && r == 0.);
        for _ in 1..50 {
            p.step(1000.);
        }
        assert_eq!(p.frame, 0);

        assert_eq!(p.step(1000.), [0., 0.]);
        assert_ne!(p.step(1000.), [0., 0.]);
    }

    #[test]
    fn pause_and_end_do_not_advance() {
        let mut source = project();
        source.meter = (2, 4);
        let mut p = Playback::project(
            &source,
            &Status {
                beat: 1.,
                ..Default::default()
            },
            48000.,
        )
        .unwrap();
        p.step(48000.);
        assert_eq!(p.frame, 24000);
        p.playing = true;
        for _ in 0..24001 {
            p.step(48000.);
        }
        assert!(!p.playing);
        assert_eq!(p.frame, 48000);
    }

    #[test]
    fn chords_are_bounded_and_silence_gap_is_preserved() {
        let mut source = project();
        let notes = &mut source.tracks[0].clips[0].notes;
        let mut first = notes[0].clone();
        first.length = 0.2;
        *notes = vec![first.clone(); 90];
        first.start = 0.4;
        notes.push(first);
        let mut p = Playback::project(
            &source,
            &Status {
                playing: true,
                ..Default::default()
            },
            1000.,
        )
        .unwrap();
        assert_eq!(p.graph.voice_count(), 64);
        for _ in 0..100 {
            assert!(p.step(1000.)[0].abs() <= 1.);
        }
        for _ in 0..100 {
            assert_eq!(p.step(1000.), [0.; 2]);
        }
        p.step(1000.);
        assert_ne!(p.step(1000.), [0.; 2]);
    }
}
