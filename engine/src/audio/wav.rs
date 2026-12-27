//! Offline jobs own a frozen playback plan and never touch the audio device.
use super::{BLOCK, Playback, Project, Status, frame_at};
use crate::model::ExportStatus;
use cpal::FromSample;
use std::{
    io::{self, BufWriter, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread::{Builder, JoinHandle},
};
use tempfile::NamedTempFile;

const RATE: u32 = 48_000;
const FRAME_BYTES: u32 = 4;

#[derive(Default)]
pub(crate) struct Export {
    worker: Option<JoinHandle<io::Result<()>>>,
    written: Arc<AtomicU64>,
}

impl Export {
    pub(crate) fn running(&self) -> bool {
        self.worker.is_some()
    }

    pub(crate) fn poll(&mut self, state: &mut Status) {
        if let (Some(worker), Some(progress)) = (&self.worker, &mut state.export) {
            progress.written = self.written.load(Ordering::Relaxed);
            if worker.is_finished() {
                let result = self.worker.take().unwrap().join();
                progress.done = true;
                progress.error = match result {
                    Ok(Ok(())) => {
                        progress.written = progress.frames;
                        None
                    }
                    Ok(Err(e)) => Some(e.to_string()),
                    Err(_) => Some("The export worker stopped unexpectedly.".into()),
                };
            }
        }
    }
}

pub(crate) fn start_export(
    project: &Project,
    gain: f32,
    path: PathBuf,
) -> Result<(Export, ExportStatus), String> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
    {
        return Err("The destination must have a .wav extension.".into());
    }
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("The destination already exists. Choose a new file.".into());
    }
    let frames = frame_at(
        project.beats() * project.seconds_per_beat(),
        f64::from(RATE),
    );
    if frames > u64::from((u32::MAX - 36) / FRAME_BYTES) {
        return Err("The render would exceed the 4 GiB RIFF limit.".into());
    }
    let parent = path.parent().ok_or("Invalid export directory.")?;
    let mut temp = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    let progress = ExportStatus {
        path: path.to_string_lossy().into_owned(),
        frames,
        written: 0,
        done: false,
        error: None,
    };
    let state = Status {
        playing: true,
        master_gain: gain,
        ..Default::default()
    };
    let mut plan = Playback::project(project, &state, f64::from(RATE))?;
    let written = Arc::new(AtomicU64::new(0));
    let count = Arc::clone(&written);
    let worker = Builder::new()
        .name("velto-wav".into())
        .spawn(move || {
            render(&mut plan, &mut temp, &count)?;
            temp.as_file().sync_all()?;
            temp.persist_noclobber(path).map_err(|e| e.error)?;
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    Ok((
        Export {
            worker: Some(worker),
            written,
        },
        progress,
    ))
}

pub(super) fn render(plan: &mut Playback, output: impl Write, count: &AtomicU64) -> io::Result<()> {
    let mut out = BufWriter::with_capacity(64 * 1024, output);
    let size = plan.length as u32 * FRAME_BYTES;
    out.write_all(b"RIFF")?;
    out.write_all(&(36 + size).to_le_bytes())?;
    out.write_all(b"WAVEfmt ")?;
    out.write_all(&16u32.to_le_bytes())?;
    out.write_all(&1u16.to_le_bytes())?; // Linear PCM
    out.write_all(&2u16.to_le_bytes())?; // Stereo
    out.write_all(&RATE.to_le_bytes())?;
    out.write_all(&(RATE * FRAME_BYTES).to_le_bytes())?;
    out.write_all(&(FRAME_BYTES as u16).to_le_bytes())?;
    out.write_all(&16u16.to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&size.to_le_bytes())?;
    let mut block = [[0.; 2]; BLOCK];
    while plan.playing {
        let frames = (plan.length - plan.frame).min(BLOCK as u64) as usize;
        plan.render(f64::from(RATE), &mut block[..frames]);
        for samples in &block[..frames] {
            for &sample in samples {
                out.write_all(&i16::from_sample_(sample).to_le_bytes())?;
            }
        }
        count.store(plan.frame, Ordering::Relaxed);
    }
    out.flush()
}
