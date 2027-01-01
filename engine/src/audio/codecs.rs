//! Final stereo encoding for export workers. Callers own cancellation, progress
//! and publication. All input is floating-point PCM, including the graph tail.
use super::export_format::FileSpec;
use crate::model::ExportFormat;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};

mod aac;
mod flac;
mod mp3;
#[cfg(test)]
mod tests;
mod vorbis;

/// The worker supplies an empty, unpublished file or a package buffer. MP3 and
/// FLAC need the final packet counts and checksums before sealing the header.
pub(in super::super) trait Output: Write + Seek {}
impl<W: Write + Seek + ?Sized> Output for W {}

/// Run before allocating job IDs. Only uncompressed files have a known size.
pub(in super::super) fn validate(
    format: ExportFormat,
    bits: u8,
    rate: u32,
    frames: u64,
) -> Result<Option<FileSpec>, &'static str> {
    if !format.sample_rates().contains(&rate) {
        return Err(if format == ExportFormat::Mp3 {
            "MP3 requires 44100 or 48000 Hz."
        } else {
            "Choose 44100, 48000 or 96000 Hz."
        });
    }
    match format {
        ExportFormat::Wav | ExportFormat::Aiff => {
            return FileSpec::new(format, bits, frames).map(Some);
        }
        ExportFormat::Flac => {
            if !format.bit_depths().contains(&bits) {
                return Err("FLAC requires 16 or 24-bit PCM.");
            }
            if frames >= 1 << 36 || usize::try_from(frames).is_err() {
                return Err("The frame count exceeds the FLAC sample limit.");
            }
        }
        _ if !format.bit_depths().contains(&bits) => {
            return Err("Omit bit_depth or leave it at 16 for lossy exports.");
        }
        ExportFormat::Mp3 if !mp3::fits(rate, frames) => {
            return Err("The MP3 export exceeds the 4 GiB Info tag limit.");
        }
        _ => {}
    }
    if frames == 0 || frames > i64::MAX as u64 {
        return Err("Choose a non-empty export range within the codec frame limit.");
    }
    Ok(None)
}

pub(in super::super) struct Encoder<W: Write> {
    container: Container<BufWriter<W>>,
    frames: u64,
    remaining: u64,
}

enum Container<W: Write> {
    Pcm(FileSpec, W),
    Mp3(Box<mp3::Mp3>, W),
    Flac(Box<flac::Flac>, W),
    Vorbis(vorbis::Vorbis<W>),
    Aac(Box<aac::Aac>, W),
}

impl<W: Output> Encoder<W> {
    pub(in super::super) fn new(
        mut output: W,
        format: ExportFormat,
        bits: u8,
        rate: u32,
        frames: u64,
    ) -> io::Result<Self> {
        let spec = validate(format, bits, rate, frames)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        if output.seek(SeekFrom::End(0))? != 0 {
            return Err(io::Error::other("Export requires an empty staging file."));
        }
        let mut out = BufWriter::with_capacity(64 * 1024, output);
        let container = match format {
            ExportFormat::Wav | ExportFormat::Aiff => {
                let spec = spec.expect("PCM validation returns a file layout");
                spec.header(&mut out, rate)?;
                Container::Pcm(spec, out)
            }
            ExportFormat::Mp3 => Container::Mp3(Box::new(mp3::Mp3::new(rate)), out),
            ExportFormat::Flac => {
                Container::Flac(Box::new(flac::Flac::new(&mut out, rate, bits)?), out)
            }
            ExportFormat::OggVorbis => Container::Vorbis(vorbis::Vorbis::new(out, rate)?),
            ExportFormat::Aac => Container::Aac(Box::new(aac::Aac::new(rate)?), out),
        };
        Ok(Self {
            container,
            frames,
            remaining: frames,
        })
    }

    pub(in super::super) fn write_block(&mut self, block: &[[f32; 2]]) -> io::Result<()> {
        if block.is_empty() {
            return Ok(());
        }
        if block.len() as u64 > self.remaining {
            return Err(invalid("Input exceeds the declared export length."));
        }
        if !block.iter().flatten().all(|s| s.is_finite()) {
            return Err(invalid("Cannot encode non-finite audio samples."));
        }
        match &mut self.container {
            Container::Pcm(spec, out) => spec.write_block(out, block)?,
            Container::Mp3(codec, out) => codec.write(out, block)?,
            Container::Flac(codec, out) => codec.write(out, block)?,
            Container::Vorbis(codec) => codec.write(block)?,
            Container::Aac(codec, out) => codec.write(out, block)?,
        }
        self.remaining -= block.len() as u64;
        Ok(())
    }

    pub(in super::super) fn finish(self) -> io::Result<()> {
        if self.remaining != 0 {
            return Err(invalid("Input ended before the declared export length."));
        }
        match self.container {
            Container::Pcm(_, mut out) => out.flush(),
            Container::Mp3(mut codec, mut out) => codec.finish(&mut out, self.frames),
            Container::Flac(mut codec, mut out) => codec.finish(&mut out, self.frames),
            Container::Vorbis(codec) => codec.finish(self.frames),
            Container::Aac(mut codec, mut out) => codec.finish(&mut out, self.frames),
        }
    }
}

fn invalid(message: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

fn rewrite_header(out: &mut impl Output, header: &[u8]) -> io::Result<()> {
    let end = out.stream_position()?;
    if end <= header.len() as u64 {
        return Err(invalid("The encoder produced no audio frames."));
    }
    out.rewind()?;
    out.write_all(header)?;
    out.flush()?;
    out.seek(SeekFrom::Start(end))?;
    Ok(())
}

/// AAC and Vorbis expect a separate slice for each channel.
#[derive(Default)]
struct Planar {
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Planar {
    fn split(&mut self, block: &[[f32; 2]]) -> [&[f32]; 2] {
        self.left.clear();
        self.right.clear();
        for &[left, right] in block {
            self.left.push(left);
            self.right.push(right);
        }
        [&self.left, &self.right]
    }
}
