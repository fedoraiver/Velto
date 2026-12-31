//! Build disjoint subtree rectangles from the inputs to Master, then
//! accumulate their offsets in reverse order. No recursion on bus depth.
use super::{Graph, Metrics, footprint};
use egui::{Vec2, vec2};

impl Graph {
    pub(super) fn place(
        &self,
        sizes: &[Vec2],
        metrics: Metrics,
        view: Vec2,
        priority: &[usize],
        wrap: bool,
    ) -> (Vec2, Vec<Vec2>) {
        let mut boxes = sizes.to_vec();
        let mut origins = vec![Vec2::ZERO; sizes.len()];
        let mut cards = vec![Vec2::ZERO; sizes.len()];
        let gutter = metrics.pitch - metrics.size;
        for &i in &self.order {
            let group = &self.groups[i];
            if group.branches.is_empty() && group.strips.is_empty() {
                continue;
            }
            // Keep additional escape lanes for dense rows, even when most
            // cards are folded. The step into a bus stays uniform so that
            // parallel arms of a split align at their common destination.
            let lanes = (group.cables.saturating_sub(1) as f32).sqrt().min(8.);
            let gap = gutter + vec2(4., 3.) * lanes;
            let sink = vec2(metrics.pitch.x, sizes[i].y);
            let strips: Vec<_> = group.strips.iter().map(|&s| sizes[s]).collect();
            let grid = pack(&strips, gap, sink, view, true);
            let mut blocks = group.branches.clone();
            // The destination's index denotes its own grid in this local
            // list. It never becomes another channel or a routing edge.
            if !strips.is_empty() {
                blocks.push(i);
            }
            blocks.sort_by_key(|&b| {
                if b == i {
                    priority[group.strips[0]]
                } else {
                    priority[b]
                }
            });
            let branches: Vec<_> = blocks
                .iter()
                .map(|&b| if b == i { grid.size } else { boxes[b] })
                .collect();
            let inputs = pack(&branches, gap * 1.5, sink, view, wrap);
            let height = inputs.size.y.max(sink.y);
            boxes[i] = vec2(inputs.size.x + sink.x, height);
            cards[i] = vec2(inputs.size.x + gutter.x, (height - sink.y) * 0.5);
            for (&b, offset) in blocks.iter().zip(inputs.offsets) {
                let origin = offset + vec2(0., (height - inputs.size.y) * 0.5);
                if b == i {
                    for (&s, &local) in group.strips.iter().zip(&grid.offsets) {
                        origins[s] = origin + local;
                    }
                } else {
                    origins[b] = origin;
                }
            }
        }
        for &i in self.order.iter().rev().skip(1) {
            let base = origins[self.parent[i]];
            origins[i] += base;
            cards[i] += origins[i];
        }
        (boxes[self.parent.len()], cards)
    }
}

struct Packing {
    size: Vec2,
    offsets: Vec<Vec2>,
}

fn row_size(row: &[Vec2], gap: f32) -> Vec2 {
    let mut size = vec2(-gap, 0.);
    for item in row {
        size.x += item.x + gap;
        size.y = size.y.max(item.y);
    }
    size
}

fn pack(items: &[Vec2], gap: Vec2, sink: Vec2, view: Vec2, wrap: bool) -> Packing {
    if items.is_empty() {
        return Packing {
            size: Vec2::ZERO,
            offsets: Vec::new(),
        };
    }
    let mut columns = 1;
    let mut size = Vec2::ZERO;
    let mut best = f32::INFINITY;
    let limit = if wrap { items.len() } else { 1 };
    for count in 1..=limit {
        // For large groups sample the narrowest width for each row count.
        if limit > 64 && count > 1 && limit.div_ceil(count) == limit.div_ceil(count - 1) {
            continue;
        }
        let mut extent = vec2(0., -gap.y);
        for row in items.chunks(count) {
            let row = row_size(row, gap.x);
            extent.x = extent.x.max(row.x);
            extent.y += row.y + gap.y;
        }
        let score = footprint(vec2(extent.x + sink.x, extent.y.max(sink.y)), view);
        if score < best {
            columns = count;
            size = extent;
            best = score;
        }
    }

    // Right-align short rows to keep their cables close to the destination.
    let mut offsets = Vec::with_capacity(items.len());
    let mut y = 0.;
    for row in items.chunks(columns) {
        let extent = row_size(row, gap.x);
        let mut x = size.x - extent.x;
        for item in row {
            offsets.push(vec2(x, y));
            x += item.x + gap.x;
        }
        y += extent.y + gap.y;
    }
    Packing { size, offsets }
}
