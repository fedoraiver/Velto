//! Streaming stereo measurements for ITU-R BS.1770. Construct off the audio
//! thread. The caller owns block history and decides when to evaluate gates.
use std::f64::consts::PI;

const OFFSET: f64 = -0.691;

/// Energy of each complete 400 ms window, advanced by 100 ms. Both stereo
/// channels carry weight 1.0, so add their powers without averaging them.
pub struct Meter {
    filters: [[Biquad; 2]; 2],
    peak: TruePeak,
    hop: u32,
    remaining: u32,
    energy: f64,
    history: [f64; 4],
    hops: usize,
}

impl Meter {
    pub fn new(rate: u32) -> Self {
        let hop = (rate + 5) / 10;
        Self {
            filters: [weighting(rate); 2],
            peak: TruePeak::new(rate),
            hop,
            remaining: hop,
            energy: 0.,
            history: [0.; 4],
            hops: 0,
        }
    }

    /// Supply one finite stereo frame. Returns linear mean square only when
    /// a complete gating window closes, regardless of caller block boundaries.
    pub fn push(&mut self, frame: [f32; 2]) -> Option<f64> {
        let frame = frame.map(f64::from);
        self.peak.push(frame);
        for (sample, [shelf, high_pass]) in frame.into_iter().zip(&mut self.filters) {
            let weighted = high_pass.step(shelf.step(sample));
            self.energy += weighted * weighted;
        }
        self.remaining -= 1;
        if self.remaining != 0 {
            return None;
        }
        self.remaining = self.hop;
        self.history[self.hops % 4] = std::mem::take(&mut self.energy);
        self.hops += 1;
        (self.hops >= 4).then(|| self.history.iter().sum::<f64>() / (4. * f64::from(self.hop)))
    }

    /// Maximum absolute amplitude over both channels, including sample peaks.
    pub fn true_peak_linear(&self) -> f64 {
        self.peak.maximum
    }

    /// Flush only the interpolator. Zero extension never lengthens the
    /// programme, produces extra PCM or completes a partial loudness window.
    pub fn finish(mut self) -> f64 {
        for _ in 1..TAPS {
            self.peak.push([0.; 2]);
        }
        self.true_peak_linear()
    }

    /// Bound the change in a filtered peak from one unit of sample error.
    pub(super) fn peak_error_factor(&self) -> f64 {
        self.peak.phases[..self.peak.count]
            .iter()
            .map(|row| row.iter().map(|x| x.abs()).sum::<f64>())
            .fold(1., f64::max)
    }
}

/// BS.1770 Annex 1, equations 5–7. Compare power instead of taking a
/// logarithm per block. Ten LU below the first mean is one tenth its power.
pub fn integrated_lufs(blocks: &[f64]) -> Option<f64> {
    let mean_above = |gate| {
        let mut total = 0.;
        let mut count = 0u64;
        for &power in blocks {
            if power > gate {
                total += power;
                count += 1;
            }
        }
        (count != 0).then(|| total / count as f64)
    };
    let absolute = 10f64.powf((-70. - OFFSET) / 10.);
    let relative = mean_above(absolute)? / 10.;
    let power = mean_above(absolute.max(relative))?;
    Some(OFFSET + 10. * power.log10())
}

#[derive(Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    delay: [f64; 2],
}

impl Biquad {
    fn step(&mut self, input: f64) -> f64 {
        let output = self.b[0] * input + self.delay[0];
        self.delay[0] = self.b[1] * input - self.a[0] * output + self.delay[1];
        self.delay[1] = self.b[2] * input - self.a[1] * output;
        output
    }
}

// De Man's bilinear design reproduces the BS.1770 Annex 1 tables at 48 kHz.
// Recompute at the file rate and retain the RLB stage's unit numerator.
fn weighting(rate: u32) -> [Biquad; 2] {
    let section = |frequency: f64, q: f64, gain: Option<f64>| {
        let k = (PI * frequency / f64::from(rate)).tan();
        let k2 = k * k;
        let d = 1. + k / q + k2;
        let b = match gain {
            Some(db) => {
                let high = 10f64.powf(db / 20.);
                let middle = high.powf(0.4996667741545416) * k / q;
                [high + middle + k2, 2. * (k2 - high), high - middle + k2].map(|v| v / d)
            }
            None => [1., -2., 1.],
        };
        Biquad {
            b,
            a: [2. * (k2 - 1.) / d, (1. - k / q + k2) / d],
            delay: [0.; 2],
        }
    };
    [
        section(
            1681.974450955533,
            0.7071752369554196,
            Some(3.999843853973347),
        ),
        section(38.13547087602444, 0.5003270373238773, None),
    ]
}

// Annex 2 interpolation in floating point. Use a Blackman-windowed sinc
// low-pass per fractional phase. The integer phase is the original sample.
// 8x at 44.1 kHz and 4x at 48/96 kHz keep the grid at or above 192 kHz.
pub(crate) const TAPS: usize = 48;

struct TruePeak {
    phases: [[f64; TAPS]; 7],
    count: usize,
    history: [[f64; 2]; 2 * TAPS],
    next: usize,
    maximum: f64,
}

impl TruePeak {
    fn new(rate: u32) -> Self {
        let factor = if rate < 48000 { 8 } else { 4 };
        let mut phases = [[0.; TAPS]; 7];
        for (phase, row) in phases[..factor - 1].iter_mut().enumerate() {
            let fraction = (phase + 1) as f64 / factor as f64;
            let radius = TAPS as f64 / 2.;
            for (index, tap) in row.iter_mut().enumerate() {
                let x = PI * (index as f64 + 1. - radius - fraction);
                let angle = x / radius;
                let window = 0.42 + 0.5 * angle.cos() + 0.08 * (2. * angle).cos();
                *tap = window * x.sin() / x;
            }
            let dc = row.iter().sum::<f64>();
            for tap in row {
                *tap /= dc;
            }
        }
        Self {
            phases,
            count: factor - 1,
            history: [[0.; 2]; 2 * TAPS],
            next: 0,
            maximum: 0.,
        }
    }

    fn push(&mut self, frame: [f64; 2]) {
        self.maximum = self.maximum.max(frame[0].abs()).max(frame[1].abs());
        // Mirror the ring so every convolution sees one contiguous slice.
        self.history[self.next] = frame;
        self.history[self.next + TAPS] = frame;
        self.next = (self.next + 1) % TAPS;
        let window = &self.history[self.next..self.next + TAPS];
        for row in &self.phases[..self.count] {
            let mut left = 0.;
            let mut right = 0.;
            for (&tap, &[l, r]) in row.iter().zip(window) {
                left += l * tap;
                right += r * tap;
            }
            self.maximum = self.maximum.max(left.abs()).max(right.abs());
        }
    }
}
