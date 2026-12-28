//! An immutable segment tree shared by every placement of one explicit load.
use super::{Loaded, Stereo};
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
pub(super) struct Overview(Vec<[f32; 2]>);

impl Overview {
    pub(super) fn build(frames: &[Stereo]) -> Result<Self, String> {
        // Two nodes per complete block, at most 8 MiB under the 512 MiB pool cap.
        // Leaves occupy [n, 2n). No padding to the next power of two is needed.
        let blocks = frames.chunks_exact(BLOCK);
        let n = blocks.len();
        let mut nodes = Vec::new();
        nodes.try_reserve_exact(2 * n).map_err(|e| e.to_string())?;
        nodes.resize(n, EMPTY);
        nodes.extend(blocks.map(scan));
        for i in (1..n).rev() {
            nodes[i] = merge(nodes[2 * i], nodes[2 * i + 1]);
        }
        Ok(Self(nodes))
    }
}

impl Loaded {
    pub(crate) fn peak(&self, span: Range<usize>) -> [f32; 2] {
        // Only scan the two partial blocks. Never include a neighboring cut.
        let first = span.start.div_ceil(BLOCK);
        let end = span.end / BLOCK;
        if first >= end {
            return scan(&self.frames[span]);
        }
        let mut result = merge(
            scan(&self.frames[span.start..first * BLOCK]),
            scan(&self.frames[end * BLOCK..span.end]),
        );
        let nodes = &self.overview.0;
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
        result
    }
}
