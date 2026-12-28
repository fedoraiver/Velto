//! Offline rendering uses absolute project time and never opens a device.
use super::{BLOCK, Playback, Project, Status, export_format::FileSpec};
use crate::model::{EXPORT_SAMPLE_RATES, ExportFormat, ExportJob, Routing};
use std::{
    io::{self, BufWriter, Write},
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use tempfile::NamedTempFile;

#[derive(Default)]
pub(crate) struct Progress {
    pub written: AtomicU64,
    closed: AtomicBool,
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
    let path = Path::new(&job.path);
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("The destination already exists. Choose a new file.".into());
    }
    let parent = path.parent().ok_or("Invalid export directory.")?;
    let mut temp = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    let mut project = crate::format::parse(source)?;
    if let Some(selection) = &job.consolidation {
        crate::media::isolate_clips(
            &mut project,
            &selection.clips,
            job.start,
            job.end,
            job.sample_rate,
        )?;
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
    let end = job
        .first_frame
        .checked_add(job.frames)
        .ok_or("Export bounds disagree with the frozen project.")?;
    let mut plan = Playback::routed(
        &project,
        &state,
        f64::from(job.sample_rate),
        routing,
        Some(end),
        super::media::Input::Export(media, progress),
    )?;
    if plan.frame != job.first_frame || end > plan.length || job.frames == 0 {
        return Err("Export bounds disagree with the frozen project.".into());
    }
    render(
        &mut plan,
        &mut temp,
        job.sample_rate,
        job.format,
        job.bit_depth,
        progress,
    )
    .map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    progress.begin_publication()?;
    temp.persist_noclobber(path)
        .map_err(|e| e.error.to_string())?;
    Ok(())
}

pub(super) fn render(
    plan: &mut Playback,
    output: impl Write,
    rate: u32,
    format: ExportFormat,
    bits: u8,
    progress: &Progress,
) -> io::Result<()> {
    let mut out = BufWriter::with_capacity(64 * 1024, output);
    let first = plan.frame;
    let spec = FileSpec::new(format, bits, plan.loop_end - first)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    spec.header(&mut out, rate)?;
    let mut block = [[0.; 2]; BLOCK];
    while plan.playing {
        if progress.cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Export cancelled.",
            ));
        }
        let frames = (plan.loop_end - plan.frame).min(BLOCK as u64) as usize;
        plan.render(f64::from(rate), &mut block[..frames]);
        spec.write_block(&mut out, &block[..frames])?;
        progress
            .written
            .store(plan.frame - first, Ordering::Relaxed);
    }
    out.flush()
}
