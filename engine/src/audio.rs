//! The device preview and offline renderer share one sample mixer.
mod graph;
#[cfg(test)]
mod graph_tests;
mod wav;
use graph::{BLOCK, Graph, Stereo};
pub(crate) use wav::{Export, start_export};

use crate::model::{Project, Sound, Status};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

const MAX_VOICES: usize = 64;

pub fn validate_routing(project: &Project) -> Result<(), (usize, String)> {
    project.routing().map(|_| ())
}

fn frame_at(seconds: f64, rate: f64) -> u64 {
    (seconds * rate).round() as u64
}

struct Note {
    start: u64,
    end: u64,
    cycles_per_frame: f64,
    gain: f32,
    sound: Sound,
}

impl Note {
    fn sample(&self, frame: u64, rate: f64) -> f32 {
        let age = frame - self.start;
        let phase = (age as f64 * self.cycles_per_frame).fract() as f32;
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
    frames_per_beat: f64,
    beats_per_bar: u32,
}

impl Click {
    fn sample(&self, frame: u64, rate: f64) -> f32 {
        // Always derive beat boundaries from absolute time to avoid rounding drift.
        let beat = ((frame as f64 + 0.5) / self.frames_per_beat).floor();
        let age = (frame as f64 - (beat * self.frames_per_beat).round()) / rate;
        if !(0.0..0.03).contains(&age) {
            return 0.;
        }
        let downbeat = (beat as u64).is_multiple_of(self.beats_per_bar as u64);
        let (frequency, level) = if downbeat {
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
    frame: u64,
    length: u64,
    playing: bool,
    looping: bool,
    loop_start: u64,
    loop_end: u64,
}

impl Playback {
    fn project(p: &Project, state: &Status, rate: f64) -> Result<Self, String> {
        let unit = p.seconds_per_beat();
        let length = frame_at(p.beats() * unit, rate).max(1);
        let mut frame = frame_at(state.beat * unit, rate).min(length);
        let mut loop_start = 0;
        let mut loop_end = length;
        if state.looping && (state.loop_start > 0. || state.loop_end > 0.) {
            if state.loop_end > 0. {
                loop_end = frame_at(state.loop_end * unit, rate).clamp(1, length);
            }
            loop_start = frame_at(state.loop_start * unit, rate).min(loop_end - 1);
            if state.playing && !(loop_start..loop_end).contains(&frame) {
                frame = loop_start;
            }
        }
        let graph = Graph::compile(p, state, rate, frame, loop_start)?;
        Ok(Self {
            graph,
            frame,
            length,
            playing: state.playing && frame < length,
            looping: state.looping,
            loop_start,
            loop_end,
        })
    }

    /// Split on exact sample boundaries even if a single block crosses a loop
    /// more than once. No audio-device assumptions enter the graph scheduler.
    fn render(&mut self, rate: f64, mut out: &mut [Stereo]) {
        self.graph.begin_block(out.len(), rate);
        while self.playing && !out.is_empty() {
            let frames = (self.loop_end - self.frame).min(BLOCK as u64) as usize;
            let (part, rest) = out.split_at_mut(frames.min(out.len()));
            self.graph.render(self.frame, rate, part);
            self.frame += part.len() as u64;
            if self.frame == self.loop_end {
                if self.looping {
                    self.frame = self.loop_start;
                    self.graph.rewind();
                } else {
                    self.playing = false;
                }
            }
            out = rest;
        }
        out.fill([0.; 2]);
    }

    #[cfg(test)]
    fn step(&mut self, rate: f64) -> Stereo {
        let mut sample = [[0.; 2]];
        self.render(rate, &mut sample);
        sample[0]
    }
}

// One replaceable slot, not a queue. The callback swaps out its old score so
// that the next UI update (or shutdown) frees it outside the audio callback.
#[derive(Default)]
struct Mailbox {
    slot: Playback,
    pending: bool,
    position: f64,
    playing: bool,
    peaks: [f32; 2],
    tracks: Vec<Stereo>,
}

#[derive(Default)]
struct Shared {
    mailbox: Mutex<Mailbox>,
    failed: AtomicBool,
}

impl Shared {
    fn publish(&self, mut plan: Playback, rate: f64) {
        let tracks = vec![[0.; 2]; plan.graph.peaks().len()];
        let mut m = self.mailbox.lock().unwrap();
        m.tracks = tracks;
        m.position = plan.frame as f64 / rate;
        m.playing = plan.playing;
        if !m.playing {
            m.peaks = [0.; 2];
        }
        std::mem::swap(&mut m.slot, &mut plan);
        m.pending = true;
    }

    fn take_update(&self, playback: &mut Playback) -> bool {
        if let Ok(mut m) = self.mailbox.try_lock()
            && m.pending
        {
            std::mem::swap(playback, &mut m.slot);
            m.pending = false;
            return true;
        }
        false
    }

    fn report(&self, playback: &Playback, rate: f64, peaks: [f32; 2]) {
        if let Ok(mut m) = self.mailbox.try_lock()
            && !m.pending
        {
            m.position = playback.frame as f64 / rate;
            m.playing = playback.playing;
            m.peaks = if playback.playing { peaks } else { [0.; 2] };
            m.tracks.copy_from_slice(playback.graph.peaks());
        }
    }
}

/// The device swaps plans only before a block. Crossfade hot edits and seeks
/// from the previous rendered frame without retaining or dropping the old graph.
struct Device {
    plan: Playback,
    buffer: [Stereo; BLOCK],
    last: Stereo,
    from: Stereo,
    fade: f32,
    peaks: Stereo,
}

impl Device {
    fn new() -> Self {
        Self {
            plan: Playback::default(),
            buffer: [[0.; 2]; BLOCK],
            last: [0.; 2],
            from: [0.; 2],
            fade: 0.,
            peaks: [0.; 2],
        }
    }

    fn write<T: SizedSample + FromSample<f32>>(
        &mut self,
        feed: &Shared,
        out: &mut [T],
        channels: usize,
        rate: f64,
    ) {
        for block in out.chunks_mut(BLOCK * channels) {
            let count = block.len() / channels;
            let release = (-6. * count as f32 / rate as f32).exp();
            self.peaks = self.peaks.map(|x| x * release);
            if feed.take_update(&mut self.plan) {
                self.from = self.last;
                self.fade = if self.last == [0.; 2] { 0. } else { 1. };
            }
            self.plan.render(rate, &mut self.buffer[..count]);
            for (frame, &new) in block.chunks_exact_mut(channels).zip(&self.buffer) {
                self.fade = (self.fade - 1. / (rate as f32 * 0.004)).max(0.);
                for (i, sample) in new.into_iter().enumerate() {
                    self.last[i] = self.from[i] * self.fade + sample * (1. - self.fade);
                    self.peaks[i] = self.peaks[i].max(self.last[i].abs());
                }
                if channels == 1 {
                    frame[0] = T::from_sample((self.last[0] + self.last[1]) * 0.5);
                } else {
                    frame[0] = T::from_sample(self.last[0]);
                    frame[1] = T::from_sample(self.last[1]);
                    frame[2..].fill(T::EQUILIBRIUM);
                }
            }
            feed.report(&self.plan, rate, self.peaks);
        }
    }
}

pub struct Audio {
    _stream: Option<cpal::Stream>,
    shared: Arc<Shared>,
    rate: f64,
}

impl Audio {
    #[cfg(test)]
    pub fn without_device(rate: f64) -> (Self, impl FnMut()) {
        let audio = Self {
            _stream: None,
            shared: Arc::default(),
            rate,
        };
        let feed = audio.shared.clone();
        let mut device = Device::new();
        let step = move || device.write(&feed, &mut [0f32; 2], 2, rate);
        (audio, step)
    }

    pub fn new() -> Result<Self, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| "No audio output device found".to_string())?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        if config.channels() == 0 || config.sample_rate() == 0 {
            return Err("Invalid audio device configuration".into());
        }
        match config.sample_format() {
            SampleFormat::F32 => Self::open::<f32>(device, config.into()),
            SampleFormat::F64 => Self::open::<f64>(device, config.into()),
            SampleFormat::I16 => Self::open::<i16>(device, config.into()),
            SampleFormat::I24 => Self::open::<cpal::I24>(device, config.into()),
            SampleFormat::I32 => Self::open::<i32>(device, config.into()),
            SampleFormat::U16 => Self::open::<u16>(device, config.into()),
            other => Err(format!("Unsupported audio sample format {other:?}")),
        }
    }

    fn open<T: SizedSample + FromSample<f32>>(
        device: cpal::Device,
        config: cpal::StreamConfig,
    ) -> Result<Self, String> {
        let rate = config.sample_rate as f64;
        let channels = config.channels as usize;
        let shared = Arc::new(Shared::default());
        let feed = shared.clone();
        let error = shared.clone();
        let mut renderer = Device::new();
        let stream = device
            .build_output_stream(
                config,
                move |out: &mut [T], _| renderer.write(&feed, out, channels, rate),
                move |e| {
                    if !matches!(
                        e.kind(),
                        cpal::ErrorKind::Xrun | cpal::ErrorKind::RealtimeDenied
                    ) {
                        error.failed.store(true, Ordering::Relaxed);
                    }
                },
                None,
            )
            .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            _stream: Some(stream),
            shared,
            rate,
        })
    }

    pub fn update(&self, p: &Project, state: &Status) -> Result<(), String> {
        let plan = Playback::project(p, state, self.rate)?;
        self.shared.publish(plan, self.rate);
        Ok(())
    }

    pub fn meters(&self, status: &mut Status) {
        let mailbox = self.shared.mailbox.lock().unwrap();
        status.peaks = mailbox.peaks;
        status.track_peaks.clear();
        if mailbox.playing {
            status.track_peaks.extend_from_slice(&mailbox.tracks);
        }
    }

    pub fn at_end(&self, position: f64, length: f64) -> bool {
        // A rounded end frame can map back to a time just short of the project duration.
        frame_at(position, self.rate) >= frame_at(length, self.rate)
    }

    pub fn position(&self) -> f64 {
        self.shared.mailbox.lock().unwrap().position
    }
    pub fn playing(&self) -> bool {
        self.shared.mailbox.lock().unwrap().playing
    }
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Relaxed)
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
        let (audio, mut step) = Audio::without_device(48000.);
        let project = project();
        let mut state = Status {
            playing: true,
            master_gain: -6.,
            beat: 0.5,
            ..Default::default()
        };
        audio.update(&project, &state).unwrap();
        step();
        audio.meters(&mut state);
        assert_eq!(state.track_peaks.len(), 1);
        assert!(state.track_peaks[0][0] > 0.);
        assert!((state.peaks[0] / state.track_peaks[0][0] - 0.501187).abs() < 0.0001);
        assert_eq!(state.peaks[1], 0.);
        state.playing = false;
        audio.update(&project, &state).unwrap();
        step();
        audio.meters(&mut state);
        assert_eq!(state.peaks, [0.; 2]);
        assert!(state.track_peaks.is_empty());
    }

    #[test]
    fn hot_reload_uses_latest_snapshot_and_skips_busy_mailbox() {
        let feed = Shared::default();
        let mut current = Playback::default();
        let plan = |pos| {
            Playback::project(
                &project(),
                &Status {
                    beat: pos * 2.,
                    playing: true,
                    looping: true,
                    ..Default::default()
                },
                1000.,
            )
            .unwrap()
        };
        feed.publish(plan(0.1), 1000.);
        feed.publish(plan(0.2), 1000.);
        let guard = feed.mailbox.lock().unwrap();
        assert!(!feed.take_update(&mut current));
        drop(guard);
        assert!(feed.take_update(&mut current));
        assert_eq!(current.frame, 200);
        assert!(!feed.take_update(&mut current));
        feed.publish(plan(0.3), 1000.);
        assert!(feed.take_update(&mut current));
        assert_eq!(current.frame, 300);
        assert_eq!(feed.mailbox.lock().unwrap().slot.frame, 200);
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
