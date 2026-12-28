//! Bounded, uncompressed files only. Parse the complete layout and validate
//! the declared source before reserving storage or touching any sample data.
use super::Stereo;
use crate::model::media::Source;

const INVALID: &str = "Invalid or truncated WAV or AIFF file.";
const UNSUPPORTED: &str = "Use mono or stereo 8/16/24/32-bit PCM WAV or AIFF, or 32-bit float WAV.";

#[derive(Clone, Copy)]
struct Format {
    rate: u32,
    channels: usize,
    bits: u16,
    float: bool,
}

pub(super) struct Layout<'a> {
    format: Format,
    big: bool,
    data: &'a [u8],
}

fn wav(fmt: &[u8]) -> Result<Format, String> {
    if fmt.len() < 16 {
        return Err(INVALID.into());
    }
    let word = |n| u16::from_le_bytes([fmt[n], fmt[n + 1]]);
    let mut tag = word(0);
    let channels = word(2);
    let rate = u32::from_le_bytes(fmt[4..8].try_into().unwrap());
    let bits = word(14);
    if tag == 0xfffe {
        if fmt.len() < 40
            || word(16) != 22
            || word(18) != bits
            || fmt[26..40] != [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]
        {
            return Err(UNSUPPORTED.into());
        }
        tag = word(24);
    }
    if !matches!((tag, bits), (1, 8 | 16 | 24 | 32) | (3, 32)) {
        return Err(UNSUPPORTED.into());
    }
    if u32::from(word(12)) != u32::from(channels) * u32::from(bits / 8) {
        return Err(INVALID.into());
    }
    Ok(Format {
        rate,
        channels: channels.into(),
        bits,
        float: tag == 3,
    })
}

fn aiff(fmt: &[u8]) -> Result<(Format, u32), String> {
    if fmt.len() != 18 {
        return Err(INVALID.into());
    }
    let channels = u16::from_be_bytes([fmt[0], fmt[1]]);
    let count = u32::from_be_bytes(fmt[2..6].try_into().unwrap());
    let bits = u16::from_be_bytes([fmt[6], fmt[7]]);
    // AIFF uses an 80-bit extended rate with the integer bit stored explicitly.
    let exponent = u16::from_be_bytes([fmt[8], fmt[9]]);
    let mantissa = u64::from_be_bytes(fmt[10..18].try_into().unwrap());
    if !(16383..=16402).contains(&exponent)
        || mantissa >> 63 == 0
        || !matches!(bits, 8 | 16 | 24 | 32)
    {
        return Err(UNSUPPORTED.into());
    }
    let shift = 16383 + 63 - exponent;
    let rate = mantissa >> shift;
    if rate << shift != mantissa {
        return Err("Use a whole-number AIFF sample rate.".into());
    }
    Ok((
        Format {
            rate: rate as u32,
            channels: channels.into(),
            bits,
            float: false,
        },
        count,
    ))
}

impl<'a> Layout<'a> {
    pub(super) fn parse(bytes: &'a [u8], source: &Source) -> Result<Self, String> {
        let header = bytes.get(..12).ok_or(INVALID)?;
        let big = match (&header[..4], &header[8..]) {
            (b"RIFF", b"WAVE") => false,
            (b"FORM", b"AIFF") => true,
            _ => return Err(UNSUPPORTED.into()),
        };
        let number = |s: &[u8]| {
            let field = s.try_into().unwrap();
            (if big {
                u32::from_be_bytes(field)
            } else {
                u32::from_le_bytes(field)
            }) as usize
        };
        if number(&header[4..8]) != bytes.len() - 8 {
            return Err(INVALID.into());
        }
        let mut chunks = &bytes[12..];
        let mut format = None;
        let mut data = None;
        let mut count = None;
        let mut left = 4096usize;
        while !chunks.is_empty() {
            left = left.checked_sub(1).ok_or("Too many media chunks.")?;
            let header = chunks.get(..8).ok_or(INVALID)?;
            let n = number(&header[4..]);
            let body = chunks[8..].get(..n).ok_or(INVALID)?;
            chunks = chunks[8..].get(n + n % 2..).ok_or(INVALID)?;
            match (big, &header[..4]) {
                (false, b"fmt ") if format.is_none() => format = Some(wav(body)?),
                (true, b"COMM") if format.is_none() => {
                    let (f, frames) = aiff(body)?;
                    format = Some(f);
                    count = Some(frames);
                }
                (false, b"data") if data.is_none() => data = Some(body),
                (true, b"SSND") if data.is_none() => {
                    let offset = number(body.get(..4).ok_or(INVALID)?);
                    data = Some(body.get(8..).and_then(|s| s.get(offset..)).ok_or(INVALID)?);
                }
                (false, b"fmt " | b"data") | (true, b"COMM" | b"SSND") => {
                    return Err(INVALID.into());
                }
                _ => (),
            }
        }
        let format = format.ok_or(INVALID)?;
        let data = data.ok_or(INVALID)?;
        if !(1..=2).contains(&format.channels) || !(1..=768000).contains(&format.rate) {
            return Err(UNSUPPORTED.into());
        }
        let stride = format.channels * usize::from(format.bits / 8);
        let frames = (data.len() / stride) as u64;
        if frames == 0
            || !data.len().is_multiple_of(stride)
            || count.is_some_and(|n| u64::from(n) != frames)
        {
            return Err(INVALID.into());
        }
        if source.frames.is_some_and(|n| n != frames)
            || source.sample_rate.is_some_and(|r| r != format.rate)
            || source
                .duration_seconds
                .is_some_and(|s| (s * f64::from(format.rate)).round() > frames as f64)
        {
            return Err(
                "The file does not match the declared source bounds or sample rate.".into(),
            );
        }
        Ok(Self { format, big, data })
    }

    pub(super) fn frames(&self) -> usize {
        self.data.len() / (self.format.channels * usize::from(self.format.bits / 8))
    }

    pub(super) fn decode(&self) -> Result<(u32, Vec<Stereo>), String> {
        let mut result = Vec::new();
        result
            .try_reserve_exact(self.frames())
            .map_err(|e| e.to_string())?;
        let width = usize::from(self.format.bits / 8);
        let sample = |bytes: &[u8]| -> Result<f32, String> {
            if self.format.float {
                let value = f32::from_le_bytes(bytes.try_into().unwrap());
                if !value.is_finite() || value.abs() > 1e20 {
                    return Err("Invalid float sample in media file.".into());
                }
                return Ok(value);
            }
            let mut word = [0; 4];
            if self.big {
                word[..width].copy_from_slice(bytes);
            } else if width == 1 {
                word[0] = bytes[0] ^ 0x80;
            } else {
                for (to, from) in word.iter_mut().zip(bytes.iter().rev()) {
                    *to = *from;
                }
            }
            Ok(i32::from_be_bytes(word) as f32 / 2147483648.)
        };
        for frame in self.data.chunks_exact(width * self.format.channels) {
            let left = sample(&frame[..width])?;
            let right = if self.format.channels == 1 {
                left
            } else {
                sample(&frame[width..])?
            };
            result.push([left, right]);
        }
        Ok((self.format.rate, result))
    }
}
