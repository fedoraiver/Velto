//! Resolve track connections on the control thread, then compile a serial
//! schedule. Every node owns its state and destination indices remain stable
//! until the entire playback plan is replaced.
use super::{Click, MAX_VOICES, Note, Project, Status, frame_at, live};
use crate::model::Track;
use std::collections::BTreeMap;

pub(super) const BLOCK: usize = 128;
pub(super) type Stereo = [f32; 2];

#[derive(Default)]
struct Voice {
    notes: Vec<Note>,
    next: usize,
    loop_next: usize,
}

#[derive(Default)]
struct Instrument {
    voices: Vec<Voice>,
}

impl Instrument {
    fn push(&mut self, note: Note) {
        let i = self
            .voices
            .iter()
            .position(|v| v.notes.last().is_none_or(|n| n.end <= note.start))
            .unwrap_or(self.voices.len());
        if i == self.voices.len() {
            self.voices.push(Voice::default());
        }
        self.voices[i].notes.push(note);
    }

    fn render(&mut self, start: u64, rate: f64, out: &mut [Stereo]) -> bool {
        let end = start + out.len() as u64;
        let mut active = false;
        for voice in &mut self.voices {
            while let Some(note) = voice.notes.get(voice.next) {
                if note.start >= end {
                    break;
                }
                if !active {
                    out.fill([0.; 2]);
                    active = true;
                }
                let first = note.start.saturating_sub(start) as usize;
                let last = (note.end.min(end) - start) as usize;
                for (offset, frame) in out[first..last].iter_mut().enumerate() {
                    let value = note.sample(start + (first + offset) as u64, rate) * note.gain;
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
    instrument: Instrument,
    buffer: Box<[Stereo; BLOCK]>,
    active: bool,
    gain: Stereo,
    output: Option<usize>,
    track: usize,
}

impl Channel {
    fn new(track: usize, t: &Track, output: Option<usize>) -> Self {
        let linear = 10f32.powf(t.gain_db / 20.);
        // Unity at center preserves stereo signals routed through a bus.
        let gain = if t.pan == 0. {
            [linear; 2]
        } else {
            let (right, left) = ((t.pan + 1.) * std::f32::consts::FRAC_PI_4).sin_cos();
            let scale = linear * std::f32::consts::SQRT_2;
            [left.max(0.) * scale, right * scale]
        };
        Self {
            instrument: Instrument::default(),
            buffer: Box::new([[0.; 2]; BLOCK]),
            active: false,
            gain,
            output,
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

    fn mix_into(&self, out: &mut [Stereo], peak: &mut Stereo) {
        for (frame, input) in out.iter_mut().zip(self.buffer.iter()) {
            for i in 0..2 {
                // Long chains of boosted buses must remain finite, even
                // before an opposing channel or hard pan reaches the master.
                let sample = (input[i] * self.gain[i]).clamp(-1e30, 1e30);
                peak[i] = peak[i].max(sample.abs().min(1.));
                frame[i] += sample;
            }
        }
    }
}

#[derive(Default)]
struct Master {
    gain: f32,
    click: Option<Click>,
}

impl Master {
    fn render(&self, start: Option<u64>, rate: f64, out: &mut [Stereo]) {
        for (i, frame) in out.iter_mut().enumerate() {
            let click = self
                .click
                .as_ref()
                .zip(start)
                .map_or(0., |(c, frame)| c.sample(frame + i as u64, rate));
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
                    node.active = start.is_some_and(|start| {
                        node.instrument
                            .render(start, rate, &mut node.buffer[..out.len()])
                    });
                }
                Job::Live => {
                    if let Some(voices) = live.take() {
                        voices.render(rate, out.len(), &mut nodes.channels);
                    }
                }
                Job::Channel(i) => {
                    let (done, rest) = nodes.channels.split_at_mut(i + 1);
                    let node = &done[i];
                    if !node.active {
                        continue;
                    }
                    let dest = match node.output {
                        Some(target) => rest[target - i - 1].input(out.len()),
                        None => &mut *out,
                    };
                    node.mix_into(dest, &mut nodes.peaks[node.track]);
                }
                Job::Master => nodes.master.render(start, rate, out),
            }
        }
    }
}

#[derive(Default)]
struct Nodes {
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
    ) -> Result<Self, String> {
        let routing = p.routing().map_err(|(_, message)| message)?;
        let mut slots = vec![0usize; p.tracks.len()];
        let order: Vec<_> = routing
            .order
            .into_iter()
            .filter(|&i| routing.channels[i])
            .collect();
        for (slot, &index) in order.iter().enumerate() {
            slots[index] = slot;
        }
        let mut channels: Vec<_> = order
            .iter()
            .map(|&i| Channel::new(i, &p.tracks[i], routing.outputs[i].map(|j| slots[j])))
            .collect();
        let unit = p.seconds_per_beat();
        let mut routes = BTreeMap::new();
        let mut notes = Vec::new();
        for &index in &order {
            if !routing.sources[index] {
                continue;
            }
            let t = &p.tracks[index];
            routes.insert(live::TrackId::new(&t.id), slots[index]);
            for clip in &t.clips {
                for note in &clip.notes {
                    let start = frame_at((clip.start + note.start) * unit, rate);
                    let end = frame_at((clip.start + note.start + note.length) * unit, rate);
                    if end <= start || note.velocity == 0 {
                        continue;
                    }
                    notes.push((
                        index,
                        Note::new(start, end, note.midi, note.velocity, t.sound, rate),
                    ));
                }
            }
        }
        // Admission is global and deterministic even with more than 64
        // simultaneous notes or when a user moves a track in the arrangement.
        notes.sort_by(|(i, a), (j, b)| {
            a.start
                .cmp(&b.start)
                .then_with(|| p.tracks[*i].id.cmp(&p.tracks[*j].id))
        });
        let mut until = [0; MAX_VOICES];
        for (i, note) in notes {
            if let Some(free) = until.iter_mut().find(|u| **u <= note.start) {
                *free = note.end;
                channels[slots[i]].instrument.push(note);
            }
        }
        for channel in &mut channels {
            for voice in &mut channel.instrument.voices {
                voice.next = voice.notes.partition_point(|n| n.end <= frame);
                voice.loop_next = voice.notes.partition_point(|n| n.end <= loop_start);
            }
        }
        let master = Master {
            gain: 10f32.powf(state.master_gain / 20.),
            click: state.metronome.then_some(Click {
                frames_per_beat: unit * rate,
                beats_per_bar: p.meter.0,
            }),
        };
        let schedule = SerialSchedule::compile(&channels);
        Ok(Self {
            nodes: Nodes {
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
            for voice in &mut node.instrument.voices {
                voice.next = voice.loop_next;
            }
        }
    }

    pub(super) fn peaks(&self) -> &[Stereo] {
        &self.nodes.peaks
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
