use super::{Output, invalid, rewrite_header};
use cpal::FromSample;
use flacenc::{
    bitsink::ByteSink,
    component::{BitRepr, Stream},
    config::Encoder,
    encode_fixed_size_frame,
    error::{Verified, Verify},
    source::{Context, Fill, FrameBuf},
};
use std::io::{self, Write};

// Native FLAC marker, metadata header and STREAMINFO. No optional blocks.
const HEADER_BYTES: usize = 4 + 4 + 34;

pub(super) struct Flac {
    config: Verified<Encoder>,
    stream: Stream,
    context: Context,
    frame: FrameBuf,
    samples: Vec<i32>,
    encoded: ByteSink,
}

impl Flac {
    pub(super) fn new(out: &mut impl Write, rate: u32, bits: u8) -> io::Result<Self> {
        let config = Encoder::default()
            .into_verified()
            .map_err(|(_, e)| invalid(e))?;
        let bits = usize::from(bits);
        let stream = Stream::new(rate as usize, 2, bits).map_err(invalid)?;
        let frame = FrameBuf::with_size(2, config.block_size).map_err(invalid)?;
        out.write_all(&[0; HEADER_BYTES])?;
        Ok(Self {
            samples: Vec::with_capacity(2 * config.block_size),
            context: Context::new(bits, 2),
            config,
            stream,
            frame,
            encoded: ByteSink::new(),
        })
    }

    pub(super) fn write(&mut self, out: &mut impl Write, block: &[[f32; 2]]) -> io::Result<()> {
        let bits = self.stream.stream_info().bits_per_sample();
        for frame in block {
            // Match the signed PCM packing used by WAV and AIFF.
            self.samples.extend(frame.map(|s| match bits {
                16 => i32::from(i16::from_sample_(s)),
                24 => i32::from_sample_(s) >> 8,
                _ => unreachable!("FLAC validation accepts 16 or 24 bits"),
            }));
            if self.samples.len() == 2 * self.config.block_size {
                self.emit(out)?;
            }
        }
        Ok(())
    }

    fn emit(&mut self, out: &mut impl Write) -> io::Result<()> {
        let number = self.context.total_samples() / self.config.block_size;
        self.frame
            .fill_interleaved(&self.samples)
            .map_err(invalid)?;
        self.context
            .fill_interleaved(&self.samples)
            .map_err(invalid)?;
        let frame =
            encode_fixed_size_frame(&self.config, &self.frame, number, self.stream.stream_info())
                .map_err(invalid)?;
        if frame.block_size() * 2 != self.samples.len() {
            return Err(invalid("FLAC frame size disagrees with the input."));
        }
        self.encoded.clear();
        frame.write(&mut self.encoded).map_err(invalid)?;
        out.write_all(self.encoded.as_slice())?;
        self.stream.stream_info_mut().update_frame_info(&frame);
        self.samples.clear();
        Ok(())
    }

    pub(super) fn finish(&mut self, out: &mut impl Output, frames: u64) -> io::Result<()> {
        if !self.samples.is_empty() {
            self.emit(out)?;
        }
        let info = self.stream.stream_info_mut();
        if info.total_samples() as u64 != frames || self.context.total_samples() as u64 != frames {
            return Err(invalid("Unexpected FLAC sample count."));
        }
        // A short final frame is excluded from the fixed block size bounds.
        info.set_block_sizes(self.config.block_size, self.config.block_size)
            .map_err(invalid)?;
        info.set_md5_digest(&self.context.md5_digest());
        info.verify().map_err(invalid)?;
        self.encoded.clear();
        self.stream.write(&mut self.encoded).map_err(invalid)?;
        let header = self.encoded.as_slice();
        if header.len() != HEADER_BYTES || !header.starts_with(b"fLaC") {
            return Err(invalid("Invalid FLAC STREAMINFO header."));
        }
        rewrite_header(out, header)
    }
}
