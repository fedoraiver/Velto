//! The caller owns live inputs, all edge delays and every summation. Helpers
//! only touch private data. An export can lend a complete strip to one helper;
//! the device cannot wait, so it only lends replayable work on private copies.
use super::{
    Channel, Clock, Nodes, Stereo, StripClock,
    dependencies::Dependencies,
    lane::{Lane, Prefix},
    live,
    metering::Sampler,
};
use std::sync::Arc;

const MAX_HELPERS: usize = 3;
const SOURCES: usize = 0;

#[derive(Default)]
struct Stage {
    local: Vec<usize>,
    remote: Vec<Vec<usize>>,
}

impl Stage {
    fn partition(
        indices: &[usize],
        helpers: usize,
        minimum: usize,
        eligible: impl Fn(usize) -> bool,
    ) -> Self {
        let width = indices.iter().filter(|&&i| eligible(i)).count();
        let count = helpers.min(width.saturating_sub(1)).min(MAX_HELPERS);
        if count == 0 || width < minimum {
            return Self {
                local: indices.to_vec(),
                remote: vec![],
            };
        }
        let mut stage = Self {
            local: vec![],
            remote: vec![vec![]; count],
        };
        let mut turn = 0;
        for &index in indices {
            if !eligible(index) {
                stage.local.push(index);
                continue;
            }
            if turn == 0 {
                stage.local.push(index);
            } else {
                stage.remote[turn - 1].push(index);
            }
            turn = (turn + 1) % (count + 1);
        }
        stage
    }

    // A lane has exactly one batch. Only adopt a result submitted in this
    // invocation. A late return can be reused as scratch on a future pass.
    fn execute<T: Send + 'static>(
        &self,
        lanes: &mut [Lane<T>],
        offline: bool,
        work: &mut impl Work<T>,
    ) {
        let mut launched = [false; MAX_HELPERS];
        for (i, lane) in lanes.iter_mut().take(self.remote.len()).enumerate() {
            if let Some(batch) = lane.ready() {
                work.prepare(batch);
                launched[i] = lane.submit();
                if offline && !launched[i] {
                    // Restore the state loan before doing the work locally.
                    work.adopt(lane.ready().expect("rejected batch"), self.remote[i].len());
                }
            }
        }
        work.local(&self.local);
        for (i, slots) in self.remote.iter().enumerate() {
            if !launched[i] {
                work.local(slots);
                continue;
            }
            let lane = &mut lanes[i];
            if offline {
                work.adopt(lane.wait(), slots.len());
            } else if let Some((batch, count)) =
                lane.reclaim(slots.len(), |j| work.local(&slots[j..=j]))
            {
                work.adopt(batch, count);
            }
        }
    }
}

trait Work<T> {
    fn prepare(&mut self, batch: &mut T);
    fn local(&mut self, slots: &[usize]);
    fn adopt(&mut self, batch: &mut T, count: usize);
}

#[derive(Clone, Copy, Default)]
struct Fragment {
    start: Option<u64>,
    paused: Option<u64>,
    rate: f64,
    frames: usize,
    clock: Option<StripClock>,
    measured_track: Option<usize>,
}

impl Fragment {
    fn run(self, channel: &mut Channel, stage: usize, host: Option<&Clock>) {
        let started = (self.measured_track == Some(channel.track)).then(std::time::Instant::now);
        if stage == SOURCES {
            channel.source(self.start, self.paused, self.rate, self.frames);
        } else {
            channel.process(self.frames, self.clock, host);
        }
        if let Some(started) = started {
            channel.measured_ns[usize::from(stage != SOURCES)] =
                started.elapsed().as_nanos().try_into().unwrap_or(u64::MAX);
        }
    }
}

struct Batch {
    stages: Vec<Vec<(usize, Channel)>>,
    stage: usize,
    fragment: Fragment,
    host: Option<Arc<Clock>>,
}

impl Batch {
    fn new(stages: &[Stage], channels: &[Channel], lane: usize, offline: bool) -> Box<Self> {
        let stages = stages
            .iter()
            .enumerate()
            .map(|(n, stage)| {
                stage
                    .remote
                    .get(lane)
                    .into_iter()
                    .flatten()
                    .map(|&i| (i, channels[i].scratch(!offline && n == SOURCES)))
                    .collect()
            })
            .collect();
        Box::new(Self {
            stages,
            stage: 0,
            fragment: Fragment::default(),
            host: None,
        })
    }

    fn run(&mut self, prefix: &Prefix) {
        prefix.for_each(&mut self.stages[self.stage], |(_, node)| {
            self.fragment.run(node, self.stage, self.host.as_deref());
        });
    }
}

impl Channel {
    // No endpoint, delay line, or mutable controller is shared. Export
    // placeholders trade places with their real channel twice per dispatch.
    fn scratch(&self, controls: bool) -> Self {
        Self {
            note_target: self.note_target,
            instrument: self.instrument.clone(),
            shifts: if controls {
                self.shifts.clone()
            } else {
                Box::default()
            },
            controls: if controls {
                self.instrument.midi.receiver()
            } else {
                Default::default()
            },
            host_midi: None,
            buffer: Box::new([[0.; 2]; super::BLOCK]),
            post: Box::new([[0.; 2]; super::BLOCK]),
            peak: [0.; 2],
            measured_ns: [0; 2],
            active: false,
            fader: self.fader.clone(),
            modulated: self.modulated,
            vca: self.vca.clone(),
            // Only the owner advances the delayed post-fader path.
            fader_delay: Default::default(),
            latency: self.latency,
            source_delay: Default::default(),
            inserts: vec![],
            outputs: vec![],
            buffered: self.buffered,
            track: self.track,
        }
    }
}

struct Dispatch<'a> {
    nodes: &'a mut Nodes,
    offline: bool,
    fragment: Fragment,
    stage: usize,
}

impl Work<Box<Batch>> for Dispatch<'_> {
    fn prepare(&mut self, batch: &mut Box<Batch>) {
        batch.stage = self.stage;
        batch.fragment = self.fragment;
        if self.offline {
            batch.host.clone_from(&self.nodes.host_clock);
        }
        for (i, job) in &mut batch.stages[self.stage] {
            let node = &mut self.nodes.channels[*i];
            if self.offline {
                std::mem::swap(node, job);
            } else if self.stage == SOURCES {
                // The plan's Arc stays immutable. A late helper may still be
                // reading the snapshot from a previous loop or pause.
                job.shifts.copy_from_slice(&node.shifts);
            } else {
                job.active = node.active;
                if job.active {
                    let frames = self.fragment.frames;
                    job.buffer[..frames].copy_from_slice(&node.buffer[..frames]);
                }
            }
        }
    }

    fn local(&mut self, slots: &[usize]) {
        for &i in slots {
            self.fragment.run(
                &mut self.nodes.channels[i],
                self.stage,
                self.nodes.host_clock.as_deref(),
            );
        }
    }

    fn adopt(&mut self, batch: &mut Box<Batch>, count: usize) {
        debug_assert_eq!(batch.stage, self.stage);
        let jobs = &mut batch.stages[self.stage];
        debug_assert!(!self.offline || count == jobs.len());
        for (i, job) in &mut jobs[..count] {
            let node = &mut self.nodes.channels[*i];
            // A discarded speculative result must never replace local timing.
            if self.fragment.measured_track == Some(node.track) {
                let pass = usize::from(self.stage != SOURCES);
                node.measured_ns[pass] = job.measured_ns[pass];
            }
            if self.offline {
                std::mem::swap(node, job);
            } else if self.stage == SOURCES {
                node.active = job.active;
                std::mem::swap(&mut node.controls, &mut job.controls);
                std::mem::swap(&mut node.buffer, &mut job.buffer);
            } else {
                // A silent but buffered strip may have zeroed its input for
                // pre-fader taps. Return both buffers, including that silence.
                node.active = job.active;
                node.peak = job.peak;
                std::mem::swap(&mut node.buffer, &mut job.buffer);
                std::mem::swap(&mut node.post, &mut job.post);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Schedule {
    dependencies: Dependencies,
    stages: Vec<Stage>,
    lanes: Vec<Lane<Box<Batch>>>,
    offline: bool,
    pub(super) sampler: Sampler,
}

impl Schedule {
    pub(super) fn compile(
        channels: &[Channel],
        offline: bool,
        modulation: &super::Runtime,
    ) -> Self {
        let mut dependencies = Dependencies::compile(channels);
        if !modulation.levels.is_empty() {
            dependencies.levels.clone_from(&modulation.levels);
        }
        let helpers = std::thread::available_parallelism()
            .map_or(0, |n| n.get() - 1)
            .min(MAX_HELPERS);
        Self::with_helpers(channels, dependencies, offline, helpers)
    }

    fn with_helpers(
        channels: &[Channel],
        dependencies: Dependencies,
        offline: bool,
        helpers: usize,
    ) -> Self {
        let sources = (0..channels.len()).collect::<Vec<_>>();
        // All hosted processors occupy an insert. Keep their event queues,
        // shared-memory endpoints and latency state on the device thread.
        let eligible = |i: usize| offline || channels[i].inserts.is_empty();
        let mut stages = vec![Stage::partition(&sources, helpers, 2, |i| {
            let source = &channels[i].instrument;
            // A late preview can overlap the owner's retry of the same frames.
            eligible(i)
                && (!source.voices.is_empty() || !source.media.is_empty())
                && (offline || source.media.replayable())
        })];
        for level in &dependencies.levels {
            // Plain gain/pan is cheap. Avoid waking a helper for a narrow
            // native bus. Export inserts can overlap even in a two-way fork.
            let minimum = if offline && level.iter().any(|&i| !channels[i].inserts.is_empty()) {
                2
            } else {
                4
            };
            // Give each lane several simple strips to amortize the handoff.
            let budget = if minimum == 2 {
                helpers
            } else {
                helpers.min(level.len() / 4)
            };
            stages.push(Stage::partition(level, budget, minimum, eligible));
        }
        let count = stages.iter().map(|s| s.remote.len()).max().unwrap_or(0);
        let mut lanes = Vec::with_capacity(count);
        for i in 0..count {
            let batch = Batch::new(&stages, channels, i, offline);
            let Ok(lane) = Lane::new(batch, |batch, prefix| batch.run(prefix)) else {
                // Unavailable lanes are assigned to the owner by execute().
                break;
            };
            lanes.push(lane);
        }
        Self {
            dependencies,
            stages,
            lanes,
            offline,
            sampler: Sampler::default(),
        }
    }

    pub(super) fn scratch_copies(&self, channels: usize) -> Vec<usize> {
        let mut counts = vec![0; channels];
        for stage in &self.stages {
            for &slot in stage.remote.iter().take(self.lanes.len()).flatten() {
                counts[slot] += 1;
            }
        }
        counts
    }

    pub(super) fn run(
        &mut self,
        nodes: &mut Nodes,
        start: Option<u64>,
        rate: f64,
        out: &mut [Stereo],
        live: Option<&mut live::Voices>,
    ) {
        out.fill([0.; 2]);
        let frames = out.len();
        let measured = self.sampler.select(frames);
        let paused = nodes.paused;
        let clock = if paused.is_some() {
            nodes.clock.map(StripClock::paused)
        } else {
            nodes.clock
        };
        let fragment = Fragment {
            start,
            paused,
            rate,
            frames,
            clock,
            measured_track: measured.map(|slot| nodes.channels[slot].track),
        };
        let Some(sources) = self.stages.first() else {
            return;
        };
        let mut dispatch = Dispatch {
            nodes,
            offline: self.offline,
            fragment,
            stage: SOURCES,
        };
        // Short loop fragments can occur dozens of times per callback.
        // Do not wake a helper for each fragment or an idle source pass.
        let lanes = if frames >= 32 {
            &mut self.lanes[..]
        } else {
            &mut []
        };
        sources.execute(
            if start.is_some() { lanes } else { &mut [] },
            self.offline,
            &mut dispatch,
        );
        // Only the owner exchanges packets, after all speculative source
        // results are final and before live input, source delay and inserts.
        if paused.is_none()
            && let Some((slot, renderer)) = &mut dispatch.nodes.ara
        {
            let clock = dispatch.nodes.host_clock.as_deref().unwrap();
            let channel = &mut dispatch.nodes.channels[*slot];
            renderer.mix(clock, start, channel.input(frames));
        }
        if let Some(voices) = live {
            voices.render(rate, frames, &mut dispatch.nodes.channels);
        }
        for node in &mut dispatch.nodes.channels {
            if !node.source_delay.frames.is_empty() {
                node.input(frames);
                node.source_delay.apply(&mut node.buffer[..frames]);
            }
        }
        for (n, level) in self.dependencies.levels.iter().enumerate() {
            for &target in level {
                let (upstream, rest) = dispatch.nodes.channels.split_at_mut(target);
                for &(source, edge) in &self.dependencies.incoming[target] {
                    upstream[source].route(edge, Some(&mut rest[0]), out);
                }
            }
            dispatch.stage = n + 1;
            self.stages[n + 1].execute(lanes, self.offline, &mut dispatch);
            dispatch.nodes.modulation.finish(
                n,
                &mut dispatch.nodes.channels,
                frames,
                fragment.clock,
            );
        }
        for &(source, edge) in &self.dependencies.master {
            nodes.channels[source].route(edge, None, out);
        }
        if let Some(slot) = measured {
            self.sampler
                .publish(slot, frames, nodes.channels[slot].measured_ns);
        }
        for node in &nodes.channels {
            let peak = &mut nodes.peaks[node.track];
            peak[0] = peak[0].max(node.peak[0]);
            peak[1] = peak[1].max(node.peak[1]);
        }
        nodes.master.render(start, paused.is_some(), rate, out);
        if paused.is_none() {
            nodes.next_input = start.map(|at| at + frames as u64);
            if let Some(clock) = &mut nodes.clock {
                clock.advance(frames);
            }
        }
    }
}

#[cfg(test)]
impl super::Graph {
    pub(in super::super) fn set_export_helpers_for_test(&mut self, count: usize) {
        assert!(self.schedule.offline);
        let channels = &self.nodes.channels;
        let mut dependencies = Dependencies::compile(channels);
        if !self.nodes.modulation.levels.is_empty() {
            dependencies
                .levels
                .clone_from(&self.nodes.modulation.levels);
        }
        self.schedule = Schedule::with_helpers(channels, dependencies, true, count);
        assert_eq!(self.schedule.lanes.len(), count);
    }
}

#[cfg(test)]
mod tests;
