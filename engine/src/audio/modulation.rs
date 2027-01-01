//! Compile addresses, dependencies and detector constants before publication.
//! One fixed block per source serves every destination, including other nodes.
use super::{
    BLOCK, Project, Routing,
    controls::StripClock,
    graph::{Channel, coefficients},
};
use crate::model::{
    modulation::{Input, Plan, Source, Step, Tap, Target, Waveform},
    parameters::Parameter,
};

// Delay a control by the difference between its source and destination
// clocks. Allocate every ring on the control thread, including detector taps.
#[derive(Default)]
struct Delay {
    samples: Box<[f32]>,
    next: usize,
}

impl Delay {
    fn new(frames: usize) -> Self {
        Self {
            samples: vec![0.; frames].into_boxed_slice(),
            next: 0,
        }
    }

    fn push(&mut self, input: f32) -> f32 {
        if self.samples.is_empty() {
            return input;
        }
        let value = std::mem::replace(&mut self.samples[self.next], input);
        self.next += 1;
        if self.next == self.samples.len() {
            self.next = 0;
        }
        value
    }
}

struct Cord {
    delay: Delay,
    signal: usize,
    amount: f32,
    reading: usize,
}

#[derive(Default)]
struct Inlet(Vec<Cord>);

impl Inlet {
    fn sum(&mut self, base: f32, signals: &[[f32; BLOCK]], frame: usize) -> f32 {
        self.0.iter_mut().fold(base, |sum, cord| {
            sum + cord.delay.push(signals[cord.signal][frame]) * cord.amount
        })
    }

    fn report(&self, readings: &mut [f32], value: f32) {
        for cord in &self.0 {
            readings[cord.reading] = value;
        }
    }
}

enum Generator {
    Lfo {
        waveform: Waveform,
        phase: f64,
        hz: f32,
        amplitude: f32,
    },
    Envelope {
        channel: Option<usize>,
        delay: Delay,
        post: bool,
        attack: f32,
        release: f32,
        sensitivity: f32,
        level: f32,
    },
}

fn smoothing(ms: f32, rate: f64) -> f32 {
    if ms == 0. {
        1.
    } else {
        -(-1000. / (rate * f64::from(ms))).exp_m1() as f32
    }
}

fn waveform_at(waveform: Waveform, phase: f64) -> f32 {
    let x = phase as f32;
    match waveform {
        Waveform::Sine => (x * std::f32::consts::TAU).sin(),
        Waveform::Triangle => 1. - 4. * (x - 0.5).abs(),
        Waveform::Saw => 2. * x - 1.,
        Waveform::Square => {
            if x < 0.5 {
                1.
            } else {
                -1.
            }
        }
    }
}

struct GeneratorState {
    generator: Generator,
    warmup: usize,
    inputs: [Inlet; 2],
}

impl GeneratorState {
    fn advance(
        &mut self,
        channels: &[Channel],
        signals: &[[f32; BLOCK]],
        frame: usize,
        seconds: f64,
        report: Option<&mut [f32]>,
    ) -> f32 {
        let [a, b] = &mut self.inputs;
        match &mut self.generator {
            Generator::Lfo {
                waveform,
                phase,
                hz,
                amplitude,
            } => {
                let hz = Input::Rate.bound(a.sum(*hz, signals, frame));
                let amp = Input::Amplitude.bound(b.sum(*amplitude, signals, frame));
                if let Some(report) = report {
                    a.report(report, hz);
                    b.report(report, amp);
                }
                // Feed all input rings during preroll. Start the oscillator at
                // the requested phase when the last input clock reaches it.
                if self.warmup != 0 {
                    self.warmup -= 1;
                    return 0.;
                }
                let out = waveform_at(*waveform, *phase) * amp;
                *phase = (*phase + f64::from(hz) * seconds).fract();
                out
            }
            Generator::Envelope {
                channel,
                delay,
                post,
                attack,
                release,
                sensitivity,
                level,
            } => {
                let gain = Input::Sensitivity.bound(a.sum(*sensitivity, signals, frame));
                if let Some(report) = report {
                    a.report(report, gain);
                }
                let peak = channel.map_or(0., |i| channels[i].detector(*post, frame));
                let target = (delay.push(peak) * gain).min(1.);
                let k = if target > *level { *attack } else { *release };
                *level += (target - *level) * k;
                if *level < 1e-20 {
                    *level = 0.;
                }
                *level
            }
        }
    }
}

struct Fader {
    slot: Option<usize>,
    inputs: [Inlet; 2],
}

#[derive(Default)]
pub(super) struct Runtime {
    pub levels: Vec<Vec<usize>>,
    steps: Vec<Vec<Step>>,
    states: Vec<GeneratorState>,
    faders: Vec<Option<Fader>>,
    signals: Vec<[f32; BLOCK]>,
    pub readings: Vec<f32>,
    pub passive: Vec<usize>,
    seconds: f64,
}

pub(super) fn levels(plan: &Plan, routing: &Routing, slots: &[usize]) -> Vec<Vec<usize>> {
    plan.levels
        .iter()
        .map(|level| {
            let mut tracks: Vec<_> = level
                .tracks
                .iter()
                .copied()
                .filter(|&i| routing.required[i])
                .map(|i| slots[i])
                .collect();
            tracks.sort_unstable();
            tracks
        })
        .collect()
}

impl Runtime {
    pub fn compile(
        p: &Project,
        routing: &Routing,
        slots: &[usize],
        rate: f64,
        frame: u64,
    ) -> Result<Self, String> {
        let patch = &p.modulation;
        let Some(plan) = routing.modulation_plan() else {
            return Ok(Self::default());
        };
        // An excluded track has no channel. Its slot placeholder may be zero,
        // which must never make an unrelated first strip the detector source.
        let slot = |i: usize| routing.required[i].then(|| slots[i]);
        let count = patch.nodes.len();
        let mut runtime = Self {
            seconds: rate.recip(),
            levels: levels(plan, routing, slots),
            steps: plan
                .levels
                .iter()
                .map(|level| level.steps.clone())
                .collect(),
            signals: vec![[0.; BLOCK]; count],
            readings: vec![0.; count + plan.links.len()],
            faders: (0..p.tracks.len()).map(|_| None).collect(),
            ..Default::default()
        };
        for (index, node) in patch.nodes.iter().enumerate() {
            let generator = match &node.source {
                Source::Lfo {
                    waveform,
                    rate_hz,
                    phase,
                    amplitude,
                } => Generator::Lfo {
                    waveform: *waveform,
                    phase: (f64::from(*phase) + frame as f64 * f64::from(*rate_hz) / rate).fract(),
                    hz: *rate_hz,
                    amplitude: *amplitude,
                },
                Source::Envelope {
                    track,
                    tap,
                    sensitivity,
                    attack_ms,
                    release_ms,
                } => {
                    let i = p
                        .tracks
                        .iter()
                        .position(|t| &t.id == track)
                        .ok_or("Unknown envelope detector track.")?;
                    Generator::Envelope {
                        channel: slot(i),
                        delay: Delay::new(routing.detector_delay(index)),
                        post: *tap == Tap::Post,
                        attack: smoothing(*attack_ms, rate),
                        release: smoothing(*release_ms, rate),
                        sensitivity: *sensitivity,
                        level: 0.,
                    }
                }
            };
            runtime.states.push(GeneratorState {
                generator,
                warmup: routing.modulator_latency(index),
                inputs: Default::default(),
            });
        }
        for (index, (signal, target)) in plan.links.iter().copied().enumerate() {
            let input = match target {
                Target::Node(i, key) => {
                    &mut runtime.states[i].inputs[usize::from(key == Input::Amplitude)]
                }
                Target::Track(i, param) => {
                    let fader = runtime.faders[i].get_or_insert_with(|| Fader {
                        slot: slot(i).filter(|_| routing.channels[i] || routing.sources[i]),
                        inputs: Default::default(),
                    });
                    &mut fader.inputs[usize::from(param == Parameter::Pan)]
                }
            };
            input.0.push(Cord {
                signal,
                delay: Delay::new(routing.modulation_delay(index)),
                amount: patch.connections[index].amount(),
                reading: count + index,
            });
        }
        // Keep the original coefficient interpolation bit-for-bit when every
        // connection to a strip is bypassed. Read its automation off-thread.
        for fader in runtime.faders.iter_mut().flatten() {
            let cords = || fader.inputs.iter().flat_map(|input| &input.0);
            if fader.slot.is_none() || cords().all(|cord| cord.amount == 0.) {
                runtime
                    .passive
                    .extend(cords().map(|cord| cord.reading - count));
                fader.slot = None;
            }
        }
        Ok(runtime)
    }

    pub fn controls(&self, track: usize) -> bool {
        self.faders
            .get(track)
            .and_then(Option::as_ref)
            .is_some_and(|fader| fader.slot.is_some())
    }

    pub fn finish(
        &mut self,
        level: usize,
        channels: &mut [Channel],
        frames: usize,
        clock: Option<StripClock>,
    ) {
        let Some(steps) = self.steps.get(level) else {
            return;
        };
        if frames == 0 {
            return;
        }
        for &step in steps {
            match step {
                Step::Node(index) => {
                    for frame in 0..frames {
                        let report = (frame + 1 == frames).then_some(self.readings.as_mut_slice());
                        let sample = self.states[index].advance(
                            channels,
                            &self.signals,
                            frame,
                            self.seconds,
                            report,
                        );
                        self.signals[index][frame] = sample;
                    }
                    self.readings[index] = self.signals[index][frames - 1];
                }
                Step::Fader(track) => {
                    let Some(Fader {
                        slot: Some(i),
                        inputs: [gain, pan],
                    }) = &mut self.faders[track]
                    else {
                        continue;
                    };
                    channels[*i].apply_fader(frames, clock, |frame, base| {
                        let db = gain.sum(base[0], &self.signals, frame).clamp(-90., 12.);
                        let pos = pan.sum(base[1], &self.signals, frame).clamp(-1., 1.);
                        if frame + 1 == frames {
                            gain.report(&mut self.readings, db);
                            pan.report(&mut self.readings, pos);
                        }
                        coefficients([db, pos])
                    });
                }
            }
        }
    }
}

pub(super) fn refresh(p: &Project, state: &mut super::Status, passive: &[usize]) {
    for &index in passive {
        if let Some(link) = p.modulation.connections.get(index)
            && let Some((track, parameter)) = Parameter::resolve(p, &link.target)
            && let Some(value) = parameter.at_project(p, track, state.beat).as_f64()
            && let Some(target) = state.modulation.get_mut(p.modulation.nodes.len() + index)
        {
            *target = value as f32;
        }
    }
}

#[cfg(test)]
mod tests;
