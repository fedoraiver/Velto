//! The control thread is the sole consumer and file owner. The input callback
//! only sees the second preallocated ring, independent of the monitor.
use super::{CaptureTiming, Session, Window, Writer};
use crate::{
    audio::{capture::RecordingInput, export_format::FileSpec},
    model::ExportFormat,
};
use ringbuf::traits::{Consumer, Observer};
use std::io::{self, BufWriter, Seek, Write};
use std::sync::atomic::Ordering::Relaxed;
use tempfile::NamedTempFile;

struct Wave {
    input: RecordingInput,
    output: BufWriter<NamedTempFile>,
    spec: FileSpec,
    rate: u32,
}

fn layout(frames: u64) -> io::Result<FileSpec> {
    FileSpec::new(ExportFormat::Wav, 32, frames).map_err(io::Error::other)
}

pub(super) fn open(
    session: &mut Session,
    rate: u32,
    window: Window,
) -> io::Result<Box<dyn Writer>> {
    let spec = layout(window.keep)?;
    let capture = session
        .capture
        .as_mut()
        .ok_or_else(|| io::Error::other("Input unavailable."))?;
    let temp = NamedTempFile::new_in(session.path.parent().unwrap())?;
    let mut output = BufWriter::with_capacity(64 * 1024, temp);
    spec.header(&mut output, rate)?;
    output.flush()?;
    let feed = &mut capture.feeds[1];
    let input = feed.record((rate as usize).max(131072), window.skip + window.keep);
    Ok(Box::new(Wave {
        input,
        output,
        spec,
        rate,
    }))
}

impl Writer for Wave {
    fn timing(&mut self) -> CaptureTiming {
        *self.input.timing.read()
    }

    fn pending(&self) -> usize {
        self.input.frames.occupied_len()
    }

    fn dropped(&self) -> u64 {
        self.input.drops.load(Relaxed)
    }

    fn consume(&mut self, skip: usize, mut keep: usize) -> io::Result<()> {
        self.input.frames.skip(skip);
        let mut block = [[0.; 2]; 1024];
        while keep != 0 {
            let count = keep.min(block.len());
            if self.input.frames.pop_slice(&mut block[..count]) != count {
                return Err(io::Error::other("The input queue ended unexpectedly."));
            }
            self.spec.write_block(&mut self.output, &block[..count])?;
            keep -= count;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>, frames: u64) -> io::Result<NamedTempFile> {
        self.output.rewind()?;
        layout(frames)?.header(&mut self.output, self.rate)?;
        let file = self.output.into_inner().map_err(|e| e.into_error())?;
        file.as_file().sync_all()?;
        Ok(file)
    }
}
