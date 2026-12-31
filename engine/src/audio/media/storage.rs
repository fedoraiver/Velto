//! Source pages belong to one explicit load. Each non-real-time consumer
//! has its own cursor, so a peak query cannot seek an export's reader.
use super::{Loaded, Stereo, decode::Layout};
use crate::media::access::{PAGE_BYTES, Pages};
use std::ops::Range;

pub(super) const FRAMES: usize = 8192;
const INVALID: &str = "Invalid or truncated media snapshot.";

pub(super) enum Samples {
    Resident(Vec<Stereo>),
    Paged { pages: Pages, layout: Layout },
}

#[derive(Default)]
pub(super) struct Bytes {
    index: Option<usize>,
    data: Vec<u8>,
}

impl Bytes {
    pub(super) fn read(
        &mut self,
        pages: &Pages,
        mut at: u64,
        mut out: &mut [u8],
    ) -> Result<(), String> {
        if at > pages.len || out.len() as u64 > pages.len - at {
            return Err(INVALID.into());
        }
        while !out.is_empty() {
            let index = (at / PAGE_BYTES as u64) as usize;
            if self.index != Some(index) {
                self.index = None;
                pages
                    .read(index, &mut self.data)
                    .map_err(|e| format!("Cannot read media snapshot page {index}. {e}"))?;
                self.index = Some(index);
            }
            let offset = (at % PAGE_BYTES as u64) as usize;
            let n = out.len().min(self.data.len() - offset);
            out[..n].copy_from_slice(&self.data[offset..offset + n]);
            at += n as u64;
            out = &mut out[n..];
        }
        Ok(())
    }
}

#[derive(Default)]
struct Block {
    index: Option<usize>,
    frames: Vec<Stereo>,
}

pub(crate) struct Reader<'a> {
    pub(super) source: &'a Loaded,
    bytes: Bytes,
    encoded: Vec<u8>,
    // Adjacent interpolation taps may straddle a boundary in either direction.
    blocks: [Block; 2],
}

impl Loaded {
    pub(crate) fn reader(&self) -> Reader<'_> {
        Reader {
            source: self,
            bytes: Bytes::default(),
            encoded: Vec::new(),
            blocks: Default::default(),
        }
    }
}

impl Reader<'_> {
    pub(super) fn frame(&mut self, at: usize) -> Result<Stereo, String> {
        Ok(self.slice(at..at + 1)?[0])
    }

    /// A contiguous subrange of one decoded block, or any resident range.
    pub(super) fn slice(&mut self, range: Range<usize>) -> Result<&[Stereo], String> {
        if range.is_empty() {
            return Ok(&[]);
        }
        match &self.source.samples {
            Samples::Resident(frames) => frames.get(range).ok_or_else(|| INVALID.into()),
            Samples::Paged { pages, layout } => {
                let index = range.start / FRAMES;
                let base = index * FRAMES;
                if range.end > layout.frames || range.end - base > FRAMES {
                    return Err(INVALID.into());
                }
                let block = &mut self.blocks[index % 2];
                if block.index != Some(index) {
                    block.index = None;
                    let count = FRAMES.min(layout.frames - base);
                    self.encoded.resize(count * layout.stride(), 0);
                    let at = layout.start + base as u64 * layout.stride() as u64;
                    self.bytes.read(pages, at, &mut self.encoded)?;
                    layout.decode(&self.encoded, &mut block.frames)?;
                    block.index = Some(index);
                }
                block
                    .frames
                    .get(range.start - base..range.end - base)
                    .ok_or_else(|| INVALID.into())
            }
        }
    }
}
