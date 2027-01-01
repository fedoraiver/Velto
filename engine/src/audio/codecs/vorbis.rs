use super::{Planar, invalid};
use std::io::{self, Write};
use vorbis_rs::{VorbisBitrateManagementStrategy, VorbisEncoder, VorbisEncoderBuilder};

pub(super) struct Vorbis<W: Write> {
    encoder: VorbisEncoder<Pages<W>>,
    planar: Planar,
}

impl<W: Write> Vorbis<W> {
    pub(super) fn new(out: W, rate: u32) -> io::Result<Self> {
        let pages = Pages {
            out,
            rate,
            pending: Vec::new(),
            sequence: 0,
            end: None,
        };
        let encoder = VorbisEncoderBuilder::new(
            rate.try_into().map_err(invalid)?,
            2u8.try_into().map_err(invalid)?,
            pages,
        )
        .map_err(invalid)?
        .bitrate_management_strategy(VorbisBitrateManagementStrategy::QualityVbr {
            target_quality: 0.6,
        })
        .build()
        .map_err(invalid)?;
        Ok(Self {
            encoder,
            planar: Planar::default(),
        })
    }

    pub(super) fn write(&mut self, block: &[[f32; 2]]) -> io::Result<()> {
        self.encoder
            .encode_audio_block(self.planar.split(block))
            .map_err(invalid)
    }

    pub(super) fn finish(self, frames: u64) -> io::Result<()> {
        let mut pages = self.encoder.finish().map_err(invalid)?;
        if !pages.pending.is_empty() || pages.end != Some(frames) {
            return Err(invalid(
                "Incomplete Ogg Vorbis stream or wrong sample count.",
            ));
        }
        pages.flush()
    }
}

/// libogg can write the header and body separately. Retain at most one
/// incomplete page and check its lacing table before forwarding the payload.
struct Pages<W> {
    out: W,
    rate: u32,
    pending: Vec<u8>,
    sequence: u32,
    end: Option<u64>,
}

impl<W: Write> Write for Pages<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(bytes);
        while self.pending.len() >= 27 {
            let page = &self.pending;
            if !page.starts_with(b"OggS\0")
                || page[18..22] != self.sequence.to_le_bytes()
                || self.end.is_some()
            {
                return Err(invalid("Invalid Ogg page sequence."));
            }
            let header = 27 + usize::from(page[26]);
            if page.len() < header {
                break;
            }
            let size = header
                + page[27..header]
                    .iter()
                    .map(|&n| usize::from(n))
                    .sum::<usize>();
            if page.len() < size {
                break;
            }
            if self.sequence == 0 {
                let id = &page[header..size];
                if page[5] & 2 == 0
                    || !id.starts_with(b"\x01vorbis")
                    || id.len() < 30
                    || id[11] != 2
                    || id[12..16] != self.rate.to_le_bytes()
                {
                    return Err(invalid("Invalid Vorbis identification header."));
                }
            }
            if page[5] & 4 != 0 {
                self.end = Some(u64::from_le_bytes(page[6..14].try_into().unwrap()));
            }
            self.out.write_all(&page[..size])?;
            self.sequence = self.sequence.wrapping_add(1);
            self.pending.drain(..size);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
