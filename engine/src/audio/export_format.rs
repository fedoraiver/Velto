//! Stereo file layout and sample packing, independent of the playback graph.
use crate::model::ExportFormat;
use cpal::FromSample;
use std::io::{self, Write};

pub(crate) struct FileSpec {
    format: ExportFormat,
    bits: u8,
    frames: u32,
    data_size: u32,
    chunk_size: u32,
}

impl FileSpec {
    pub(crate) fn file_bytes(&self) -> u64 {
        u64::from(self.chunk_size) + 8
    }

    /// Validate before admitting any jobs. All stereo frames have even byte lengths.
    pub(crate) fn new(format: ExportFormat, bits: u8, frames: u64) -> Result<Self, &'static str> {
        if !format.bit_depths().contains(&bits) {
            return Err("Choose 16 or 24-bit PCM for WAV or AIFF, or 32-bit float for WAV only.");
        }
        // Chunk sizes exclude the first eight bytes. Classic AIFF uses signed
        // 32-bit lengths. Float WAV adds cbSize and a fact chunk.
        let (limit, overhead) = match format {
            ExportFormat::Wav => (u32::MAX, if bits == 32 { 50 } else { 36 }),
            ExportFormat::Aiff => (i32::MAX as u32, 46),
            _ => return Err("PCM file layout requires WAV or AIFF."),
        };
        let frame_bytes = u32::from(bits) / 8 * 2;
        if frames == 0 || frames > u64::from((limit - overhead) / frame_bytes) {
            return Err(match format {
                ExportFormat::Wav => "Choose at least one frame within the 4 GiB WAV limit.",
                ExportFormat::Aiff => "Choose at least one frame within the 2 GiB AIFF limit.",
                _ => unreachable!("FileSpec only accepts WAV and AIFF"),
            });
        }
        let frames = frames as u32;
        let data_size = frames * frame_bytes;
        Ok(Self {
            format,
            bits,
            frames,
            data_size,
            chunk_size: data_size + overhead,
        })
    }

    pub(crate) fn header(&self, out: &mut impl Write, rate: u32) -> io::Result<()> {
        let bits = u16::from(self.bits);
        match self.format {
            ExportFormat::Wav => {
                let float = bits == 32;
                let frame_bytes = bits / 8 * 2;
                out.write_all(b"RIFF")?;
                out.write_all(&self.chunk_size.to_le_bytes())?;
                out.write_all(b"WAVEfmt ")?;
                out.write_all(&(if float { 18u32 } else { 16 }).to_le_bytes())?;
                out.write_all(&(if float { 3u16 } else { 1 }).to_le_bytes())?;
                out.write_all(&2u16.to_le_bytes())?;
                out.write_all(&rate.to_le_bytes())?;
                out.write_all(&(rate * u32::from(frame_bytes)).to_le_bytes())?;
                out.write_all(&frame_bytes.to_le_bytes())?;
                out.write_all(&bits.to_le_bytes())?;
                if float {
                    out.write_all(&0u16.to_le_bytes())?;
                    out.write_all(b"fact")?;
                    out.write_all(&4u32.to_le_bytes())?;
                    out.write_all(&self.frames.to_le_bytes())?;
                }
                out.write_all(b"data")?;
                out.write_all(&self.data_size.to_le_bytes())
            }
            ExportFormat::Aiff => {
                out.write_all(b"FORM")?;
                out.write_all(&self.chunk_size.to_be_bytes())?;
                out.write_all(b"AIFFCOMM")?;
                out.write_all(&18u32.to_be_bytes())?;
                out.write_all(&2u16.to_be_bytes())?;
                out.write_all(&self.frames.to_be_bytes())?;
                out.write_all(&bits.to_be_bytes())?;
                // Extended precision stores the leading one explicitly.
                let exponent = rate.ilog2();
                out.write_all(&(16383 + exponent as u16).to_be_bytes())?;
                out.write_all(&(u64::from(rate) << (63 - exponent)).to_be_bytes())?;
                out.write_all(b"SSND")?;
                out.write_all(&(8 + self.data_size).to_be_bytes())?;
                out.write_all(&[0; 8]) // No offset or fixed block size.
            }
            _ => unreachable!("FileSpec only accepts WAV and AIFF"),
        }
    }

    pub(crate) fn write_block(&self, out: &mut impl Write, block: &[[f32; 2]]) -> io::Result<()> {
        use ExportFormat::*;
        for &sample in block.iter().flatten() {
            match (self.format, self.bits) {
                (Wav, 16) => out.write_all(&i16::from_sample_(sample).to_le_bytes())?,
                (Aiff, 16) => out.write_all(&i16::from_sample_(sample).to_be_bytes())?,
                (Wav, 24) => out.write_all(&i32::from_sample_(sample).to_le_bytes()[1..])?,
                (Aiff, 24) => out.write_all(&i32::from_sample_(sample).to_be_bytes()[..3])?,
                (Wav, 32) => out.write_all(&sample.to_le_bytes())?,
                _ => unreachable!("FileSpec validates the format and bit depth"),
            }
        }
        Ok(())
    }
}
