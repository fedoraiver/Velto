//! Orthogonal routes in canvas coordinates. Only detours need a search.
use super::*;
use std::{cmp::Reverse, collections::BinaryHeap};

pub(super) struct Router {
    blocks: Vec<Rect>,
    gap: f32,
}

impl Router {
    pub fn new(rects: &HashMap<String, Rect>) -> Self {
        let gap = rects
            .values()
            .map(|r| r.width() * 0.05)
            .fold(8., f32::min)
            .max(1.);
        Self {
            blocks: rects.values().map(|r| r.expand(gap)).collect(),
            gap,
        }
    }

    fn clear(&self, a: Pos2, b: Pos2) -> bool {
        let span = Rect::from_two_pos(a, b);
        self.blocks.iter().all(|r| {
            span.right() <= r.left()
                || span.left() >= r.right()
                || span.bottom() <= r.top()
                || span.top() >= r.bottom()
        })
    }

    pub fn route(&self, from: Pos2, to: Pos2, mode: Mode) -> Vec<Pos2> {
        let lane = match mode {
            Mode::Output => 0.5,
            Mode::Send => 0.36,
            Mode::Sidechain => 0.64,
        };
        let a = from + vec2(self.gap, 0.);
        let b = to - vec2(self.gap, 0.);
        let mid = egui::lerp(a.x..=b.x, lane);
        let left = pos2(mid, a.y);
        let right = pos2(mid, b.y);
        let mut points = vec![from];
        if a.x <= b.x && self.clear(a, left) && self.clear(left, right) && self.clear(right, b) {
            points.extend([left, right]);
        } else if let Some(path) = self.detour(a, b) {
            points.extend(path);
        } else {
            // Overlapping cards can enclose a port. Keep both ends attached.
            points.extend([a, pos2(a.x, b.y), b]);
        }
        points.push(to);
        points.dedup();
        points
    }

    // Search intersections of obstacle boundaries and the two escape points.
    // Store only visited intersections. A turn costs a little extra to avoid
    // staircases across a row of slightly misaligned cards.
    fn detour(&self, a: Pos2, b: Pos2) -> Option<Vec<Pos2>> {
        let axis = |x: bool| {
            let mut values = if x { vec![a.x, b.x] } else { vec![a.y, b.y] };
            for r in &self.blocks {
                values.extend(if x {
                    [r.left(), r.right()]
                } else {
                    [r.top(), r.bottom()]
                });
            }
            values.sort_by(f32::total_cmp);
            values.dedup();
            values
        };
        let xs = axis(true);
        let ys = axis(false);
        let origin = (
            xs.iter().position(|&x| x == a.x)?,
            ys.iter().position(|&y| y == a.y)?,
        );
        let point = |(x, y): (usize, usize)| pos2(xs[x], ys[y]);
        let mut queue = BinaryHeap::from([Reverse((0_u32, origin))]);
        let mut visited = HashMap::from([(origin, (0_f32, origin))]);
        let mut closed = HashSet::new();
        while let Some(Reverse((_, here @ (x, y)))) = queue.pop() {
            if !closed.insert(here) {
                continue;
            }
            let start = point(here);
            if start == b {
                let mut route = vec![b];
                let mut cur = here;
                while cur != origin {
                    let prev = visited[&cur].1;
                    if prev == origin || (prev.0 == cur.0) != (visited[&prev].1.0 == prev.0) {
                        route.push(point(prev));
                    }
                    cur = prev;
                }
                route.reverse();
                return Some(route);
            }
            let (cost, previous) = visited[&here];
            for next in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if next.0 >= xs.len() || next.1 >= ys.len() || closed.contains(&next) {
                    continue;
                }
                let end = point(next);
                let turn = here != origin && (previous.0 == x) != (next.0 == x);
                let travel = cost + start.distance(end) + if turn { 12. } else { 0. };
                if visited.get(&next).is_some_and(|&(best, _)| best <= travel)
                    || !self.clear(start, end)
                {
                    continue;
                }
                visited.insert(next, (travel, here));
                let estimate = travel + (end.x - b.x).abs() + (end.y - b.y).abs();
                queue.push(Reverse((estimate.to_bits(), next)));
            }
        }
        None
    }
}

/// Clip before generating dots or dashes. A remote card can be thousands of
/// screen points away. Use exactly the visible spans for cable hit testing.
pub(super) fn visible(path: &[Pos2], clip: Rect) -> impl Iterator<Item = [Pos2; 2]> + '_ {
    path.windows(2).filter_map(move |pair| {
        let span = Rect::from_two_pos(pair[0], pair[1]);
        if !span.intersects(clip) {
            return None;
        }
        let a = clip.clamp(pair[0]);
        let b = clip.clamp(pair[1]);
        (a != b).then_some([a, b])
    })
}
