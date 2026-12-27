//! Optional instrument preview. All transport positions at the API boundary are seconds.
use crate::{i18n::tr, model::Sound};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

const MAX_VOICES: usize = 64;

fn frame_at(seconds: f64, rate: f64) -> u64 {
    (seconds * rate).round() as u64
}

pub struct Tone {
    pub start: f64,
    pub end: f64,
    pub midi: u8,
    pub velocity: u8,
    pub gain_db: f32,
    pub pan: f32,
    pub sound: Sound,
}

struct Note {
    start: u64,
    end: u64,
    cycles_per_frame: f64,
    gains: [f32; 2],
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

// Nonoverlapping notes on each voice. A seek uses binary search off the audio thread.
#[derive(Default)]
struct Voice {
    notes: Vec<Note>,
    next: usize,
}

#[derive(Default)]
struct Playback {
    voices: Vec<Voice>,
    frame: u64,
    length: u64,
    playing: bool,
    looping: bool,
}

impl Playback {
    fn prepare(
        mut tones: Vec<Tone>,
        rate: f64,
        length: f64,
        position: f64,
        playing: bool,
        looping: bool,
    ) -> Self {
        let length = frame_at(length, rate);
        let frame = frame_at(position, rate).min(length);
        let mut voices: Vec<Voice> = Vec::new();
        tones.sort_by(|a, b| a.start.total_cmp(&b.start));
        for t in tones {
            let start = frame_at(t.start, rate);
            let end = frame_at(t.end, rate).min(length);
            if end <= start || t.velocity == 0 {
                continue;
            }
            let i = voices
                .iter()
                .position(|v| v.notes.last().is_none_or(|n| n.end <= start))
                .unwrap_or(voices.len());
            if i == MAX_VOICES {
                continue;
            }
            if i == voices.len() {
                voices.push(Voice::default());
            }
            let gain = 0.18 * (t.velocity as f32 / 127.) * 10f32.powf(t.gain_db / 20.);
            let (right, left) =
                ((t.pan.clamp(-1., 1.) + 1.) * std::f32::consts::FRAC_PI_4).sin_cos();
            voices[i].notes.push(Note {
                start,
                end,
                cycles_per_frame: 440. * 2f64.powf((t.midi as f64 - 69.) / 12.) / rate,
                gains: [gain * left, gain * right],
                sound: t.sound,
            });
        }
        for v in &mut voices {
            v.next = v.notes.partition_point(|n| n.end <= frame);
        }
        Self {
            voices,
            length,
            frame,
            playing: playing && frame < length,
            looping,
        }
    }

    fn step(&mut self, rate: f64) -> [f32; 2] {
        let mut mix = [0.; 2];
        if !self.playing {
            return mix;
        }
        for v in &mut self.voices {
            let Some(n) = v.notes.get(v.next) else {
                continue;
            };
            if n.start <= self.frame {
                let x = n.sample(self.frame, rate);
                mix[0] += x * n.gains[0];
                mix[1] += x * n.gains[1];
                if self.frame + 1 == n.end {
                    v.next += 1;
                }
            }
        }
        self.frame += 1;
        if self.frame == self.length {
            if self.looping {
                self.frame = 0;
                for v in &mut self.voices {
                    v.next = 0;
                }
            } else {
                self.playing = false;
            }
        }
        mix.map(|x| x.clamp(-1., 1.))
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
}

#[derive(Default)]
struct Shared {
    mailbox: Mutex<Mailbox>,
    failed: AtomicBool,
}

impl Shared {
    fn publish(&self, mut plan: Playback, rate: f64) {
        let mut m = self.mailbox.lock().unwrap();
        m.position = plan.frame as f64 / rate;
        m.playing = plan.playing;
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

    fn report(&self, playback: &Playback, rate: f64) {
        if let Ok(mut m) = self.mailbox.try_lock()
            && !m.pending
        {
            m.position = playback.frame as f64 / rate;
            m.playing = playback.playing;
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
        let mut playback = Playback::default();
        let step = move || {
            feed.take_update(&mut playback);
            playback.step(rate);
            feed.report(&playback, rate);
        };
        (audio, step)
    }

    pub fn new() -> Result<Self, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| tr("未找到音频输出设备", "No audio output device found").to_string())?;
        let config = device.default_output_config().map_err(|e| e.to_string())?;
        if config.channels() == 0 || config.sample_rate() == 0 {
            return Err(tr("音频设备配置无效", "Invalid audio device configuration").into());
        }
        match config.sample_format() {
            SampleFormat::F32 => Self::open::<f32>(device, config.into()),
            SampleFormat::F64 => Self::open::<f64>(device, config.into()),
            SampleFormat::I16 => Self::open::<i16>(device, config.into()),
            SampleFormat::I24 => Self::open::<cpal::I24>(device, config.into()),
            SampleFormat::I32 => Self::open::<i32>(device, config.into()),
            SampleFormat::U16 => Self::open::<u16>(device, config.into()),
            other => Err(format!(
                "{} {other:?}",
                tr("不支持的音频采样格式", "Unsupported audio sample format")
            )),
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
        let mut playback = Playback::default();
        let mut last = [0.; 2];
        let mut from = last;
        let mut fade = 0f32;
        let stream = device
            .build_output_stream(
                config,
                move |out: &mut [T], _| {
                    if feed.take_update(&mut playback) {
                        from = last;
                        fade = 1.;
                    }
                    for frame in out.chunks_exact_mut(channels) {
                        let new = playback.step(rate);
                        // Smooth abrupt changes (seeks, pauses and hot reloads) over 4 ms.
                        fade = (fade - 1. / (rate as f32 * 0.004)).max(0.);
                        for i in 0..2 {
                            last[i] = from[i] * fade + new[i] * (1. - fade);
                        }
                        if channels == 1 {
                            frame[0] = T::from_sample((last[0] + last[1]) * 0.5);
                        } else {
                            frame[0] = T::from_sample(last[0]);
                            frame[1] = T::from_sample(last[1]);
                            frame[2..].fill(T::EQUILIBRIUM);
                        }
                    }
                    feed.report(&playback, rate);
                },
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

    pub fn update(
        &self,
        tones: Vec<Tone>,
        length: f64,
        position: f64,
        playing: bool,
        looping: bool,
    ) {
        let plan = Playback::prepare(tones, self.rate, length, position, playing, looping);
        self.shared.publish(plan, self.rate);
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

    fn tone(start: f64, end: f64) -> Tone {
        Tone {
            start,
            end,
            midi: 69,
            velocity: 100,
            gain_db: 0.,
            pan: -1.,
            sound: Sound::Square,
        }
    }

    #[test]
    fn hot_reload_uses_latest_snapshot_and_skips_busy_mailbox() {
        let feed = Shared::default();
        let mut current = Playback::default();
        let plan = |pos| Playback::prepare(vec![tone(0., 1.)], 1000., 1., pos, true, true);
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
        let mut p = Playback::prepare(
            vec![tone(0.3, 0.4), tone(0., 0.1)],
            1000.,
            0.4,
            0.35,
            true,
            true,
        );
        assert_eq!(p.voices.len(), 1);
        let [l, r] = p.step(1000.);
        assert!(l.abs() > 0.01 && r == 0.);
        for _ in 1..50 {
            p.step(1000.);
        }
        assert_eq!(p.frame, 0);
        assert_eq!(p.voices[0].next, 0);
        assert_eq!(p.step(1000.), [0., 0.]);
        assert_ne!(p.step(1000.), [0., 0.]);
    }

    #[test]
    fn pause_and_end_do_not_advance() {
        let mut p = Playback::prepare(vec![], 48000., 1., 0.5, false, false);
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
        let notes = (0..90)
            .map(|_| tone(0., 0.1))
            .chain([tone(0.2, 0.3)])
            .collect();
        let mut p = Playback::prepare(notes, 1000., 1., 0., true, false);
        assert_eq!(p.voices.len(), 64);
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
