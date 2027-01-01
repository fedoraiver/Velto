use super::{Planar, invalid};
use std::io::{self, Write};
use veloce_aac::{AdtsHeader, Encoder, EncoderConfig, FRAME_LEN, sample_rate_index};

pub(super) struct Aac {
    encoder: Encoder,
    rate: u32,
    planar: Planar,
    packets: u64,
}

impl Aac {
    pub(super) fn new(rate: u32) -> io::Result<Self> {
        let mut config = EncoderConfig::cbr(rate, 2, 192_000);
        config.adts = true;
        Ok(Self {
            encoder: Encoder::new(config).map_err(invalid)?,
            rate,
            planar: Planar::default(),
            packets: 0,
        })
    }

    pub(super) fn write(&mut self, out: &mut impl Write, block: &[[f32; 2]]) -> io::Result<()> {
        let packets = self.encoder.encode(&self.planar.split(block));
        self.emit(out, packets)
    }

    fn emit(&mut self, out: &mut impl Write, packets: Vec<Vec<u8>>) -> io::Result<()> {
        for packet in packets {
            let header = AdtsHeader::parse(&packet).map_err(invalid)?;
            if header.object_type != 2
                || header.channel_config != 2
                || Some(header.sf_index) != sample_rate_index(self.rate)
                || header.raw_data_blocks != 1
                || header.frame_length != packet.len()
                || header.header_length >= packet.len()
            {
                return Err(invalid("Invalid AAC-LC ADTS packet."));
            }
            out.write_all(&packet)?;
            self.packets += 1;
        }
        Ok(())
    }

    pub(super) fn finish(&mut self, out: &mut impl Write, frames: u64) -> io::Result<()> {
        let tail = self.encoder.flush();
        self.emit(out, tail)?;
        // ADTS carries one priming frame and pads the last access unit.
        if self.packets != frames.div_ceil(FRAME_LEN as u64) + 1 {
            return Err(invalid("Unexpected AAC packet count."));
        }
        out.flush()
    }
}
