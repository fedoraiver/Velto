//! Clearance guides for the bends of a cable. The guides are never drawn.
use super::*;
use std::{cmp::Reverse, collections::BinaryHeap};

pub(super) struct Guide {
    blocks: Vec<Rect>,
    gap: f32,
    axes: Option<[Vec<f32>; 2]>,
    blocked: HashMap<(usize, u32), Vec<(f32, f32)>>,
}

impl Guide {
    pub fn new(cards: &[Rect], gap: f32) -> Self {
        let mut blocks: Vec<_> = cards.iter().map(|r| r.expand(gap)).collect();
        blocks.sort_unstable_by(|a, b| a.top().total_cmp(&b.top()));
        Self {
            blocks,
            gap,
            axes: None,
            blocked: HashMap::new(),
        }
    }

    pub fn route(&mut self, from: Pos2, to: Pos2, searches: &mut usize) -> Option<Vec<Pos2>> {
        let a = from + vec2(self.gap, 0.);
        let b = to - vec2(self.gap, 0.);
        if !self.open_edge(a, a) || !self.open_edge(b, b) {
            return None;
        }
        let mut points = vec![from];
        let corridor = self.corridor(a, b).or_else(|| {
            let mut reverse = self.corridor(b, a)?;
            reverse.reverse();
            Some(reverse)
        });
        points.extend(corridor.or_else(|| {
            if *searches == 0 {
                return None;
            }
            *searches -= 1;
            self.detour(a, b)
        })?);
        points.push(to);
        points.dedup();
        Some(points)
    }

    // Many searches cross the same rows and columns. Merge each scanline's
    // blocked intervals once on demand, leaving the boundaries traversable.
    fn open_edge(&mut self, a: Pos2, b: Pos2) -> bool {
        let axis = usize::from(a.x == b.x);
        let at = a[1 - axis];
        let intervals = self.blocked.entry((axis, at.to_bits())).or_insert_with(|| {
            let mut spans: Vec<_> = self
                .blocks
                .iter()
                .filter(|r| r.min[1 - axis] < at && at < r.max[1 - axis])
                .map(|r| (r.min[axis], r.max[axis]))
                .collect();
            // Vertical spans already follow the blocks' top-to-bottom order.
            if axis == 0 {
                spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
            }
            let mut merged: Vec<(f32, f32)> = Vec::new();
            for (lo, hi) in spans {
                // A socket lead can lie exactly between touching intervals.
                if let Some(last) = merged.last_mut()
                    && lo < last.1
                {
                    last.1 = last.1.max(hi);
                } else {
                    merged.push((lo, hi));
                }
            }
            merged
        });
        let lo = a[axis].min(b[axis]);
        let hi = a[axis].max(b[axis]);
        let i = intervals.partition_point(|&(_, end)| end <= lo);
        intervals.get(i).is_none_or(|&(start, _)| start >= hi)
    }

    // In a long row (including hundreds of outputs to Master), find a
    // common free height in a single sweep instead of searching the grid.
    fn corridor(&mut self, a: Pos2, b: Pos2) -> Option<Vec<Pos2>> {
        // The departure row usually has a clear lane all the way to the
        // edge of a bus group. Avoid jumping across intermediate rows.
        let mid = a.y;
        let mut above = mid;
        let mut below = mid;
        let mut top = f32::NEG_INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        let lo = a.x.min(b.x);
        let hi = a.x.max(b.x);
        for r in &self.blocks {
            if r.top() >= mid && r.top() >= bottom {
                break;
            }
            if r.right() <= lo || r.left() >= hi {
                continue;
            }
            if r.top() >= bottom {
                top = r.top();
            }
            bottom = bottom.max(r.bottom());
            if top < mid && mid < bottom {
                above = top;
                below = bottom;
            }
        }
        let mut heights = [above, below];
        let travel = |y: f32| (a.y - y).abs() + (b.y - y).abs();
        if travel(above) > travel(below) {
            heights.reverse();
        }
        for y in heights {
            let left = pos2(a.x, y);
            let right = pos2(b.x, y);
            // The sweep found a free horizontal boundary. Only the two
            // vertical legs remain, on the columns cached for the leads.
            if self.open_edge(a, left) && self.open_edge(right, b) {
                return Some(vec![a, left, right, b]);
            }
            if above == below {
                break;
            }
        }
        None
    }

    // Search intersections of obstacle boundaries and the two escape points.
    // Store only visited intersections. A turn costs a little extra to avoid
    // staircases across a row of slightly misaligned cards.
    fn detour(&mut self, a: Pos2, b: Pos2) -> Option<Vec<Pos2>> {
        // All cables at this clearance share the same sorted boundaries.
        // Only the two socket coordinates vary from one search to the next.
        let axes = self.axes.get_or_insert_with(|| {
            [0_usize, 1].map(|i| {
                let mut values: Vec<_> = self
                    .blocks
                    .iter()
                    .flat_map(|r| [r.min[i], r.max[i]])
                    .collect();
                values.sort_unstable_by(f32::total_cmp);
                values.dedup();
                values
            })
        });
        let [xs, ys] = [0_usize, 1].map(|i| {
            let mut values = axes[i].clone();
            for value in [a[i], b[i]] {
                if let Err(index) = values.binary_search_by(|x| x.total_cmp(&value)) {
                    values.insert(index, value);
                }
            }
            values
        });
        let origin = (
            xs.iter().position(|&x| x == a.x)?,
            ys.iter().position(|&y| y == a.y)?,
        );
        let point = |(x, y): (usize, usize)| pos2(xs[x], ys[y]);
        let mut queue = BinaryHeap::from([Reverse((0_u32, 0_u32, origin))]);
        let mut visited = HashMap::from([(origin, (0_f32, origin))]);
        let mut closed = HashSet::new();
        while let Some(Reverse((_, _, here @ (x, y)))) = queue.pop() {
            if !closed.insert(here) {
                continue;
            }
            // Irregular manual layouts can have a quadratic grid. Bound
            // the explored portion before trying a narrower clearance.
            if closed.len() > 256 {
                return None;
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
                    || !self.open_edge(start, end)
                {
                    continue;
                }
                visited.insert(next, (travel, here));
                let left = (end.x - b.x).abs() + (end.y - b.y).abs();
                queue.push(Reverse(((travel + left).to_bits(), left.to_bits(), next)));
            }
        }
        None
    }
}

#[test]
fn touching_clearance_boundaries_keep_the_lane_between_rows_open() {
    let cards = [
        Rect::from_min_max(pos2(10., 10.), pos2(110., 40.)),
        Rect::from_min_max(pos2(10., 60.), pos2(110., 90.)),
    ];
    let mut guide = Guide::new(&cards, 10.);
    let mut searches = 0;
    for y in [49., 50., 51.] {
        let route = guide.route(pos2(20., y), pos2(100., y), &mut searches);
        assert_eq!(route.is_some(), y == 50.);
    }
}
