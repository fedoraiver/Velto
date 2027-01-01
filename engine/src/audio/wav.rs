//! Offline rendering uses absolute project time and never opens a device.
use super::{BLOCK, Playback, Project, Status, export_format::FileSpec, media::Loaded};
use crate::model::{
    EXPORT_SAMPLE_RATES, ExportFormat, ExportJob, Routing, loudness::ExportLoudness, media::Source,
};
use crate::plugins::host::{
    Hosts,
    offline::{self, Frozen},
};
use std::{
    fs::File,
    io::{self, BufWriter, Write},
    path::Path,
    sync::Arc,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use tempfile::NamedTempFile;

/// The worker never opens a package member. Keep the exact bytes written to
/// the external WAV and its handle until the session verifies publication.
pub(crate) enum FreezeTarget {
    Package(Vec<u8>),
    Consolidated { file: File, bytes: Vec<u8> },
}

pub(crate) struct FreezeOutput {
    pub target: FreezeTarget,
    pub loaded: Arc<Loaded>,
}

pub(crate) type Output = Result<Option<FreezeOutput>, String>;

pub(crate) fn freeze_source(job: &ExportJob) -> Option<Source> {
    let selection = job.consolidation.as_ref()?;
    if let Some(track) = &selection.freeze_track {
        let nonce = selection.media_id.strip_prefix("frozen_")?;
        if job.source.as_ref() != Some(track)
            || job.through_master
            || job.tail_frames != 0
            || job.format != ExportFormat::Wav
            || job.bit_depth != 32
            || job.path != selection.media_path
            || job.path != format!("Media/freeze_{nonce}.wav")
            || !crate::package::freeze_path(&job.path)
        {
            return None;
        }
    }
    // Use the submitted project, even if the active project has changed.
    if selection.freeze_track.is_none()
        && !Path::new(&job.project)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("veltopack"))
    {
        return None;
    }
    Some(Source {
        id: selection.media_id.clone(),
        path: selection.media_path.clone(),
        duration_seconds: Some(job.frames as f64 / f64::from(job.sample_rate)),
        frames: Some(job.frames),
        sample_rate: Some(job.sample_rate),
        line: 0,
    })
}

#[derive(Default)]
pub(crate) struct Progress {
    pub written: AtomicU64,
    pub package_freeze: bool,
    closed: std::sync::Arc<AtomicBool>,
}

impl Progress {
    // The encoder can still fail while flushing its last buffered block.
    pub(super) fn record_encoded(&self, written: u64, total: u64) {
        if written < total {
            self.written.store(written, Ordering::Relaxed);
        }
    }

    pub(super) fn finish_encoding(&self, total: u64, result: io::Result<()>) -> io::Result<()> {
        result?;
        if self.cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Export cancelled.",
            ));
        }
        self.written.store(total, Ordering::Relaxed);
        Ok(())
    }

    // Cancellation and publication compete for the same transition. Once
    // publication wins, the session cannot promise that no file will appear.
    pub(crate) fn cancel(&self) -> bool {
        !self.closed.swap(true, Ordering::Relaxed)
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    pub(super) fn cancellation(&self) -> Arc<AtomicBool> {
        self.closed.clone()
    }

    pub(crate) fn begin_publication(&self) -> Result<(), String> {
        if self.closed.swap(true, Ordering::Relaxed) {
            return Err("Export cancelled.".into());
        }
        Ok(())
    }
}

pub(crate) fn frame_range(
    p: &Project,
    start: f64,
    end: f64,
    rate: u32,
) -> Result<(u64, u64), String> {
    if !EXPORT_SAMPLE_RATES.contains(&rate) {
        return Err("Choose 44100, 48000 or 96000 Hz.".into());
    }
    if !(0.0..=p.beats()).contains(&end) || !(0.0..end).contains(&start) {
        return Err("Export beats must be increasing and within the project.".into());
    }
    let at = |beat| p.frame_at(beat, f64::from(rate));
    let first = at(start);
    let frames = at(end) - first;
    if frames == 0 {
        return Err("The range must contain at least one frame.".into());
    }
    Ok((first, frames))
}

/// Resolve audibility on the original graph before disconnecting a strip.
/// A downstream bus may pass the selected signal but never adds its own clips.
pub(crate) fn isolate(p: &mut Project, id: &str, through_master: bool) -> Result<Routing, String> {
    let target = p
        .tracks
        .iter()
        .position(|t| t.id == id)
        .ok_or("Unknown export source.")?;
    let mut routing = p.routing().map_err(|(_, message)| message)?;
    routing.isolate(&p.tracks, target, through_master);
    for (i, track) in p.tracks.iter_mut().enumerate() {
        if !routing.sources[i] {
            track.clips.clear();
        }
        // The original solo mask has already been applied to source clips.
        track.solo = false;
    }
    if !through_master {
        p.tracks[target].output = None;
    }
    Ok(routing)
}

pub(crate) fn write_file(
    source: &str,
    job: &ExportJob,
    progress: &Progress,
    media: &super::media::Snapshot,
) -> Output {
    write_hosted(source, job, progress, media, None, None)
}

pub(crate) fn write_hosted(
    source: &str,
    job: &ExportJob,
    progress: &Progress,
    media: &super::media::Snapshot,
    frozen: Option<&Frozen>,
    ara: Option<&super::ara::Frozen>,
) -> Output {
    if progress.cancelled() {
        return Err("Export cancelled.".into());
    }
    let freeze = job
        .consolidation
        .as_ref()
        .is_some_and(|selection| selection.freeze_track.is_some());
    let member = freeze_source(job);
    if freeze != progress.package_freeze || (freeze && member.is_none()) {
        return Err("Inconsistent package freeze request.".into());
    }
    if let Some(settings) = job.loudness {
        if job.consolidation.is_some() || progress.package_freeze {
            return Err("Loudness processing is limited to mix and stem exports.".into());
        }
        settings.validate_for_frames(job.frames)?;
    }
    let path = Path::new(&job.path);
    let mut temp = if progress.package_freeze {
        None
    } else {
        if path.try_exists().map_err(|e| e.to_string())? {
            return Err("The destination already exists. Choose a new file.".into());
        }
        let parent = path.parent().ok_or("Invalid export directory.")?;
        Some(NamedTempFile::new_in(parent).map_err(|e| e.to_string())?)
    };
    let (mut project, states) = match ara {
        Some(clip) => crate::format::parse_document(source, clip.project_id()?)?,
        None => crate::format::parse_with_states(source)?,
    };
    if let Some(selection) = &job.consolidation {
        crate::media::isolate_selection(
            &mut project,
            selection,
            job.start,
            job.end,
            job.sample_rate,
        )?;
        if !freeze && frozen.is_some() {
            return Err("Consolidation cannot use a hosted processor.".into());
        }
    }
    // Reject inconsistent input bounds before prompting or starting a worker.
    let (first, frames) = frame_range(&project, job.start, job.end, job.sample_rate)?;
    if first != job.first_frame
        || job.frames != frames + u64::from(job.tail_frames)
        || job.tail_frames > 30 * job.sample_rate
    {
        return Err("Export bounds disagree with the frozen project.".into());
    }
    let end = first + frames;
    let approved = super::ara::authorize(ara, &project, job, first..end, media, progress)?;
    if progress.cancelled() {
        return Err("Export cancelled.".into());
    }
    let (mut workers, mut hosted) = if let Some(frozen) = frozen {
        let (hosts, plan) = frozen.prepare(&project, &states, job, progress.cancellation())?;
        (hosts, Some(plan))
    } else {
        (Hosts::default(), None)
    };
    // The offline plan already owns its latency-adjusted project. Isolate
    // that copy so the compiler and plugin clock share the same snapshot.
    let target = hosted
        .as_mut()
        .map_or(&mut project, |plan| &mut plan.project);
    let routing = if let Some(id) = &job.source {
        isolate(target, id, job.through_master)?
    } else {
        target.routing().map_err(|(_, message)| message)?
    };
    let render_project = hosted.as_ref().map_or(&project, |plan| &plan.project);
    if hosted.is_none() && !offline::required(render_project, &routing)?.is_empty() {
        return Err("Missing separate plugin export approval".into());
    }
    let state = Status {
        playing: true,
        beat: job.start,
        master_gain: if job.through_master {
            job.master_gain
        } else {
            0.
        },
        ..Default::default()
    };
    let mut clip_worker = approved.map(|clip| clip.launch(progress)).transpose()?;
    let mut plan = Playback::compiled(
        render_project,
        &state,
        f64::from(job.sample_rate),
        routing,
        Some(end),
        super::media::Input::Export(media, progress),
        hosted.as_ref(),
        clip_worker.as_ref(),
        None,
    )?;
    drop(project);
    drop(states);
    if plan.frame != job.first_frame || end > plan.length || job.frames == 0 {
        return Err("Export bounds disagree with the frozen project.".into());
    }
    if let Some(hosted) = hosted {
        plan.graph.attach(hosted, &state, job.sample_rate.into());
    }
    if freeze {
        plan.graph.prepare_freeze()?;
    }
    let mut bytes = Vec::new();
    let output: &mut dyn Write = if member.is_some() {
        let size = FileSpec::new(job.format, job.bit_depth, job.frames)?.file_bytes();
        if size > crate::media::access::MAX_BYTES {
            return Err("Package WAV exceeds the 256 MiB media preparation limit.".into());
        }
        bytes
            .try_reserve_exact(size as usize)
            .map_err(|e| e.to_string())?;
        &mut bytes
    } else {
        temp.as_mut().ok_or("Expected a package freeze job.")?
    };
    render_range(
        &mut plan,
        output,
        job.sample_rate,
        job.format,
        job.bit_depth,
        job.loudness,
        progress,
        job.tail_frames,
        &mut workers,
        clip_worker.as_ref(),
    )
    .map_err(|e| e.to_string())?;
    let loaded = member
        .map(|source| Loaded::from_freeze(source, &bytes))
        .transpose()?;
    publish(job, progress, temp, bytes, loaded, || {
        workers.verify_export(true)?;
        if let Some(worker) = &mut clip_worker {
            worker.verify()?;
        }
        Ok(())
    })
}

pub(crate) fn publish(
    job: &ExportJob,
    progress: &Progress,
    mut temp: Option<NamedTempFile>,
    bytes: Vec<u8>,
    loaded: Option<Arc<Loaded>>,
    verify: impl FnOnce() -> Result<(), String>,
) -> Output {
    if progress.cancelled() {
        return Err("Export cancelled.".into());
    }
    if let Some(temp) = &mut temp {
        // Ordinary exports have already streamed directly into the file.
        if loaded.is_some() {
            temp.write_all(&bytes).map_err(|e| e.to_string())?;
        }
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
    }
    verify()?;
    progress.begin_publication()?;
    let target = match temp {
        Some(temp) => {
            let path = Path::new(&job.path);
            let file = temp
                .persist_noclobber(path)
                .map_err(|e| e.error.to_string())?;
            if loaded.is_none() {
                if job.consolidation.is_some() {
                    crate::media::access::check_published(&file, path)
                        .map_err(|e| e.to_string())?;
                }
                return Ok(None);
            }
            FreezeTarget::Consolidated { file, bytes }
        }
        None => FreezeTarget::Package(bytes),
    };
    Ok(loaded.map(|loaded| FreezeOutput { target, loaded }))
}

#[cfg(test)]
pub(super) fn render(
    plan: &mut Playback,
    output: impl Write,
    rate: u32,
    format: ExportFormat,
    bits: u8,
    progress: &Progress,
) -> io::Result<()> {
    render_range(
        plan,
        output,
        rate,
        format,
        bits,
        None,
        progress,
        0,
        &mut Hosts::default(),
        None,
    )
}

fn render_range(
    plan: &mut Playback,
    output: impl Write,
    rate: u32,
    format: ExportFormat,
    bits: u8,
    loudness: Option<ExportLoudness>,
    progress: &Progress,
    tail: u32,
    workers: &mut Hosts,
    clip_worker: Option<&crate::plugins::host::ara::Worker>,
) -> io::Result<()> {
    let mut out = BufWriter::with_capacity(64 * 1024, output);
    let total = plan.loop_end - plan.frame + u64::from(tail);
    let spec = FileSpec::new(format, bits, total)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    spec.header(&mut out, rate)?;
    let mut pcm = super::loudness::Pcm::new(loudness, rate, bits, total, progress, |block| {
        spec.write_block(&mut out, block)
    })?;
    let mut block = [[0.; 2]; BLOCK];
    let mut written = 0;
    let mut verify = || {
        if clip_worker.is_some_and(|worker| worker.latency_frames().is_none()) {
            return Err(io::Error::other("ARA export processing failed."));
        }
        workers.verify_export(false).map_err(io::Error::other)
    };
    while written < total {
        if progress.cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Export cancelled.",
            ));
        }
        // Attach before priming. Only native latency and routed delay need
        // trimming, as the export thread waits for each worker's exact reply.
        if plan.priming > 0 {
            let n = plan.priming.min(BLOCK);
            plan.media_stream
                .wait(plan.input_frame, n)
                .map_err(io::Error::other)?;
            plan.render(rate.into(), &mut block[..n]);
            plan.media_stream.check().map_err(io::Error::other)?;
            verify()?;
            continue;
        }
        let frames = if plan.playing {
            let n = (plan.loop_end - plan.frame).min(BLOCK as u64) as usize;
            plan.media_stream
                .wait(plan.input_frame, n)
                .map_err(io::Error::other)?;
            plan.render(rate.into(), &mut block[..n]);
            plan.media_stream.check().map_err(io::Error::other)?;
            n
        } else {
            let n = (total - written).min(BLOCK as u64) as usize;
            plan.graph.render(None, rate.into(), &mut block[..n], None);
            n
        };
        verify()?;
        pcm.write_block(&block[..frames])?;
        written += frames as u64;
    }
    pcm.finish()?;
    progress.finish_encoding(total, out.flush())
}
