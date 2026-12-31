//! Cubic cables in world points. Keep one flattened centerline for clipping,
//! styling and picking, independent of the camera and the dash pattern.
mod guide;
mod visibility;

use super::*;
use guide::Guide;

// Most sampled segments span a fraction of one column. Keep the furthest
// right edge through each index so a wide card can overlap later columns.
#[derive(Default)]
pub(super) struct Obstacles {
    interiors: Vec<Rect>,
    right: Vec<f32>,
}

impl Obstacles {
    pub(super) fn new(cards: &[Rect]) -> Self {
        let mut interiors: Vec<_> = cards.iter().map(|r| r.shrink(0.01)).collect();
        interiors.sort_unstable_by(|a, b| a.left().total_cmp(&b.left()));
        let mut edge = f32::NEG_INFINITY;
        let right = interiors
            .iter()
            .map(|r| {
                edge = edge.max(r.right());
                edge
            })
            .collect();
        Self { interiors, right }
    }

    fn overlapping(&self, span: Rect) -> impl Iterator<Item = Rect> + '_ {
        let first = self.right.partition_point(|&x| x < span.left());
        self.interiors[first..]
            .iter()
            .copied()
            .take_while(move |r| r.left() <= span.right())
            .filter(move |r| span.intersects(*r))
    }

    fn intersects(&self, span: Rect) -> bool {
        self.overlapping(span).next().is_some()
    }
}

#[derive(Debug)]
pub(super) struct Path {
    pub points: Vec<Pos2>,
    pub bounds: Rect,
    pub exposure: visibility::Exposure,
    exposed: Option<Vec<[Pos2; 2]>>,
}

impl Path {
    pub fn new(mut points: Vec<Pos2>) -> Self {
        points.dedup();
        let mut bounds = Rect::NOTHING;
        for &point in &points {
            bounds.extend_with(point);
        }
        Self {
            points,
            bounds,
            exposure: visibility::Exposure::default(),
            exposed: None,
        }
    }

    fn blocked(&self, cards: &Obstacles) -> bool {
        cards.intersects(self.bounds)
            && self.points.windows(2).any(|p| {
                cards
                    .overlapping(Rect::from_two_pos(p[0], p[1]))
                    .any(|card| clip_overlap(p[0], p[1], card).is_some())
            })
    }

    pub fn follow(&self, from: Pos2, to: Pos2) -> Self {
        let Some((&a, &b)) = self.points.first().zip(self.points.last()) else {
            return attached(from, to);
        };
        if self.points.len() <= 2 || self.exposure.length <= 0. {
            return attached(from, to);
        }
        let mut points = Vec::with_capacity(self.points.len());
        points.push(from);
        let mut distance = 0.;
        for pair in self.points[..self.points.len() - 1].windows(2) {
            distance += pair[0].distance(pair[1]);
            let t = distance / self.exposure.length;
            points.push(pair[1] + (from - a) * (1. - t) + (to - b) * t);
        }
        points.push(to);
        Self::new(points)
    }

    pub fn pickable(&self) -> impl Iterator<Item = [Pos2; 2]> + '_ {
        let points = if self.exposed.is_none() {
            self.points.as_slice()
        } else {
            &[]
        };
        points
            .windows(2)
            .map(|p| [p[0], p[1]])
            .chain(self.exposed.iter().flatten().copied())
    }

    pub fn distance_sq(&self, point: Pos2) -> f32 {
        self.pickable()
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
pub(super) fn clip_segment(a: Pos2, b: Pos2, clip: Rect) -> Option<[Pos2; 2]> {
    if !Rect::from_two_pos(a, b).intersects(clip) {
        return None;
    }
    clip_overlap(a, b, clip)
}

fn clip_overlap(a: Pos2, b: Pos2, clip: Rect) -> Option<[Pos2; 2]> {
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
            let fraction: f32 = if end { 0.4 } else { 0.5 };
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
    obstacles: Obstacles,
    guides: HashMap<u32, Guide>,
}

impl Router {
    pub fn new(rects: &HashMap<String, Rect>) -> Self {
        let cards: Vec<_> = rects.values().copied().collect();
        Self {
            obstacles: Obstacles::new(&cards),
            cards,
            guides: HashMap::new(),
        }
    }

    pub fn route(&mut self, from: Pos2, to: Pos2, lane: Lane) -> Path {
        // A free pointer can be inside a card. There is no unobstructed
        // endpoint to search for until it snaps to a socket.
        let covered = |p| self.obstacles.intersects(Rect::from_two_pos(p, p));
        if covered(from) || covered(to) {
            return attached(from, to).measure(&self.obstacles);
        }

        let mut best = None;
        // A direct cubic on a long row can cross hundreds of cards.
        // Postpone detailed clipping until it could actually be chosen.
        let mut fallback = None;
        if to.x > from.x {
            let path = direct(from, to, lane.parallel);
            if path.blocked(&self.obstacles) {
                fallback = Some(path);
            } else {
                let path = path.measure(&Obstacles::default());
                if path.clear() {
                    return path;
                }
                best = Some(path);
            }
        }
        let mut consider = |path: Path| {
            let path = path.measure(&self.obstacles);
            if path.clear() {
                return Some(path);
            }
            if best.as_ref().is_none_or(|p| path.cost() < p.cost()) {
                best = Some(path);
            }
            None
        };
        // Reserve a horizontal lead at each socket, then fan out into
        // separate lanes. Halving odd clearances keeps parallel lanes apart.
        let mut gap = 13. + 2. * lane.first as f32 + 8. * lane.parallel as f32;
        let mut searches = 2;
        while gap >= 0.5 {
            let guide = self
                .guides
                .entry(gap.to_bits())
                .or_insert_with(|| Guide::new(&self.cards, gap));
            if let Some(bends) = guide.route(from, to, &mut searches)
                && let Some(path) =
                    consider(smooth(&bends, 72.)).or_else(|| consider(smooth(&bends, gap * 1.5)))
            {
                return path;
            }
            gap *= 0.5;
        }
        // A bounded search can run out of intersections on an irregular
        // manual board. Compare both outside lanes before accepting a
        // hidden run. Favor a shallow corner over cutting through a card.
        let lead = vec2(13. + 2. * lane.first as f32, 0.);
        let a = from + lead;
        let b = to - lead;
        let bounds = self
            .cards
            .iter()
            .fold(Rect::from_two_pos(a, b), |r, &card| r.union(card));
        for y in [bounds.top() - lead.x, bounds.bottom() + lead.x] {
            let turns = [from, a, pos2(a.x, y), pos2(b.x, y), b, to];
            if a.x != b.x
                && let Some(path) = consider(smooth(&turns, 18.))
            {
                return path;
            }
        }
        if let Some(path) = fallback
            && let Some(clear) = consider(path)
        {
            return clear;
        }
        best.unwrap_or_else(|| attached(from, to).measure(&self.obstacles))
    }
}

fn attached(from: Pos2, to: Pos2) -> Path {
    let handle = vec2(((to.x - from.x).abs() * 0.5).max(24.), 0.);
    let mut points = Vec::new();
    cubic(&mut points, [from, from + handle, to - handle, to]);
    Path::new(points)
}
