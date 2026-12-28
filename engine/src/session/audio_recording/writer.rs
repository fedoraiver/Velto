//! The control thread is the sole consumer and file owner. The input callback
//! only sees the second preallocated ring, independent of the monitor.
use super::{Session, Writer};
use crate::{audio::export_format::FileSpec, model::ExportFormat};
use ringbuf::{
    HeapCons,
    traits::{Consumer, Observer},
};
use std::{
    io::{self, BufWriter, Seek, Write},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};
use tempfile::NamedTempFile;

struct Wave {
    input: HeapCons<[f32; 2]>,
    drops: Arc<AtomicU64>,
    initial: u64,
    output: BufWriter<NamedTempFile>,
    spec: FileSpec,
    rate: u32,
}

fn layout(frames: u64) -> io::Result<FileSpec> {
    FileSpec::new(ExportFormat::Wav, 32, frames).map_err(io::Error::other)
}

pub(super) fn open(session: &mut Session, rate: u32, limit: u64) -> io::Result<Box<dyn Writer>> {
    let spec = layout(limit)?;
    let capture = session
        .capture
        .as_mut()
        .ok_or_else(|| io::Error::other("Input unavailable."))?;
    let temp = NamedTempFile::new_in(session.path.parent().unwrap())?;
    let mut output = BufWriter::with_capacity(64 * 1024, temp);
    spec.header(&mut output, rate)?;
    output.flush()?;
    let feed = &mut capture.feeds[1];
    let initial = feed.drops.load(Relaxed);
    let input = feed.subscribe((rate as usize).max(131072));
    Ok(Box::new(Wave {
        input,
        drops: feed.drops.clone(),
        initial,
        output,
        spec,
        rate,
    }))
}

impl Writer for Wave {
    fn pending(&self) -> usize {
        self.input.occupied_len()
    }

    fn dropped(&self) -> u64 {
        self.drops.load(Relaxed).wrapping_sub(self.initial)
    }

    fn consume(&mut self, skip: usize, mut keep: usize) -> io::Result<()> {
        self.input.skip(skip);
        let mut block = [[0.; 2]; 1024];
        while keep != 0 {
            let count = keep.min(block.len());
            if self.input.pop_slice(&mut block[..count]) != count {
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
