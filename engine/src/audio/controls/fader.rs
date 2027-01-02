use super::{Compiler, Lanes, Parameter, Track};

// The graph may have primed several loop passes before the first audible
// frame. Count unwrapped input frames, including the final pipeline drain.
#[derive(Clone, Copy, Default)]
pub(in super::super) struct StripClock {
    first: u64,
    end: u64,
    restart: Option<u64>,
    elapsed: u64,
    paused: bool,
}

impl StripClock {
    pub(in super::super) fn new(first: u64, end: u64, restart: Option<u64>) -> Self {
        Self {
            first,
            end,
            restart,
            elapsed: 0,
            paused: false,
        }
    }

    pub(in super::super) fn advance(&mut self, frames: usize) {
        if !self.paused {
            self.elapsed += frames as u64;
        }
    }

    pub(in super::super) fn paused(self) -> Self {
        Self {
            paused: true,
            ..self
        }
    }

    pub(in super::super) fn at(self, offset: usize, latency: usize) -> Option<u64> {
        let offset = if self.paused { 0 } else { offset };
        let frame = self.first + (self.elapsed + offset as u64).checked_sub(latency as u64)?;
        if frame < self.end {
            return Some(frame);
        }
        let start = self.restart?;
        Some(start + (frame - self.end) % (self.end - start))
    }

    /// First input frame, playing flag and distance to the next transport
    /// discontinuity. Pin stopped contexts at the selection edges.
    pub(in super::super) fn span(
        self,
        offset: usize,
        latency: usize,
        max: usize,
    ) -> (u64, bool, usize) {
        if self.paused {
            let pinned = self
                .at(0, latency)
                .unwrap_or(if self.elapsed < latency as u64 {
                    self.first
                } else {
                    self.end
                });
            return (pinned, false, max);
        }
        if let Some(frame) = self.at(offset, latency) {
            (frame, true, max.min((self.end - frame) as usize))
        } else if self.elapsed + (offset as u64) < latency as u64 {
            (
                self.first,
                false,
                max.min(latency - (self.elapsed as usize + offset)),
            )
        } else {
            (self.end, false, max)
        }
    }
}

type Pair = [f32; 2];

struct Point {
    frame: u64,
    value: Pair,
}

pub(in super::super) struct Fader {
    base: Pair,
    points: Vec<Point>,
}

impl Fader {
    pub(super) fn compile(c: &mut Compiler, track: &Track, lanes: &Lanes) -> Result<Self, String> {
        let base = [track.gain_db, track.pan];
        let mut result = Self {
            base,
            points: Vec::new(),
        };
        if track.automation.is_empty()
            && lanes.gain.global().next().is_none()
            && lanes.pan.global().next().is_none()
        {
            return Ok(result);
        }
        let at = |beat: f64| {
            let gain = lanes
                .gain
                .at(beat)
                .or_else(|| Parameter::Gain.point_at(track, beat));
            let pan = lanes
                .pan
                .at(beat)
                .or_else(|| Parameter::Pan.point_at(track, beat));
            [
                gain.map_or(base[0], |v| v as f32),
                pan.map_or(base[1], |v| v as f32),
            ]
        };

        // Split at every discontinuity and tempo/meter change. A point can
        // round to a frame just before its beat. Use its exact beat there.
        let mut cuts = vec![(0, 0.), (c.frame(c.project.beats()), c.project.beats())];
        for beat in track
            .automation
            .iter()
            .map(|p| p.beat)
            .chain(c.project.time_map.tempos.iter().map(|p| p.beat))
            .chain(c.project.time_map.meters.iter().map(|p| p.beat))
        {
            cuts.push((c.frame(beat), beat));
        }
        for (i, s) in lanes.gain.global().chain(lanes.pan.global()) {
            c.reserve(s.points.len())?;
            for point in &s.points {
                let beat = i.project_beat(s, point.beat);
                cuts.push((c.frame(beat), beat));
            }
            let end = i.start + i.length;
            let frame = c.frame(end);
            cuts.push((frame, end));
            // Both instance endpoints are readable. Resume the underlying
            // lane on the next frame, unless a touching instance took over.
            cuts.push((frame + 1, c.beat(frame + 1)));
        }
        cuts.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.total_cmp(&a.1)));
        cuts.dedup_by_key(|p| p.0);
        for (idx, &(frame, beat)) in cuts.iter().enumerate() {
            c.reserve(1)?;
            let value = at(beat);
            result.points.push(Point { frame, value });
            if let Some(&(next, _)) = cuts.get(idx + 1)
                && next > frame + 1
            {
                let last = next - 1;
                let end = at(c.beat(last));
                result.split(c, &at, frame, value, last, end)?;
            }
        }
        Ok(result)
    }

    // Flatten curved sections on the control thread. Probe both sides of
    // the midpoint to catch S-shaped Béziers. Limit the size of a linear
    // step too, so converting endpoints to stereo gains remains accurate.
    fn split(
        &mut self,
        c: &mut Compiler,
        at: &impl Fn(f64) -> Pair,
        start: u64,
        a: Pair,
        end: u64,
        b: Pair,
    ) -> Result<(), String> {
        let width = end - start;
        if width > 1
            && ((a[0] - b[0]).abs() > 0.25
                || (a[1] - b[1]).abs() > 0.01
                || (1..=3).any(|k| {
                    let d = (width * k / 4).max(1);
                    let actual = at(c.beat(start + d));
                    let predicted = interpolate(a, b, d, width);
                    (actual[0] - predicted[0]).abs() > 0.001
                        || (actual[1] - predicted[1]).abs() > 0.00001
                }))
        {
            let mid = start + width / 2;
            let value = at(c.beat(mid));
            self.split(c, at, start, a, mid, value)?;
            self.split(c, at, mid, value, end, b)?;
        } else {
            c.reserve(1)?;
            self.points.push(Point {
                frame: end,
                value: b,
            });
        }
        Ok(())
    }

    pub(in super::super) fn prepare(&mut self, coefficients: impl Fn(Pair) -> Pair) {
        self.base = coefficients(self.base);
        for point in &mut self.points {
            point.value = coefficients(point.value);
        }
    }

    pub(in super::super) fn at(&self, frame: Option<u64>) -> Pair {
        let Some(frame) = frame.filter(|_| !self.points.is_empty()) else {
            return self.base;
        };
        let i = self.points.partition_point(|p| p.frame <= frame);
        let a = &self.points[i - 1];
        match self.points.get(i) {
            Some(b) => interpolate(a.value, b.value, frame - a.frame, b.frame - a.frame),
            None => a.value,
        }
    }
}

fn interpolate(a: Pair, b: Pair, offset: u64, width: u64) -> Pair {
    let t = offset as f32 / width as f32;
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}
