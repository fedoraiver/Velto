//! An immutable segment tree shared by every placement of one explicit load.
use super::{
    Loaded, Stereo,
    storage::{FRAMES, Reader, Samples},
};
use std::ops::Range;

const BLOCK: usize = 128;
const EMPTY: [f32; 2] = [f32::INFINITY, f32::NEG_INFINITY];

fn merge([lo, hi]: [f32; 2], [min, max]: [f32; 2]) -> [f32; 2] {
    [lo.min(min), hi.max(max)]
}

fn scan(frames: &[Stereo]) -> [f32; 2] {
    frames.iter().fold(EMPTY, |[lo, hi], &[l, r]| {
        [lo.min(l).min(r), hi.max(l).max(r)]
    })
}

#[derive(Default)]
pub(super) struct Overview {
    block: usize,
    nodes: Vec<[f32; 2]>,
}

impl Overview {
    pub(super) fn build(source: &Loaded) -> Result<Self, String> {
        // Two nodes per block, including the final partial block. Paged
        // sources validate every sample without retaining decoded audio.
        let block = match &source.samples {
            Samples::Resident(_) => BLOCK,
            Samples::Paged { .. } => FRAMES,
        };
        let len = source.native.frames.unwrap() as usize;
        let n = len.div_ceil(block);
        let mut nodes = Vec::new();
        nodes.try_reserve_exact(2 * n).map_err(|e| e.to_string())?;
        nodes.resize(n, EMPTY);
        let mut reader = source.reader();
        for start in (0..len).step_by(block) {
            nodes.push(scan(reader.slice(start..len.min(start + block))?));
        }
        for i in (1..n).rev() {
            nodes[i] = merge(nodes[2 * i], nodes[2 * i + 1]);
        }
        Ok(Self { block, nodes })
    }
}

impl Reader<'_> {
    pub(crate) fn peak(&mut self, span: Range<usize>) -> Result<[f32; 2], String> {
        let block = self.source.overview.block;
        if block == 0 || span.is_empty() || span.end as u64 > self.source.native.frames.unwrap_or(0)
        {
            return Err("Peak range outside prepared media.".into());
        }
        // Only scan the two partial blocks. Never include a neighboring cut.
        let first = span.start.div_ceil(block);
        let end = span.end / block;
        if first > end {
            return Ok(scan(self.slice(span)?));
        }
        let mut result = merge(
            scan(self.slice(span.start..first * block)?),
            scan(self.slice(end * block..span.end)?),
        );
        let nodes = &self.source.overview.nodes;
        let n = nodes.len() / 2;
        let (mut left, mut right) = (n + first, n + end);
        while left < right {
            if left % 2 == 1 {
                result = merge(result, nodes[left]);
                left += 1;
            }
            if right % 2 == 1 {
                right -= 1;
                result = merge(result, nodes[right]);
            }
            left /= 2;
            right /= 2;
        }
        Ok(result)
    }
}
