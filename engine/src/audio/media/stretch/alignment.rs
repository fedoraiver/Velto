//! Compare a short strip around the middle of the overlap. Both grains
//! follow the same pitch integral, so candidates differ by a translation
//! on the native clock even when the pitch changes during the overlap.
use super::{Reader, SourceClock, Stereo};

pub(super) struct Search {
    reference: Vec<Stereo>,
    candidates: Vec<Stereo>,
}

impl Search {
    pub(super) fn new(native: u64) -> Self {
        let limit = (native / 100).min(4096) as usize;
        Self {
            reference: Vec::with_capacity(limit),
            candidates: Vec::with_capacity(3 * limit),
        }
    }

    pub(super) fn shift(
        &mut self,
        reader: &mut Reader<'_>,
        clock: &SourceClock,
        reverse: bool,
        length: f64,
        left: f64,
        right: f64,
        travel: f64,
    ) -> Result<f64, String> {
        let a = left + 0.5 * travel;
        let b = right - 0.5 * travel;
        let native = clock.native as f64;
        let width = (0.010 * native)
            .min(travel)
            .min(2. * a.min(length - a))
            .min(2. * b.min(length - b))
            .min(4096.) as usize;
        let radius = (0.010 * native)
            .min(right.min(length - right))
            .min(b.min(length - b) - 0.5 * width as f64)
            .min(4096.) as usize;
        if width < 4 || radius == 0 {
            return Ok(0.);
        }

        let mut gather = |frames: &mut Vec<Stereo>, center: f64, count: usize| {
            let first = center - 0.5 * (count - 1) as f64;
            frames.clear();
            for i in 0..count {
                frames.push(clock.read_distance(reader, reverse, first + i as f64)?);
            }
            Ok::<_, String>(())
        };
        gather(&mut self.reference, a, width)?;
        gather(&mut self.candidates, b, width + 2 * radius)?;
        Ok(self.best(radius, (clock.native / 24000).max(1) as usize))
    }

    fn best(&self, radius: usize, stride: usize) -> f64 {
        // Sum channel correlations, never downmix. Opposite-polarity stereo
        // must have the same influence on alignment as dual mono.
        let skip = self.reference.len().div_ceil(64);
        let score = |start: usize| {
            let mut dot = 0.;
            let mut energy = 0.;
            for (a, b) in self
                .reference
                .iter()
                .zip(&self.candidates[start..])
                .step_by(skip)
            {
                for channel in 0..2 {
                    let x = f64::from(a[channel]);
                    let y = f64::from(b[channel]);
                    dot += x * y;
                    energy += x * x + y * y;
                }
            }
            let offset = start.abs_diff(radius) as f64 / radius as f64;
            2. * dot / energy.max(f64::MIN_POSITIVE) - 0.01 * offset * offset
        };
        // Prefer the mapped position for silence and weak matches. Refine
        // the best coarse lag to native then fractional-frame precision.
        let mut best = radius;
        let mut peak = score(best).max(0.1);
        for i in (0..=2 * radius).step_by(stride) {
            let value = score(i);
            if value > peak {
                best = i;
                peak = value;
            }
        }
        for i in best.saturating_sub(stride)..=(best + stride).min(2 * radius) {
            let value = score(i);
            if value > peak {
                best = i;
                peak = value;
            }
        }
        let shift = best as f64 - radius as f64;
        if peak <= 0.1 || best == 0 || best == 2 * radius {
            return shift;
        }
        let before = score(best - 1);
        let after = score(best + 1);
        let curvature = 2. * peak - before - after;
        if curvature > 1e-12 {
            shift + (0.5 * (after - before) / curvature).clamp(-0.5, 0.5)
        } else {
            shift
        }
    }
}
