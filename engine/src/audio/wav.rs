//! Offline WAV rendering uses absolute project time and never opens a device.
use super::{BLOCK, Playback, Project, Status, frame_at};
use crate::model::ExportJob;
use cpal::FromSample;
use std::{
    io::{self, BufWriter, Write},
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use tempfile::NamedTempFile;

const FRAME_BYTES: u32 = 4;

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
    if !matches!(rate, 44100 | 48000 | 96000) {
        return Err("Choose 44100, 48000 or 96000 Hz.".into());
    }
    if !(0.0..=p.beats()).contains(&end) || !(0.0..end).contains(&start) {
        return Err("Export beats must be increasing and within the project.".into());
    }
    let at = |beat| frame_at(beat * p.seconds_per_beat(), f64::from(rate));
    let first = at(start);
    let frames = at(end) - first;
    if frames == 0 || frames > u64::from((u32::MAX - 36) / FRAME_BYTES) {
        return Err("The range must contain at least one frame and fit a 4 GiB RIFF file.".into());
    }
    Ok((first, frames))
}

/// Resolve audibility on the original graph before disconnecting a strip.
/// A downstream bus may pass the selected signal but never adds its own clips.
pub(crate) fn isolate(p: &mut Project, id: &str, through_master: bool) -> Result<(), String> {
    let target = p
        .tracks
        .iter()
        .position(|t| t.id == id)
        .ok_or("Unknown export source.")?;
    let routing = p.routing().map_err(|(_, message)| message)?;
    let mut feeds_target = vec![false; p.tracks.len()];
    for &i in routing.order.iter().rev() {
        feeds_target[i] = i == target || routing.outputs[i].is_some_and(|j| feeds_target[j]);
        let track = &mut p.tracks[i];
        if !feeds_target[i] || !routing.sources[i] {
            track.clips.clear();
        }
        // The original solo mask has already been applied to source clips.
        track.solo = false;
    }
    if !through_master {
        p.tracks[target].output = None;
    }
    Ok(())
}

pub(crate) fn write_file(source: &str, job: &ExportJob, progress: &Progress) -> Result<(), String> {
    let path = Path::new(&job.path);
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("The destination already exists. Choose a new file.".into());
    }
    let parent = path.parent().ok_or("Invalid export directory.")?;
    let mut temp = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    let mut project = crate::format::parse(source)?;
    if let Some(id) = &job.source {
        isolate(&mut project, id, job.through_master)?;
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
    let mut plan = Playback::project(&project, &state, f64::from(job.sample_rate))?;
    if plan.frame != job.first_frame || plan.frame + job.frames > plan.length {
        return Err("Export bounds disagree with the frozen project.".into());
    }
    plan.loop_end = plan.frame + job.frames;
    render(&mut plan, &mut temp, job.sample_rate, progress).map_err(|e| e.to_string())?;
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
    progress: &Progress,
) -> io::Result<()> {
    let mut out = BufWriter::with_capacity(64 * 1024, output);
    let first = plan.frame;
    let size = (plan.loop_end - first) as u32 * FRAME_BYTES;
    out.write_all(b"RIFF")?;
    out.write_all(&(36 + size).to_le_bytes())?;
    out.write_all(b"WAVEfmt ")?;
    out.write_all(&16u32.to_le_bytes())?;
    out.write_all(&1u16.to_le_bytes())?; // Linear PCM
    out.write_all(&2u16.to_le_bytes())?; // Stereo
    out.write_all(&rate.to_le_bytes())?;
    out.write_all(&(rate * FRAME_BYTES).to_le_bytes())?;
    out.write_all(&(FRAME_BYTES as u16).to_le_bytes())?;
    out.write_all(&16u16.to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&size.to_le_bytes())?;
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
        for samples in &block[..frames] {
            for &sample in samples {
                out.write_all(&i16::from_sample_(sample).to_le_bytes())?;
            }
        }
        progress
            .written
            .store(plan.frame - first, Ordering::Relaxed);
    }
    out.flush()
}
