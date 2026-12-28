use super::{BeatRange, CurvePoint, CurveSource, HashSet, Interpolation, MAX_POINTS, identifier};

type Control = [f64; 2];

fn mix(a: Control, b: Control, t: f64) -> Control {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

// De Casteljau evaluates a point and gives both subsegments at the same time.
// Monotone handle times allow bounded bisection even with vertical tangents.
fn split(a: Control, [b, c]: [Control; 2], d: Control, x: f64) -> [Control; 5] {
    let (mut lo, mut hi) = (0., 1.);
    let mut result = [[0.; 2]; 5];
    for _ in 0..54 {
        let t = (lo + hi) * 0.5;
        let (p, q, r) = (mix(a, b, t), mix(b, c, t), mix(c, d, t));
        let (s, u) = (mix(p, q, t), mix(q, r, t));
        let point = mix(s, u, t);
        result = [p, s, point, u, r];
        if point[0] == x {
            break;
        }
        if point[0] < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    result
}

impl CurvePoint {
    pub(super) fn y(&self, stepped: bool) -> f64 {
        if stepped {
            self.step_value.unwrap_or(self.value)
        } else {
            self.value
        }
    }

    fn segment(&self, next: &Self, beat: f64) -> (f64, Option<[Control; 2]>, Option<[Control; 2]>) {
        let end = next.incoming.unwrap_or(next.value);
        match self.curve {
            Interpolation::Bezier => {
                let [a, b, p, c, d] = split(
                    [self.beat, self.value],
                    self.handles.unwrap(),
                    [next.beat, end],
                    beat,
                );
                (p[1], Some([a, b]), Some([c, d]))
            }
            Interpolation::Linear => {
                let t = (beat - self.beat) / (next.beat - self.beat);
                (self.value + (end - self.value) * t, None, None)
            }
            Interpolation::Hold => (self.value, None, None),
        }
    }
}

impl CurveSource {
    pub fn event_count(&self) -> usize {
        self.points.len()
            + self
                .points
                .iter()
                .filter_map(|p| p.midi.as_ref())
                .map(|m| m.before.len())
                .sum::<usize>()
    }

    pub fn validate(&self) -> Result<(), String> {
        if !identifier(&self.id)
            || !(0. < self.length && self.length <= 4096. * 32.)
            || BeatRange::same_beat(0., self.length)
            || self.event_count() > MAX_POINTS
            || self.points.first().is_none_or(|p| p.beat != 0.)
        {
            return Err("Use a valid source ID, a positive length up to 131072 beats and 1 to 20000 points starting at beat zero.".into());
        }
        let mut ids = HashSet::new();
        for (index, p) in self.points.iter().enumerate() {
            if let Some(sequence) = &p.midi {
                let mut next = sequence.order;
                for &(order, value) in sequence.before.iter().rev() {
                    if order >= next || !(0.0..=1.0).contains(&value) {
                        return Err("Use increasing MIDI event order and normalized values.".into());
                    }
                    next = order;
                }
            }
            if !identifier(&p.id) || !ids.insert(&p.id) {
                return Err(format!(
                    "Invalid or duplicate point ID in source '{}'.",
                    self.id
                ));
            }
            let next = self.points.get(index + 1);
            if !(0.0..=self.length).contains(&p.beat)
                || next.is_some_and(|q| q.beat <= p.beat || BeatRange::same_beat(q.beat, p.beat))
            {
                return Err("Order points by distinct beats inside the source.".into());
            }
            if [Some(p.value), p.incoming, p.step_value]
                .into_iter()
                .flatten()
                .any(|v| !(0.0..=1.0).contains(&v))
                || (index == 0 && p.incoming.is_some())
            {
                return Err(
                    "Use normalized values from 0 to 1. The first point has no incoming segment."
                        .into(),
                );
            }
            match (p.curve, p.handles, next) {
                (Interpolation::Bezier, Some([[x1, y1], [x2, y2]]), Some(q))
                    if p.beat <= x1
                        && x1 <= x2
                        && x2 <= q.beat
                        && (0.0..=1.0).contains(&y1)
                        && (0.0..=1.0).contains(&y2) => {}
                (Interpolation::Linear | Interpolation::Hold, None, _) => {}
                _ => {
                    return Err(format!(
                        "Point '{}' needs two ordered, in-range handles only for an outgoing Bezier segment.",
                        p.id
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn at(&self, beat: f64, stepped: bool) -> Option<f64> {
        if !(0.0..=self.length).contains(&beat) {
            return None;
        }
        let i = self
            .points
            .partition_point(|p| p.beat < beat || BeatRange::same_beat(p.beat, beat));
        let p = self.points.get(i.checked_sub(1)?)?;
        if !stepped
            && beat > p.beat
            && let Some(q) = self.points.get(i)
        {
            if p.curve == Interpolation::Bezier && p.handles.is_none() {
                return None;
            }
            return Some(p.segment(q, beat).0);
        }
        Some(p.y(stepped))
    }

    // Split the original segment without changing either side. Reuse a boundary
    // point if present, including the original right-hand ID and outgoing handles.
    fn boundary(&mut self, beat: f64, id: String) -> usize {
        let i = self
            .points
            .partition_point(|p| p.beat < beat && !BeatRange::same_beat(p.beat, beat));
        if self
            .points
            .get(i)
            .is_some_and(|p| BeatRange::same_beat(p.beat, beat))
        {
            return i;
        }
        let left = &self.points[i - 1];
        let held = left.y(true);
        let (value, before, after) = self
            .points
            .get(i)
            .map_or((left.value, None, None), |right| left.segment(right, beat));
        let guard = CurvePoint {
            id,
            beat,
            value,
            curve: left.curve,
            handles: after,
            incoming: None,
            step_value: (held != value).then_some(held),
            midi: None,
        };
        self.points[i - 1].handles = before;
        self.points.insert(i, guard);
        i
    }

    /// Replace [start,end) in local beats. Include the last beat when editing
    /// through the source end. Only publish the result after full validation.
    pub fn replace_range(
        &self,
        range: BeatRange,
        mut points: Vec<CurvePoint>,
    ) -> Result<Self, String> {
        self.validate()?;
        if !range.within(self.length)
            || points.len() > MAX_POINTS
            || points
                .first()
                .is_none_or(|p| !BeatRange::same_beat(p.beat, range.start))
            || points.iter().any(|p| {
                p.beat < range.start
                    || p.beat > range.end
                    || (range.end < self.length && BeatRange::same_beat(p.beat, range.end))
            })
        {
            return Err("Start the stroke at the range start and keep it inside the half-open source range.".into());
        }
        let mut result = self.clone();
        let end = if range.end == self.length {
            result.points.len()
        } else {
            let used: HashSet<_> = self
                .points
                .iter()
                .chain(&points)
                .map(|p| p.id.as_str())
                .collect();
            let id = (1..)
                .map(|n| format!("guard{n}"))
                .find(|s| !used.contains(s.as_str()))
                .unwrap();
            let index = result.boundary(range.end, id);
            // The original left limit belonged to the segment being replaced.
            result.points[index].incoming = None;
            index
        };
        let count = result.points.len();
        let start = result.boundary(range.start, String::new());
        let old = &result.points[start];
        let incoming = old.incoming.unwrap_or(old.value);
        if points[0]
            .incoming
            .is_some_and(|y| start == 0 || y != incoming)
        {
            return Err("The first stroke point cannot change the preceding segment.".into());
        }
        points[0].beat = old.beat;
        points[0].incoming = (start != 0
            && points[0].value != incoming
            && result.points[start - 1].curve != Interpolation::Hold)
            .then_some(incoming);
        result
            .points
            .splice(start..end + (result.points.len() - count), points);
        result.validate()?;
        Ok(result)
    }
}
