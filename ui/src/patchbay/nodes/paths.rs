//! Cubic cables in world points. Keep one flattened centerline for clipping,
//! styling and picking, independent of the camera and the dash pattern.
mod guide;

use super::*;
use guide::Guide;

#[derive(Debug)]
pub(super) struct Path {
    pub points: Vec<Pos2>,
    pub bounds: Rect,
}

impl Path {
    pub fn new(mut points: Vec<Pos2>) -> Self {
        points.dedup();
        let mut bounds = Rect::NOTHING;
        for &point in &points {
            bounds.extend_with(point);
        }
        Self { points, bounds }
    }

    fn clear(&self, cards: &[Rect]) -> bool {
        cards.iter().all(|&card| {
            let card = card.shrink(0.01);
            !card.intersects(self.bounds)
                || self
                    .points
                    .windows(2)
                    .all(|p| clip_segment(p[0], p[1], card).is_none())
        })
    }

    pub fn distance_sq(&self, point: Pos2) -> f32 {
        self.points
            .windows(2)
            .map(|p| {
                let d = p[1] - p[0];
                let t = ((point - p[0]).dot(d) / d.length_sq()).clamp(0., 1.);
                point.distance_sq(p[0] + d * t)
            })
            .fold(f32::INFINITY, f32::min)
    }

    pub fn visible(&self, clip: Rect) -> impl Iterator<Item = [Pos2; 2]> + '_ {
        self.points
            .windows(2)
            .filter_map(move |p| clip_segment(p[0], p[1], clip))
    }
}

// Clamping both coordinates independently changes the slope of a diagonal.
// Clip the parameter interval before generating any dots, dashes or hit areas.
fn clip_segment(a: Pos2, b: Pos2, clip: Rect) -> Option<[Pos2; 2]> {
    if !Rect::from_two_pos(a, b).intersects(clip) {
        return None;
    }
    if clip.contains(a) && clip.contains(b) {
        return Some([a, b]);
    }
    let d = b - a;
    let (mut enter, mut exit) = (0_f32, 1_f32);
    for i in 0..2 {
        if d[i] != 0. {
            let u = (clip.min[i] - a[i]) / d[i];
            let v = (clip.max[i] - a[i]) / d[i];
            enter = enter.max(u.min(v));
            exit = exit.min(u.max(v));
        }
    }
    (enter < exit).then(|| {
        [
            if enter == 0. { a } else { a + d * enter },
            if exit == 1. { b } else { a + d * exit },
        ]
    })
}

fn cubic(points: &mut Vec<Pos2>, controls: [Pos2; 4]) {
    let curve = epaint::CubicBezierShape::from_points_stroke(
        controls,
        false,
        Color32::TRANSPARENT,
        Stroke::NONE,
    );
    // The camera zooms to 4x. Stay below one screen point even there.
    points.extend(curve.flatten(Some(0.15)));
}

fn direct(from: Pos2, to: Pos2, parallel: usize) -> Path {
    let mut points = Vec::new();
    let d = to - from;
    let handle = vec2((d.x.abs() * 0.5).max(24.).min(d.x.abs() * 0.75), 0.);
    if parallel == 0 {
        cubic(&mut points, [from, from + handle, to - handle, to]);
    } else {
        // Split the original cubic at t=1/2. Displace the common knot and
        // both of its handles together, keeping the same tangent on each side.
        let distance = parallel.div_ceil(2) as f32 * if parallel % 2 == 1 { 13. } else { -13. };
        let mut offset = vec2(-d.y, d.x).normalized() * distance;
        // Squeeze the fan progressively in narrow vertical gutters. A hard
        // clamp would put every outer cable on the very same centerline.
        let limit = d.x * 0.25;
        if offset.x.abs() > limit {
            let excess = offset.x.abs() - limit;
            offset.x = offset.x.signum() * (limit + 0.5 * limit * excess / (limit + excess));
        }
        let mid = from.lerp(to, 0.5) + offset;
        let tangent = (d - handle) * 0.25;
        cubic(&mut points, [from, from + handle * 0.5, mid - tangent, mid]);
        cubic(&mut points, [mid, mid + tangent, to - handle * 0.5, to]);
    }
    Path::new(points)
}

fn smooth(guide: &[Pos2], limit: f32) -> Path {
    let mut points = vec![guide[0]];
    for (i, corner) in guide.windows(3).enumerate() {
        let [a, turn, b] = [corner[0], corner[1], corner[2]];
        let reach = |p: Pos2, end: bool| {
            let fraction: f32 = if end { 1. } else { 0.5 };
            turn.lerp(p, fraction.min(limit / turn.distance(p)))
        };
        let start = reach(a, i == 0);
        let end = reach(b, i + 3 == guide.len());
        cubic(
            &mut points,
            [start, start.lerp(turn, 0.65), end.lerp(turn, 0.65), end],
        );
    }
    points.push(*guide.last().unwrap());
    Path::new(points)
}

#[derive(Default)]
pub(super) struct Lanes {
    pairs: HashMap<([u32; 2], [u32; 2]), Lane>,
    arrivals: HashMap<[u32; 2], usize>,
}

impl Lanes {
    // Count actual sockets, including several insert addresses sharing one
    // folded diamond. Cable order comes from the document, never a HashMap.
    pub fn next(&mut self, from: Pos2, to: Pos2) -> Lane {
        let key = |p: Pos2| [p.x.to_bits(), p.y.to_bits()];
        let arrival = self.arrivals.entry(key(to)).or_default();
        // Stagger independent sources entering a common bus. Once a pair
        // exists, give every parallel cable its own successive clearance.
        let pair = self.pairs.entry((key(from), key(to))).or_insert(Lane {
            parallel: 0,
            first: *arrival % 4,
        });
        let lane = *pair;
        pair.parallel += 1;
        *arrival += 1;
        lane
    }
}

#[derive(Clone, Copy)]
pub(super) struct Lane {
    parallel: usize,
    first: usize,
}

pub(super) struct Router {
    cards: Vec<Rect>,
    guides: HashMap<u32, Guide>,
}

impl Router {
    pub fn new(rects: &HashMap<String, Rect>) -> Self {
        Self {
            cards: rects.values().copied().collect(),
            guides: HashMap::new(),
        }
    }

    pub fn route(&mut self, from: Pos2, to: Pos2, lane: Lane) -> Path {
        // While dragging over a card or moving overlapping cards there
        // may be no legal exit. Avoid searching every clearance for it.
        if self.cards.iter().any(|r| {
            let inside = r.shrink(0.01);
            inside.contains(from) || inside.contains(to)
        }) {
            return attached(from, to);
        }
        if to.x > from.x {
            let path = direct(from, to, lane.parallel);
            if path.clear(&self.cards) {
                return path;
            }
        }
        // Start with odd clearances so halving in a tight passage never
        // reproduces another parallel cable's clearance. Share each grid.
        let mut gap = 7. + 8. * (lane.first + lane.parallel) as f32;
        while gap >= 0.5 {
            let guide = self
                .guides
                .entry(gap.to_bits())
                .or_insert_with(|| Guide::new(&self.cards, gap));
            if let Some(bends) = guide.route(from, to) {
                // Keep corners local even if a row spans thousands of points.
                let path = smooth(&bends, 72.);
                if path.clear(&self.cards) {
                    return path;
                }
                // A wide inside bend can cut the corner of a third card.
                let tight = smooth(&bends, gap * 2.);
                if tight.clear(&self.cards) {
                    return tight;
                }
            }
            gap *= 0.5;
        }
        attached(from, to)
    }
}

fn attached(from: Pos2, to: Pos2) -> Path {
    let handle = vec2(((to.x - from.x).abs() * 0.5).max(24.), 0.);
    let mut points = Vec::new();
    cubic(&mut points, [from, from + handle, to - handle, to]);
    Path::new(points)
}
