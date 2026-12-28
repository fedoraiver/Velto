//! Offline rendering uses absolute project time and never opens a device.
use super::{BLOCK, Playback, Project, Status, export_format::FileSpec};
use crate::model::{EXPORT_SAMPLE_RATES, ExportFormat, ExportJob, Routing};
use crate::plugins::host::{
    Hosts,
    offline::{self, Frozen},
};
use std::{
    io::{self, BufWriter, Write},
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use tempfile::NamedTempFile;

#[derive(Default)]
pub(crate) struct Progress {
    pub written: AtomicU64,
    closed: std::sync::Arc<AtomicBool>,
}

impl Progress {
    // Cancellation and publication compete for the same transition. Once
    // publication wins, the session cannot promise that no file will appear.
    pub(crate) fn cancel(&self) -> bool {
        !self.closed.swap(true, Ordering::Relaxed)
    }

    pub(crate) fn cancelled(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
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
) -> Result<(), String> {
    write_hosted(source, job, progress, media, None)
}

pub(crate) fn write_hosted(
    source: &str,
    job: &ExportJob,
    progress: &Progress,
    media: &super::media::Snapshot,
    frozen: Option<&Frozen>,
) -> Result<(), String> {
    let path = Path::new(&job.path);
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("The destination already exists. Choose a new file.".into());
    }
    let parent = path.parent().ok_or("Invalid export directory.")?;
    let mut temp = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    let (mut project, states) = crate::format::parse_with_states(source)?;
    let mut workers = Hosts::default();
    let mut hosted = None;
    if let Some(selection) = &job.consolidation {
        crate::media::isolate_clips(
            &mut project,
            &selection.clips,
            job.start,
            job.end,
            job.sample_rate,
        )?;
        if frozen.is_some() {
            return Err("Consolidation cannot use a hosted processor.".into());
        }
    } else if let Some(frozen) = frozen {
        let (hosts, plan) = frozen.prepare(&project, &states, job, progress.closed.clone())?;
        workers = hosts;
        project = plan.project.clone();
        hosted = Some(plan);
    } else if !offline::required(&project, &offline::routing(&project, job)?)?.is_empty() {
        return Err("Missing separate plugin export approval".into());
    }
    let routing = if let Some(id) = &job.source {
        isolate(&mut project, id, job.through_master)?
    } else {
        project.routing().map_err(|(_, message)| message)?
    };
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
    let (first, frames) = frame_range(&project, job.start, job.end, job.sample_rate)?;
    if first != job.first_frame
        || job.frames != frames + u64::from(job.tail_frames)
        || job.tail_frames > 30 * job.sample_rate
    {
        return Err("Export bounds disagree with the frozen project.".into());
    }
    let end = first + frames;
    let mut plan = Playback::compiled(
        &project,
        &state,
        f64::from(job.sample_rate),
        routing,
        Some(end),
        super::media::Input::Export(media, progress),
        hosted.is_some(),
    )?;
    if plan.frame != job.first_frame || end > plan.length || job.frames == 0 {
        return Err("Export bounds disagree with the frozen project.".into());
    }
    if let Some(hosted) = hosted {
        plan.graph.attach(hosted, &state, job.sample_rate.into());
    }
    render_range(
        &mut plan,
        &mut temp,
        job.sample_rate,
        job.format,
        job.bit_depth,
        progress,
        job.tail_frames,
        &mut workers,
    )
    .map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    workers.verify_export(true)?;
    progress.begin_publication()?;
    temp.persist_noclobber(path)
        .map_err(|e| e.error.to_string())?;
    Ok(())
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
        progress,
        0,
        &mut Hosts::default(),
    )
}

fn render_range(
    plan: &mut Playback,
    output: impl Write,
    rate: u32,
    format: ExportFormat,
    bits: u8,
    progress: &Progress,
    tail: u32,
    workers: &mut Hosts,
) -> io::Result<()> {
    let mut out = BufWriter::with_capacity(64 * 1024, output);
    let total = plan.loop_end - plan.frame + u64::from(tail);
    let spec = FileSpec::new(format, bits, total)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    spec.header(&mut out, rate)?;
    let mut block = [[0.; 2]; BLOCK];
    let mut written = 0;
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
            plan.render(rate.into(), &mut block[..n]);
            workers.verify_export(false).map_err(io::Error::other)?;
            continue;
        }
        let frames = if plan.playing {
            let n = (plan.loop_end - plan.frame).min(BLOCK as u64) as usize;
            plan.render(rate.into(), &mut block[..n]);
            n
        } else {
            let n = (total - written).min(BLOCK as u64) as usize;
            plan.graph.render(None, rate.into(), &mut block[..n], None);
            n
        };
        workers.verify_export(false).map_err(io::Error::other)?;
        spec.write_block(&mut out, &block[..frames])?;
        written += frames as u64;
        progress.written.store(written, Ordering::Relaxed);
    }
    out.flush()
}
