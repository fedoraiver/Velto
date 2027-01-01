use super::{Output, invalid, rewrite_header};
use rusty_mp3::{Error, Mp3Encoder, Mp3EncoderConfig, encode::lametag, header::FrameHeader};
use std::io::{self, Write};

const KBPS: u32 = 192;
const SAMPLES: usize = 1152;

fn packet_count(frames: u64) -> u64 {
    // MPEG-1 Layer III always uses 1152 samples. Include the leading Info tag.
    1 + lametag::frames_for(frames, lametag::ENCODER_DELAY, SAMPLES)
}

pub(super) fn fits(rate: u32, frames: u64) -> bool {
    let max_packet_bytes = (144_000 * KBPS).div_ceil(rate);
    frames <= i64::MAX as u64 && packet_count(frames) <= u64::from(u32::MAX / max_packet_bytes)
}

pub(super) struct Mp3 {
    encoder: Mp3Encoder,
    rate: u32,
    packets: u64,
    tag_size: usize,
}

impl Mp3 {
    pub(super) fn new(rate: u32) -> Self {
        Self {
            encoder: Mp3Encoder::new(Mp3EncoderConfig {
                bitrate_kbps: KBPS,
                vbr_quality: None,
            }),
            rate,
            packets: 0,
            tag_size: 0,
        }
    }

    pub(super) fn write(&mut self, out: &mut impl Write, block: &[[f32; 2]]) -> io::Result<()> {
        self.encoder
            .push_pcm_f32(block.as_flattened(), 2, self.rate)
            .map_err(invalid)?;
        self.drain(out, false)
    }

    fn drain(&mut self, out: &mut impl Write, finished: bool) -> io::Result<()> {
        loop {
            let packet = match self.encoder.next_packet() {
                Ok(packet) => packet,
                Err(Error::Again) if !finished => return Ok(()),
                Err(Error::Eof) if finished => return Ok(()),
                Err(e) => return Err(invalid(e)),
            };
            let bytes = packet
                .first_chunk::<4>()
                .ok_or_else(|| invalid("Truncated MP3 packet."))?;
            let header = FrameHeader::parse(*bytes).map_err(invalid)?;
            if header.frame_size() != packet.len()
                || header.channel_mode.channels() != 2
                || header.sample_rate != self.rate
                || header.bitrate_kbps != KBPS
            {
                return Err(invalid("MP3 packet disagrees with the export settings."));
            }
            if self.packets == 0 {
                self.tag_size = packet.len();
            }
            out.write_all(&packet)?;
            self.packets += 1;
        }
    }

    pub(super) fn finish(&mut self, out: &mut impl Output, frames: u64) -> io::Result<()> {
        self.encoder.finish();
        self.drain(out, true)?;
        let tag = self
            .encoder
            .lame_tag_frame()
            .ok_or_else(|| invalid("Missing MP3 Info tag."))?;
        // MPEG-1 stereo has a four-byte header and 32 bytes of side information.
        if self.packets != packet_count(frames)
            || tag.len() != self.tag_size
            || tag.len() < 52
            || &tag[36..40] != b"Info"
            || tag[44..48] != ((self.packets - 1) as u32).to_be_bytes()
            || tag[48..52] != (out.stream_position()? as u32).to_be_bytes()
        {
            return Err(invalid("Inconsistent MP3 Info tag or frame count."));
        }
        rewrite_header(out, tag)
    }
}
