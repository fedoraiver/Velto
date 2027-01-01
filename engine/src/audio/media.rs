//! Each explicit load owns an immutable source. Short plans retain sparse
//! premixed runs. Longer plans publish a bounded window of the same runs.
pub(crate) mod ara;
mod decode;
mod peaks;
mod process;
#[path = "separation.rs"]
pub(crate) mod separation;
mod storage;
mod stream;
#[cfg(test)]
mod tests;
pub(crate) mod transients;

pub(super) use stream::{Monitor, Stream};

use super::{Project, Routing, Stereo, wav::Progress};
use crate::media::access::{Data, Pages, Prepared, ReadMode};
use crate::model::{
    BeatRange, Clip,
    media::{ClipParameter, Region, Source},
};
use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Weak},
};
use storage::Samples;

const SOURCE_FRAMES: usize = 512 * 1024 * 1024 / size_of::<Stereo>();
const PLAN_FRAMES: u64 = 256 * 1024 * 1024 / size_of::<Stereo>() as u64;
const SNAPSHOT_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const SNAPSHOT_FILES: usize = 256;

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
    // Resident decoding duplicates mono into both mixer channels.
    channels: usize,
    declared: Source,
    generated: bool,
    samples: Samples,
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
        bytes: &[u8],
        layout: decode::Layout,
        fingerprint: String,
        generated: bool,
    ) -> Result<Arc<Self>, String> {
        let mut frames = Vec::new();
        let offset = layout.start as usize;
        layout.decode(
            &bytes[offset..offset + layout.frames * layout.stride()],
            &mut frames,
        )?;
        Self::new(
            source,
            fingerprint,
            generated,
            layout.rate(),
            layout.channels(),
            layout.frames,
            Samples::Resident(frames),
        )
    }

    fn paged(source: Source, pages: Pages, fingerprint: String) -> Result<Arc<Self>, String> {
        let mut bytes = storage::Bytes::default();
        let layout =
            decode::Layout::read(pages.len, &source, |at, out| bytes.read(&pages, at, out))?;
        Self::new(
            source,
            fingerprint,
            false,
            layout.rate(),
            layout.channels(),
            layout.frames,
            Samples::Paged { pages, layout },
        )
    }

    fn new(
        source: Source,
        fingerprint: String,
        generated: bool,
        rate: u32,
        channels: usize,
        frames: usize,
        samples: Samples,
    ) -> Result<Arc<Self>, String> {
        let mut native = source.clone();
        native.frames = Some(frames as u64);
        native.sample_rate = Some(rate);
        native.duration_seconds = Some(frames as f64 / f64::from(rate));
        let mut loaded = Self {
            fingerprint,
            native,
            channels,
            declared: source,
            generated,
            overview: Default::default(),
            samples,
        };
        loaded.overview = peaks::Overview::build(&loaded)?;
        Ok(Arc::new(loaded))
    }

    pub(super) fn from_freeze(source: Source, bytes: &[u8]) -> Result<Arc<Self>, String> {
        use sha2::{Digest, Sha256};
        let layout = decode::Layout::parse(bytes, &source)?;
        Self::decode(
            source,
            bytes,
            layout,
            format!("{:x}", Sha256::digest(bytes)),
            true,
        )
    }

    #[cfg(test)]
    pub(crate) fn metadata(source: Source, generated: bool) -> Arc<Self> {
        Arc::new(Self {
            fingerprint: String::new(),
            native: source.clone(),
            channels: 0,
            declared: source,
            generated,
            samples: Samples::Resident(Vec::new()),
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

    fn available(&self) -> u64 {
        let mut bytes = SNAPSHOT_BYTES;
        let mut files = SNAPSHOT_FILES;
        for item in self.retained.iter().filter_map(Weak::upgrade) {
            if let Samples::Paged { pages, .. } = &item.samples {
                bytes = bytes.saturating_sub(pages.len);
                files = files.saturating_sub(1);
            }
        }
        if files == 0 { 0 } else { bytes }
    }

    pub(crate) fn read_mode(&self) -> ReadMode {
        ReadMode::Playback {
            available: self.available(),
        }
    }

    pub(crate) fn decode_prepared(
        &mut self,
        source: Source,
        data: Prepared,
        generated: bool,
    ) -> Result<Arc<Loaded>, String> {
        let mut loaded = match data.data {
            Data::Bytes(bytes) => self.decode(source, &bytes, data.fingerprint)?,
            Data::Pages(pages) => Loaded::paged(source, pages, data.fingerprint)?,
        };
        if generated {
            Arc::get_mut(&mut loaded)
                .ok_or("Expected a newly decoded package source.")?
                .generated = true;
        }
        Ok(loaded)
    }

    fn decode(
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
        if self.check_capacity(layout.frames).is_ok() {
            return Loaded::decode(source, bytes, layout, fingerprint, false);
        }
        // Many small loads may fill the resident pool before a single file
        // crosses the paging threshold. Include retained jobs in both budgets.
        let (pages, hash) =
            Pages::copy(bytes, bytes.len() as u64, self.available()).map_err(|e| e.to_string())?;
        if hash != fingerprint {
            return Err("Media snapshot fingerprint changed.".into());
        }
        Loaded::paged(source, pages, fingerprint)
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
            if let Samples::Resident(frames) = &item.samples {
                remaining = remaining.saturating_sub(frames.len());
            }
        }
        if frames > remaining {
            return Err("Prepared sources and export snapshots exceed 512 MiB. Unload unused media or finish pending jobs.".into());
        }
        Ok(())
    }

    pub(crate) fn install(&mut self, source: Arc<Loaded>) {
        self.preview = None;
        self.generation += 1;
        self.retained.retain(|s| s.strong_count() != 0);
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
        for (i, track) in project.tracks.iter().enumerate() {
            if !routing.sources[i] {
                continue;
            }
            for clip in &track.clips {
                let Some((region, _)) = placement(project, clip, rate, &range) else {
                    continue;
                };
                requirements.check(clip, region)?;
                let loaded = self.current.get(region)?;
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
    pub(super) fn verify_ara(&self, region: &Region, info: &ara::Info) -> Result<(), String> {
        let loaded = self.get(region)?;
        if loaded.native.id != info.media_id
            || loaded.fingerprint != info.fingerprint
            || loaded.native.sample_rate.map(f64::from) != Some(info.source_rate)
            || loaded.native.frames != u64::try_from(info.source_frames).ok()
            || loaded.channels != info.channels as usize
        {
            return Err("The ARA source differs from the frozen export media.".into());
        }
        Ok(())
    }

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

pub(super) fn placement<'a>(
    p: &Project,
    clip: &'a Clip,
    rate: f64,
    range: &Range<u64>,
) -> Option<(&'a Region, Range<u64>)> {
    let region = clip.media.as_ref().filter(|r| !r.edits.muted)?;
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
    sources: Vec<bool>,
    tracks: Vec<Timeline>,
    warning: Option<String>,
    ara_uid: Option<String>,
    ara_level: Timeline,
}

#[derive(Default)]
pub(super) struct Plan {
    pub tracks: Vec<Timeline>,
    pub warning: Option<String>,
    pub stream: Stream,
    pub ara_level: Timeline,
}

impl Input<'_> {
    pub(super) fn compile(
        self,
        p: &Project,
        routing: &Routing,
        rate: f64,
        range: Range<u64>,
        frame: u64,
        looping: bool,
        ara_uid: Option<&str>,
    ) -> Result<Plan, String> {
        if p.media.is_empty() || range.is_empty() {
            return Ok(Plan::default());
        }
        match self {
            Input::Preview(pool) => {
                if let Some(cache) = &pool.preview
                    && cache.rate == rate
                    && cache.sources == routing.sources
                    && cache.ara_uid.as_deref() == ara_uid
                    && cache.range.start <= range.start
                    && cache.range.end >= range.end
                    && (cache.warning.is_none() || range == cache.range)
                {
                    return Ok(Plan {
                        tracks: cache.tracks.clone(),
                        warning: cache.warning.clone(),
                        stream: Stream::default(),
                        ara_level: cache.ara_level.clone(),
                    });
                }
                pool.preview = None;
                let plan = Plan::compile(
                    p,
                    routing,
                    rate,
                    &range,
                    &pool.current,
                    None,
                    frame,
                    looping,
                    ara_uid,
                )?;
                // A seek gets its own producer, cursor and pages. Never lend
                // a window still visible to a previous graph to a new plan.
                if !plan.stream.enabled() {
                    pool.preview = Some(Preview {
                        rate,
                        range,
                        sources: routing.sources.clone(),
                        tracks: plan.tracks.clone(),
                        warning: plan.warning.clone(),
                        ara_uid: ara_uid.map(str::to_owned),
                        ara_level: plan.ara_level.clone(),
                    });
                }
                Ok(plan)
            }
            Input::Export(sources, progress) => Plan::compile(
                p,
                routing,
                rate,
                &range,
                sources,
                Some(progress),
                frame,
                false,
                ara_uid,
            ),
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
        frame: u64,
        looping: bool,
        ara_uid: Option<&str>,
    ) -> Result<Self, String> {
        let mut plan = Plan::default();
        let requirements = Requirements::new(p);
        let mut unsupported = None;
        let mut frames = 0u64;
        let mut tracks = Vec::new();
        let mut ara = Vec::new();
        for (i, track) in p.tracks.iter().enumerate() {
            let mut pending = Vec::new();
            if routing.sources[i] {
                for (index, clip) in track.clips.iter().enumerate() {
                    let Some((region, span)) = placement(p, clip, rate, range) else {
                        continue;
                    };
                    // Never let a dry copy of an enabled ARA clip reach either
                    // the sparse premix or the paged background producer.
                    let enabled = super::ara::enabled(region);
                    if enabled && ara_uid != Some(clip.uid.as_str()) {
                        let error = format!(
                            "Clip '{}' requires a ready, authorized ARA editor. Open it or bypass ARA.",
                            clip.uid
                        );
                        if progress.is_some() {
                            return Err(error);
                        }
                        unsupported.get_or_insert(error);
                        continue;
                    }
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
                    frames = frames.saturating_add(span.end - span.start);
                    let part = Part {
                        track: i,
                        through: span.end,
                        span,
                        index,
                        origin: p.frame_at(clip.start, rate),
                        loaded: (!enabled).then(|| loaded.clone()),
                    };
                    if enabled {
                        ara.push(part);
                    } else {
                        pending.push(part);
                    }
                }
            }
            // Keep the original summation order even when a partial export
            // cuts several overlapping placements at the same start frame.
            pending.sort_by(|a, b| {
                let (a, b) = (&track.clips[a.index], &track.clips[b.index]);
                a.start.total_cmp(&b.start).then_with(|| a.uid.cmp(&b.uid))
            });
            let mut through = 0;
            for part in &mut pending {
                through = through.max(part.span.end);
                part.through = through;
            }
            tracks.push(pending);
        }
        // This lane contains only placement gain and fades. It follows the
        // same page ownership, seek and loop rules as the ordinary premix.
        let has_ara = !ara.is_empty();
        if has_ara {
            tracks.push(ara);
        }
        if let Some(message) = unsupported {
            plan.warning = Some(match plan.warning {
                Some(other) => format!("{message} {other}"),
                None => message,
            });
        }
        if frames > PLAN_FRAMES {
            (plan.tracks, plan.stream) =
                Stream::start(p, tracks, rate, range.clone(), frame, looping, progress)?;
        } else {
            let mut mixer = Mixer::new(p, rate)?;
            for parts in &tracks {
                let runs = mixer.runs(parts, range, &|| {
                    if progress.is_some_and(Progress::cancelled) {
                        return Err("Export cancelled.".into());
                    }
                    Ok(())
                })?;
                plan.tracks.push(Timeline {
                    runs: runs.into(),
                    paged: None,
                });
            }
        }
        if has_ara {
            plan.ara_level = plan.tracks.pop().expect("prepared ARA level lane");
        }
        Ok(plan)
    }
}

struct Part {
    track: usize,
    span: Range<u64>,
    index: usize,
    origin: u64,
    // Only the ARA level lane has no local sample reader.
    loaded: Option<Arc<Loaded>>,
    // Prefix maximum lets a page skip earlier clips without skipping a
    // sustained placement that overlaps several later, shorter ones.
    through: u64,
}

struct Mixer<'a> {
    project: &'a Project,
    rate: f64,
    automation: process::Automation<'a>,
    readers: HashMap<&'a str, storage::Reader<'a>>,
}

impl<'a> Mixer<'a> {
    fn new(project: &'a Project, rate: f64) -> Result<Self, String> {
        Ok(Self {
            project,
            rate,
            automation: process::Automation::new(project)?,
            readers: HashMap::new(),
        })
    }

    fn runs(
        &mut self,
        parts: &'a [Part],
        range: &Range<u64>,
        check: &impl Fn() -> Result<(), String>,
    ) -> Result<Vec<Run>, String> {
        let mut runs = Vec::new();
        let first = parts.partition_point(|part| part.through <= range.start);
        let mut pending = &parts[first..];
        while let Some(head) = pending.first() {
            if head.span.start >= range.end {
                break;
            }
            let start = head.span.start.max(range.start);
            let mut end = head.span.end.min(range.end);
            let mut count = 1;
            while let Some(next) = pending.get(count)
                && next.span.start <= end
                && next.span.start < range.end
            {
                end = end.max(next.span.end.min(range.end));
                count += 1;
            }
            let len = (end - start) as usize;
            let mut frames = Vec::new();
            frames.try_reserve_exact(len).map_err(|e| e.to_string())?;
            frames.resize(len, [0.; 2]);
            let (overlap, rest) = pending.split_at(count);
            for part in overlap {
                let from = part.span.start.max(start);
                let to = part.span.end.min(end);
                if from >= to {
                    continue;
                }
                let clip = &self.project.tracks[part.track].clips[part.index];
                let region = clip.media.as_ref().ok_or("Missing media placement.")?;
                let reader = part.loaded.as_ref().map(|loaded| {
                    self.readers
                        .entry(&loaded.native.id)
                        .or_insert_with(|| loaded.reader())
                });
                self.automation.mix(
                    clip,
                    region,
                    reader,
                    self.rate,
                    from - part.origin,
                    &mut frames[(from - start) as usize..(to - start) as usize],
                    check,
                )?;
            }
            runs.push(Run { start, frames });
            pending = rest;
        }
        Ok(runs)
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
pub(super) struct Timeline {
    runs: Arc<[Run]>,
    paged: Option<stream::Track>,
}

impl Timeline {
    pub(super) fn is_empty(&self) -> bool {
        self.runs.is_empty() && self.paged.is_none()
    }

    pub(super) fn replayable(&self) -> bool {
        // Even a paged source is a read-only lookup. Only Playback advances
        // the window, after it has adopted or abandoned the helper's work.
        true
    }

    /// Absolute frame lookup needs no seek, loop or DSP-history reset. Runs
    /// never overlap, so at most one addition per output frame is possible.
    pub(super) fn mix(&self, at: u64, output: &mut [Stereo], mut active: bool) -> bool {
        if let Some(track) = &self.paged {
            return track.mix(at, output, active);
        }
        let end = at + output.len() as u64;
        let first = self.runs.partition_point(|run| run.end() <= at);
        for run in &self.runs[first..] {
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
