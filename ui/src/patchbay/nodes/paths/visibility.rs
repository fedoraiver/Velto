//! Measure occlusion on the rendered polyline in world points. A run can
//! span many Bezier samples or several overlapping manually placed cards.
use super::*;

#[derive(Debug, Default)]
pub(in crate::patchbay::nodes) struct Exposure {
    pub length: f32,
    pub longest: f32,
    pub depth: f32,
    pub exit: f32,
    pub entry: f32,
    pub crowded: bool,
}

impl Exposure {
    fn penalty(&self) -> f32 {
        let lead = self.length.min(18.);
        let ends = (lead - self.exit).max(0.) + (lead - self.entry).max(0.);
        self.longest / 18. + self.depth / 5. + ends / 4. + if self.crowded { 1. } else { 0. }
    }
}

// Distance from the nearest edge is the minimum of four linear functions.
// Its maximum occurs at an endpoint or where two of them intersect.
fn penetration(card: Rect, a: Pos2, b: Pos2) -> f32 {
    let sides = |p: Pos2| {
        [
            p.x - card.left(),
            card.right() - p.x,
            p.y - card.top(),
            card.bottom() - p.y,
        ]
    };
    let start = sides(a);
    let end = sides(b);
    let depth = |t: f32| {
        (0..4)
            .map(|i| start[i] + (end[i] - start[i]) * t)
            .fold(f32::INFINITY, f32::min)
    };
    let mut deepest = depth(0.).max(depth(1.));
    for i in 0..4 {
        for j in 0..i {
            let diff = start[i] - start[j];
            let slope = end[j] - end[i] + diff;
            if slope != 0. {
                let t = diff / slope;
                if (0.0..1.).contains(&t) {
                    deepest = deepest.max(depth(t));
                }
            }
        }
    }
    deepest
}

impl Path {
    pub(in crate::patchbay::nodes) fn measure(mut self, cards: &[Rect]) -> Self {
        let Some((&from, &to)) = self.points.first().zip(self.points.last()) else {
            return self;
        };
        let mut exposure = Exposure::default();
        let mut hidden = Vec::new();
        let mut first = f32::INFINITY;
        let mut last = f32::NEG_INFINITY;
        let mut run = 0.;
        let candidates: Vec<_> = cards
            .iter()
            .map(|r| r.shrink(0.01))
            .filter(|r| r.intersects(self.bounds))
            .collect();

        for (index, pair) in self.points.windows(2).enumerate() {
            let [a, b] = [pair[0], pair[1]];
            let length = a.distance(b);
            // A near-vertical start can appear to continue from the next
            // socket. Check both end tangents even when nothing is hidden.
            for (port, p, q) in [(from, a, b), (to, b, a)] {
                let dy = (p.y - port.y).abs();
                if dy < 10. && (q.y - port.y).abs() >= 10. {
                    let y = port.y + (q.y - port.y).signum() * 10.;
                    let x = p.x + (q.x - p.x) * ((y - p.y) / (q.y - p.y));
                    exposure.crowded |= (x - port.x).abs() < 10.;
                }
            }
            hidden.clear();
            let span = Rect::from_two_pos(a, b);
            for &card in &candidates {
                if span.intersects(card)
                    && let Some([start, end]) = clip_segment(a, b, card)
                {
                    hidden.push((a.distance(start), a.distance(end)));
                    exposure.depth = exposure.depth.max(penetration(card, start, end));
                }
            }
            if !hidden.is_empty() {
                // Only allocate a second set of segments for a clipped path.
                let visible = self.exposed.get_or_insert_with(|| {
                    self.points[..=index]
                        .windows(2)
                        .map(|p| [p[0], p[1]])
                        .collect()
                });
                hidden.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let mut cursor = 0_f32;
                for &(start, end) in &hidden {
                    if cursor < start {
                        visible.push([a.lerp(b, cursor / length), a.lerp(b, start / length)]);
                    }
                    cursor = cursor.max(end);
                    let lo = exposure.length + start;
                    let hi = exposure.length + end;
                    if lo > last + 0.01 {
                        run = lo;
                    }
                    first = first.min(lo);
                    last = last.max(hi);
                    exposure.longest = exposure.longest.max(last - run);
                }
                if cursor < length {
                    visible.push([a.lerp(b, cursor / length), b]);
                }
            } else if let Some(visible) = &mut self.exposed {
                visible.push([a, b]);
            }
            exposure.length += length;
        }
        exposure.exit = first.min(exposure.length);
        exposure.entry = (exposure.length - last).min(exposure.length);
        self.exposure = exposure;
        self
    }

    pub(super) fn clear(&self) -> bool {
        self.exposure.longest == 0. && !self.exposure.crowded
    }

    pub(in crate::patchbay::nodes) fn cost(&self) -> f32 {
        let Some((&a, &b)) = self.points.first().zip(self.points.last()) else {
            return 0.;
        };
        let excess = (self.exposure.length - a.distance(b)).max(0.);
        self.exposure.penalty() + 0.16 * (1. + excess / 200.).ln()
    }
}
