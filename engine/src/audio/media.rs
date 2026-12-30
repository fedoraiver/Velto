//! One immutable native source per load and one sparse, pre-mixed timeline
//! per routed channel. The device only adds contiguous spans to its input.
mod decode;
mod peaks;
mod process;

use super::{Project, Routing, Stereo, wav::Progress};
use crate::model::{
    BeatRange, Clip,
    media::{ClipParameter, Region, Source},
};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Weak},
};

const SOURCE_FRAMES: usize = 512 * 1024 * 1024 / size_of::<Stereo>();
const PLAN_FRAMES: u64 = 256 * 1024 * 1024 / size_of::<Stereo>() as u64;
const PLAN_LIMIT: &str = "Media placements exceed 256 MiB of stereo frames. Shorten the range or reduce the active clips.";

/// A file can be loaded while some of its placements require an unavailable
/// processor. A track insert alone cannot provide a clip time map.
pub(crate) struct Requirements<'a> {
    pitch: HashMap<&'a str, Vec<BeatRange>>,
}

impl<'a> Requirements<'a> {
    pub(crate) fn new(p: &'a Project) -> Self {
        let mut pitch = HashMap::<_, Vec<_>>::new();
        for instance in &p.curves.instances {
            if let Some((uid, ClipParameter::Pitch)) = ClipParameter::parse(&instance.target)
                && (instance.transform.from != 0. || instance.transform.to != 0.)
            {
                pitch.entry(uid).or_default().push(BeatRange {
                    start: instance.start,
                    end: instance.start + instance.length,
                });
            }
        }
        Self { pitch }
    }

    pub(crate) fn missing(&self, clip: &Clip, region: &Region) -> Vec<&'static str> {
        let edits = &region.edits;
        let mut missing = Vec::new();
        if edits.pitch_semitones != 0.
            || self.pitch.get(clip.uid.as_str()).is_some_and(|lanes| {
                lanes
                    .iter()
                    .any(|range| range.start < clip.start + clip.length && range.end >= clip.start)
            })
        {
            missing.push("pitch_shift");
        }
        if !BeatRange::same_beat(edits.stretch_ratio, 1.) {
            missing.push("time_stretch");
        }
        // A trim can retain hidden landmarks and former implicit edges.
        // Only a visible change in slope requires a Warp processor.
        if edits.warp.iter().any(|point| {
            point.seconds > 0.
                && point.seconds < region.output_seconds()
                && !BeatRange::same_beat(point.seconds, point.source_seconds * edits.stretch_ratio)
        }) {
            missing.push("warp");
        }
        missing
    }

    pub(crate) fn check(&self, clip: &Clip, region: &Region) -> Result<(), String> {
        let missing = self.missing(clip, region);
        if missing.is_empty() {
            return Ok(());
        }
        Err(format!(
            "Clip '{}' requires unavailable media processing ({}). Reset these edits or use a preprocessed source.",
            clip.uid,
            missing.join(", ")
        ))
    }
}

pub(crate) struct Loaded {
    pub fingerprint: String,
    pub native: Source,
    declared: Source,
    generated: bool,
    frames: Vec<Stereo>,
    overview: peaks::Overview,
}

impl Loaded {
    pub(crate) fn matches(&self, source: &Source) -> bool {
        let old = &self.declared;
        old.id == source.id
            && old.path == source.path
            && old.frames == source.frames
            && old.sample_rate == source.sample_rate
            && old.duration_seconds == source.duration_seconds
    }

    fn decode(
        source: Source,
        layout: decode::Layout<'_>,
        fingerprint: String,
        generated: bool,
    ) -> Result<Arc<Self>, String> {
        let (rate, frames) = layout.decode()?;
        let mut native = source.clone();
        native.frames = Some(frames.len() as u64);
        native.sample_rate = Some(rate);
        native.duration_seconds = Some(frames.len() as f64 / f64::from(rate));
        Ok(Arc::new(Self {
            fingerprint,
            native,
            declared: source,
            generated,
            overview: peaks::Overview::build(&frames)?,
            frames,
        }))
    }

    pub(super) fn from_freeze(source: Source, bytes: &[u8]) -> Result<Arc<Self>, String> {
        use sha2::{Digest, Sha256};
        let layout = decode::Layout::parse(bytes, &source)?;
        Self::decode(source, layout, format!("{:x}", Sha256::digest(bytes)), true)
    }

    #[cfg(test)]
    pub(crate) fn metadata(source: Source, generated: bool) -> Arc<Self> {
        Arc::new(Self {
            fingerprint: String::new(),
            native: source.clone(),
            declared: source,
            generated,
            frames: Vec::new(),
            overview: Default::default(),
        })
    }
}

#[derive(Default)]
pub(crate) struct Snapshot(HashMap<String, Arc<Loaded>>);

#[derive(Default)]
pub(crate) struct Pool {
    #[cfg(test)]
    pub(crate) mock_decode: Option<fn(Source, &[u8], String) -> Result<Arc<Loaded>, String>>,
    current: Snapshot,
    // Only an actual redo may reactivate an undone freeze. Never reopen a path.
    redo: Snapshot,
    generation: u64,
    // Include loads retained by queued, running and retryable exports.
    retained: Vec<Weak<Loaded>>,
    preview: Option<Preview>,
}

impl Pool {
    /// Metadata fixture for queue tests using a simulated worker only.
    #[cfg(test)]
    pub(crate) fn install_metadata(&mut self, source: Source) {
        self.install(Loaded::metadata(source, false));
    }

    pub(crate) fn prepared(&self, id: &str) -> bool {
        self.current.0.contains_key(id)
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn loaded(&self, id: &str) -> Option<&Loaded> {
        self.current.0.get(id).map(Arc::as_ref)
    }

    pub(crate) fn clear(&mut self) {
        self.discard_redo();
        self.preview = None;
        self.generation += u64::from(!self.current.0.is_empty());
        self.current.0.clear();
    }

    pub(crate) fn retain_members(&mut self, matches: impl Fn(&str, &str) -> bool) {
        self.preview = None;
        let before = self.current.0.len();
        for pool in [&mut self.current, &mut self.redo] {
            pool.0
                .retain(|_, loaded| matches(&loaded.native.path, &loaded.fingerprint));
        }
        self.generation += u64::from(self.current.0.len() != before);
    }

    pub(crate) fn discard_redo(&mut self) {
        self.redo.0.clear();
    }

    pub(crate) fn undo_freezes(&mut self, project: &Project) {
        for (id, loaded) in &self.current.0 {
            if loaded.generated && !project.media.iter().any(|s| s.id == *id) {
                self.redo.0.insert(id.clone(), loaded.clone());
            }
        }
    }

    pub(crate) fn redo_freezes(&mut self, project: &Project) {
        if self.redo.0.is_empty() {
            return;
        }
        for source in &project.media {
            if let Some(loaded) = self.redo.0.remove(&source.id)
                && loaded.matches(source)
            {
                // Retained already counts this allocation, including any export snapshots.
                self.current.0.insert(source.id.clone(), loaded);
                self.generation += 1;
                self.preview = None;
            }
        }
    }

    pub(crate) fn reconcile(&mut self, project: &Project) {
        self.preview = None;
        if self.current.0.is_empty() {
            return;
        }
        let refs: HashMap<_, _> = project.media.iter().map(|s| (&s.id, s)).collect();
        let before = self.current.0.len();
        self.current
            .0
            .retain(|id, loaded| refs.get(id).is_some_and(|s| loaded.matches(s)));
        self.generation += u64::from(self.current.0.len() != before);
    }

    pub(crate) fn decode(
        &mut self,
        source: Source,
        bytes: &[u8],
        fingerprint: String,
    ) -> Result<Arc<Loaded>, String> {
        #[cfg(test)]
        if let Some(decode) = self.mock_decode {
            return decode(source, bytes, fingerprint);
        }
        let layout = decode::Layout::parse(bytes, &source)?;
        self.check_capacity(layout.frames())?;
        Loaded::decode(source, layout, fingerprint, false)
    }

    pub(crate) fn decode_embedded(
        &mut self,
        source: Source,
        bytes: &[u8],
        fingerprint: String,
    ) -> Result<Arc<Loaded>, String> {
        let mut loaded = self.decode(source, bytes, fingerprint)?;
        Arc::get_mut(&mut loaded)
            .ok_or("Expected a newly decoded package source.")?
            .generated = true;
        Ok(loaded)
    }

    pub(crate) fn check_capacity(&mut self, frames: usize) -> Result<(), String> {
        self.retained.retain(|s| s.strong_count() != 0);
        let mut remaining = SOURCE_FRAMES;
        for item in self.retained.iter().filter_map(Weak::upgrade) {
            remaining = remaining.saturating_sub(item.frames.len());
        }
        if frames > remaining {
            return Err("Prepared sources and export snapshots exceed 512 MiB. Unload unused media or finish pending jobs.".into());
        }
        Ok(())
    }

    pub(crate) fn install(&mut self, source: Arc<Loaded>) {
        self.preview = None;
        self.generation += 1;
        self.retained.push(Arc::downgrade(&source));
        self.current.0.insert(source.native.id.clone(), source);
    }

    pub(crate) fn unload(&mut self, id: &str) {
        self.redo.0.remove(id);
        self.preview = None;
        self.generation += u64::from(self.current.0.remove(id).is_some());
    }

    /// Validate the exact stem and range before taking job IDs. Two batches
    /// at the same revision can refer to different loads of the same file.
    pub(crate) fn freeze(
        &self,
        project: &Project,
        routing: &Routing,
        rate: f64,
        range: Range<u64>,
    ) -> Result<Snapshot, String> {
        let mut snapshot = Snapshot::default();
        let requirements = Requirements::new(project);
        let mut remaining = PLAN_FRAMES;
        for (i, track) in project.tracks.iter().enumerate() {
            if !routing.sources[i] {
                continue;
            }
            for clip in &track.clips {
                let Some((region, span)) = placement(project, clip, rate, &range) else {
                    continue;
                };
                requirements.check(clip, region)?;
                let loaded = self.current.get(region)?;
                remaining = remaining
                    .checked_sub(span.end - span.start)
                    .ok_or(PLAN_LIMIT)?;
                snapshot
                    .0
                    .entry(region.source.clone())
                    .or_insert_with(|| loaded.clone());
            }
        }
        Ok(snapshot)
    }
}

impl Snapshot {
    fn get(&self, region: &Region) -> Result<&Arc<Loaded>, String> {
        let id = &region.source;
        let loaded = self
            .0
            .get(id)
            .ok_or_else(|| format!("Media '{id}' is offline. Use prepare_media to load it."))?;
        // The native count comes from the decoded buffer, never the declaration.
        if region.frame_range(&loaded.native).is_none() {
            return Err(format!(
                "Media '{id}' has an empty or out-of-bounds source interval."
            ));
        }
        Ok(loaded)
    }
}

fn placement<'a>(
    p: &Project,
    clip: &'a Clip,
    rate: f64,
    range: &Range<u64>,
) -> Option<(&'a Region, Range<u64>)> {
    let region = clip.media.as_ref()?;
    let first = p.frame_at(clip.start, rate);
    let end = p.frame_at(clip.start + clip.length, rate);
    let span = first.max(range.start)..end.min(range.end);
    (!span.is_empty()).then_some((region, span))
}

pub(super) enum Input<'a> {
    Preview(&'a mut Pool),
    Export(&'a Snapshot, &'a Progress),
}

struct Preview {
    rate: f64,
    range: Range<u64>,
    plan: Plan,
}

#[derive(Clone, Default)]
pub(super) struct Plan {
    pub tracks: Vec<Timeline>,
    pub warning: Option<String>,
}

impl Input<'_> {
    pub(super) fn compile(
        self,
        p: &Project,
        routing: &Routing,
        rate: f64,
        range: Range<u64>,
    ) -> Result<Plan, String> {
        if p.media.is_empty() || range.is_empty() {
            return Ok(Plan::default());
        }
        match self {
            Input::Preview(pool) => {
                if let Some(cache) = &pool.preview
                    && cache.rate == rate
                    && cache.range.start <= range.start
                    && cache.range.end >= range.end
                    && (cache.plan.warning.is_none() || range == cache.range)
                {
                    return Ok(cache.plan.clone());
                }
                pool.preview = None;
                let plan = Plan::compile(p, routing, rate, &range, &pool.current, None)?;
                pool.preview = Some(Preview {
                    rate,
                    range,
                    plan: plan.clone(),
                });
                Ok(plan)
            }
            Input::Export(sources, progress) => {
                Plan::compile(p, routing, rate, &range, sources, Some(progress))
            }
        }
    }
}

impl Plan {
    fn compile(
        p: &Project,
        routing: &Routing,
        rate: f64,
        range: &Range<u64>,
        sources: &Snapshot,
        progress: Option<&Progress>,
    ) -> Result<Self, String> {
        let mut plan = Plan::default();
        let requirements = Requirements::new(p);
        let mut unsupported = None;
        let mut remaining = PLAN_FRAMES;
        let automation = process::Automation::new(p)?;
        for (i, track) in p.tracks.iter().enumerate() {
            let mut pending = Vec::new();
            if routing.sources[i] {
                for clip in &track.clips {
                    let Some((region, span)) = placement(p, clip, rate, range) else {
                        continue;
                    };
                    if let Err(error) = requirements.check(clip, region) {
                        if progress.is_some() {
                            return Err(error);
                        }
                        unsupported.get_or_insert(error);
                        continue;
                    }
                    let loaded = match sources.get(region) {
                        Ok(loaded) => loaded,
                        Err(error) if progress.is_some() => return Err(error),
                        Err(error) => {
                            plan.warning.get_or_insert(error);
                            continue;
                        }
                    };
                    remaining = remaining
                        .checked_sub(span.end - span.start)
                        .ok_or(PLAN_LIMIT)?;
                    pending.push((span, clip, region, loaded));
                }
            }
            // Keep the original summation order even when a partial export
            // cuts several overlapping placements at the same start frame.
            pending.sort_by(|(_, a, _, _), (_, b, _, _)| {
                a.start.total_cmp(&b.start).then_with(|| a.uid.cmp(&b.uid))
            });
            let mut runs: Vec<Run> = Vec::new();
            let mut pending = pending.as_slice();
            while let Some((span, ..)) = pending.first() {
                let mut end = span.end;
                let mut count = 1;
                while let Some((next, ..)) = pending.get(count)
                    && next.start <= end
                {
                    end = end.max(next.end);
                    count += 1;
                }
                let len = (end - span.start) as usize;
                let mut frames = Vec::new();
                frames.try_reserve_exact(len).map_err(|e| e.to_string())?;
                frames.resize(len, [0.; 2]);
                let (overlap, rest) = pending.split_at(count);
                for (part, clip, region, loaded) in overlap {
                    let start = (part.start - span.start) as usize;
                    let end = (part.end - span.start) as usize;
                    let offset = part.start - p.frame_at(clip.start, rate);
                    automation.mix(
                        clip,
                        region,
                        loaded,
                        rate,
                        offset,
                        &mut frames[start..end],
                        progress,
                    )?;
                }
                runs.push(Run {
                    start: span.start,
                    frames,
                });
                pending = rest;
            }
            plan.tracks.push(Timeline(runs.into()));
        }
        if let Some(message) = unsupported {
            plan.warning = Some(match plan.warning {
                Some(other) => format!("{message} {other}"),
                None => message,
            });
        }
        Ok(plan)
    }
}

struct Run {
    start: u64,
    frames: Vec<Stereo>,
}

impl Run {
    fn end(&self) -> u64 {
        self.start + self.frames.len() as u64
    }
}

#[derive(Default, Clone)]
pub(super) struct Timeline(Arc<[Run]>);

impl Timeline {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Absolute frame lookup needs no seek, loop or DSP-history reset. Runs
    /// never overlap, so at most one addition per output frame is possible.
    pub(super) fn mix(&self, at: u64, output: &mut [Stereo], mut active: bool) -> bool {
        let end = at + output.len() as u64;
        let first = self.0.partition_point(|run| run.end() <= at);
        for run in &self.0[first..] {
            if run.start >= end {
                break;
            }
            if !active {
                output.fill([0.; 2]);
                active = true;
            }
            let src = at.saturating_sub(run.start) as usize;
            let dst = run.start.saturating_sub(at) as usize;
            for (to, from) in output[dst..].iter_mut().zip(&run.frames[src..]) {
                to[0] += from[0];
                to[1] += from[1];
            }
        }
        active
    }
}
