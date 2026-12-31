//! Two-pass export on the writer thread. Capture the exact post-mix frames
//! once, including tails. Never re-run a graph or ask a live source to repeat.
use super::{BLOCK, Stereo, wav::Progress};
use crate::model::{EXPORT_SAMPLE_RATES, loudness::ExportLoudness};
use std::{
    fs::File,
    io::{self, BufReader, BufWriter, Read, Seek, Write},
    sync::atomic::Ordering,
};

pub(in super::super) mod meter;
#[cfg(test)]
mod tests;

const BUFFER: usize = 64 * 1024;

/// One file, before sample quantization or compression. The caller must finish
/// the encoder and verify and publish its temporary output only after success.
pub(in super::super) struct Pcm<'a, F> {
    capture: Option<Box<Capture>>,
    total: u64,
    received: u64,
    progress: &'a Progress,
    encode: F,
}

impl<'a, F: FnMut(&[Stereo]) -> io::Result<()>> Pcm<'a, F> {
    pub(in super::super) fn new(
        settings: Option<ExportLoudness>,
        rate: u32,
        bits: u8,
        frames: u64,
        progress: &'a Progress,
        encode: F,
    ) -> io::Result<Self> {
        check_cancelled(progress)?;
        let capture = match settings {
            Some(settings) => Some(Box::new(Capture::new(settings, rate, bits, frames)?)),
            None => None,
        };
        Ok(Self {
            capture,
            total: frames,
            received: 0,
            progress,
            encode,
        })
    }

    pub(in super::super) fn write_block(&mut self, block: &[Stereo]) -> io::Result<()> {
        check_cancelled(self.progress)?;
        if block.len() as u64 > self.total - self.received {
            return Err(io::Error::other("Export exceeds the declared frame count."));
        }
        if let Some(capture) = &mut self.capture {
            for chunk in block.chunks(BLOCK) {
                check_cancelled(self.progress)?;
                capture.push(chunk)?;
            }
        } else {
            // Keep the original samples, block boundaries and progress on bypass.
            (self.encode)(block)?;
            self.progress
                .written
                .store(self.received + block.len() as u64, Ordering::Relaxed);
        }
        self.received += block.len() as u64;
        Ok(())
    }

    pub(in super::super) fn finish(mut self) -> io::Result<()> {
        check_cancelled(self.progress)?;
        if self.received != self.total {
            return Err(io::Error::other(
                "Export ended before the declared frame count.",
            ));
        }
        let Some(capture) = self.capture else {
            return Ok(());
        };
        let (mut source, gain) = capture.into_reader()?;
        let mut encoded = 0;
        let mut bytes = [[0u8; 4]; 2 * BLOCK];
        let mut block = [[0.; 2]; BLOCK];
        while encoded < self.total {
            check_cancelled(self.progress)?;
            let n = (self.total - encoded).min(BLOCK as u64) as usize;
            source.read_exact(bytes[..2 * n].as_flattened_mut())?;
            for (frame, samples) in block[..n].iter_mut().zip(bytes.as_chunks::<2>().0) {
                *frame = samples.map(|b| (f64::from(f32::from_le_bytes(b)) * gain) as f32);
            }
            check_cancelled(self.progress)?;
            (self.encode)(&block[..n])?;
            encoded += n as u64;
            self.progress.written.store(encoded, Ordering::Relaxed);
        }
        check_cancelled(self.progress)
    }
}

fn check_cancelled(progress: &Progress) -> io::Result<()> {
    if progress.cancelled() {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Export cancelled.",
        ));
    }
    Ok(())
}

struct Capture {
    settings: ExportLoudness,
    bits: u8,
    meter: meter::Meter,
    blocks: Vec<f64>,
    scratch: BufWriter<File>,
}

impl Capture {
    fn new(settings: ExportLoudness, rate: u32, bits: u8, frames: u64) -> io::Result<Self> {
        settings
            .validate_for_frames(frames)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        if !EXPORT_SAMPLE_RATES.contains(&rate) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Unsupported loudness sample rate.",
            ));
        }
        // At most one mean square per 100 ms. The frame limit bounds this
        // history to less than 2 MiB, even at the lowest export rate.
        let mut blocks = Vec::new();
        if settings.target_lufs.is_some() {
            blocks
                .try_reserve_exact((frames / u64::from(rate / 10)) as usize)
                .map_err(io::Error::other)?;
        }
        Ok(Self {
            settings,
            bits,
            meter: meter::Meter::new(rate),
            blocks,
            // Anonymous file, automatically removed on success, error or cancellation.
            scratch: BufWriter::with_capacity(BUFFER, tempfile::tempfile()?),
        })
    }

    fn push(&mut self, frames: &[Stereo]) -> io::Result<()> {
        for &frame in frames {
            if !frame.into_iter().all(f32::is_finite) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Cannot normalize non-finite export samples.",
                ));
            }
            if let Some(energy) = self.meter.push(frame)
                && self.settings.target_lufs.is_some()
            {
                self.blocks.push(energy);
            }
            for sample in frame {
                self.scratch.write_all(&sample.to_le_bytes())?;
            }
        }
        Ok(())
    }

    fn into_reader(self) -> io::Result<(BufReader<File>, f64)> {
        let mut file = self.scratch.into_inner().map_err(|e| e.into_error())?;
        file.rewind()?;
        // One shared gain preserves stereo balance. No complete or audible
        // windows means unity loudness gain, still subject to the peak bound.
        let requested = self
            .settings
            .target_lufs
            .zip(meter::integrated_lufs(&self.blocks))
            .map_or(1., |(target, measured)| {
                10f64.powf((target - measured) / 20.)
            });
        // Reserve one integer quantization step plus f32 rounding, amplified
        // by the largest FIR L1 norm. Lossy formats can change decoded peaks.
        let step = match self.bits {
            16 => 1. / 32768.,
            24 => 1. / 8388608.,
            _ => 0.,
        };
        let margin = (step + f64::from(f32::EPSILON)) * self.meter.peak_error_factor();
        let ceiling = 10f64.powf(self.settings.true_peak_dbtp.unwrap_or(0.) / 20.);
        let peak = self.meter.finish();
        let gain = if peak > 0. {
            requested.min((ceiling - margin) / peak)
        } else {
            1.
        };
        Ok((BufReader::with_capacity(BUFFER, file), gain))
    }
}
