//! Instance-local knot transforms. One compiler feeds sampling, previews and bake.
use super::*;
use std::borrow::Cow;

pub const MAX_STAGES: usize = 16;
pub const MAX_EXPANDED_POINTS: usize = 80_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurvePreset {
    pub id: String,
    pub chain: Vec<CurveStage>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurveStage {
    /// Stable within this instance or preset.
    pub id: String,
    pub enabled: bool,
    pub effect: CurveEffect,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum CurveEffect {
    /// Fit this many complete cycles inside the instance.
    Loop {
        cycles: u16,
    },
    /// Add to normalized values, clipping each control to [0,1].
    Offset {
        amount: f64,
    },
    Invert,
    /// Multiply normalized values by 0 to 8.
    Strength {
        factor: f64,
    },
    /// Mix each interior knot toward the mean of its neighbors.
    Smooth {
        amount: f64,
    },
    /// Snap interior knot times from instance start, in project beats.
    QuantizeTime {
        beats: f64,
    },
    /// Snap normalized values.
    QuantizeValue {
        step: f64,
    },
}

pub(super) fn validate_chain(chain: &[CurveStage]) -> Result<(), String> {
    if chain.len() > MAX_STAGES {
        return Err("Use at most 16 stages per curve chain.".into());
    }
    let mut ids = HashSet::new();
    for stage in chain {
        if !identifier(&stage.id) || !ids.insert(&stage.id) {
            return Err("Choose unique stage IDs within a chain.".into());
        }
        use CurveEffect::*;
        let valid = match stage.effect {
            Loop { cycles } => (2..=256).contains(&cycles),
            Offset { amount } => (-1.0..=1.0).contains(&amount),
            Invert => true,
            Strength { factor } => (0.0..=8.0).contains(&factor),
            Smooth { amount } => (0.0..=1.0).contains(&amount),
            QuantizeTime { beats } => (1e-9..=131072.).contains(&beats),
            QuantizeValue { step } => (1e-9..=1.).contains(&step),
        };
        if !valid {
            return Err(format!("Invalid parameter for curve stage '{}'.", stage.id));
        }
    }
    Ok(())
}

impl Curves {
    pub(super) fn validate_presets(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        if self.presets.len() > 128 {
            return Err("Use at most 128 curve presets.".into());
        }
        for preset in &self.presets {
            if !identifier(&preset.id) || !ids.insert(&preset.id) || preset.chain.is_empty() {
                return Err("Use unique preset IDs and nonempty chains.".into());
            }
            validate_chain(&preset.chain)?;
        }
        Ok(())
    }
}

impl CurveInstance {
    /// Compile once on the control thread for repeated reads. Coordinates remain
    /// in local source beats. native_points deliberately exposes the editable input.
    pub fn effective_source<'s>(
        &self,
        source: &'s CurveSource,
    ) -> Result<Cow<'s, CurveSource>, String> {
        if self.link.is_some() {
            return Err("Resolve a linked instance through Curves::effective_source.".into());
        }
        self.compile(Cow::Borrowed(source))
    }

    pub(super) fn compile<'s>(
        &self,
        mut result: Cow<'s, CurveSource>,
    ) -> Result<Cow<'s, CurveSource>, String> {
        if self.source != result.id {
            return Err("Instance and curve source do not match.".into());
        }
        if self.chain.is_empty() && matches!(result, Cow::Borrowed(_)) {
            return Ok(result);
        }
        validate_chain(&self.chain)?;
        if !self.chain.iter().any(|s| s.enabled) && matches!(result, Cow::Borrowed(_)) {
            return Ok(result);
        }
        result.validate()?;
        let shape = result.to_mut();
        for stage in self.chain.iter().filter(|s| s.enabled) {
            use CurveEffect::*;
            match stage.effect {
                Loop { cycles } => repeat(shape, cycles as usize)?,
                Offset { amount } => map_values(shape, |v| v + amount),
                Invert => map_values(shape, |v| 1. - v),
                Strength { factor } => map_values(shape, |v| v * factor),
                Smooth { amount } => smooth(shape, amount, 0.0..=shape.length),
                QuantizeValue { step } => map_values(shape, |v| (v / step).round() * step),
                QuantizeTime { beats } => {
                    let length = shape.length;
                    retime(shape, |x| {
                        if x == 0. || x == length {
                            x
                        } else {
                            ((x / length * self.length / beats).round() * beats / self.length
                                * length)
                                .min(length)
                        }
                    })?;
                }
            }
        }
        shape.validate()?;
        if shape.points.windows(2).any(|w| {
            BeatRange::same_beat(
                self.project_beat(shape, w[0].beat),
                self.project_beat(shape, w[1].beat),
            )
        }) {
            return Err("Transformed knots are too close in project beats.".into());
        }
        Ok(result)
    }
}

fn map_values(shape: &mut CurveSource, f: impl Fn(f64) -> f64) {
    let apply = |y| f(y).clamp(0., 1.);
    for p in &mut shape.points {
        p.value = apply(p.value);
        if let Some(sequence) = &mut p.midi {
            for (_, value) in &mut sequence.before {
                *value = apply(*value);
            }
        }
        p.step_value = p.step_value.map(apply);
        p.incoming = p.incoming.map(apply);
        if let Some(handles) = &mut p.handles {
            for h in handles {
                h[1] = apply(h[1]);
            }
        }
    }
}

pub(super) fn smooth(shape: &mut CurveSource, amount: f64, range: std::ops::RangeInclusive<f64>) {
    let input = shape.points.clone();
    for (idx, w) in input.windows(3).enumerate() {
        if !range.contains(&w[1].beat) {
            continue;
        }
        let p = &mut shape.points[idx + 1];
        let delta = ((w[0].value + w[2].value) * 0.5 - p.value) * amount;
        let shift = |v: f64| (v + delta).clamp(0., 1.);
        p.value = shift(p.value);
        p.incoming = p.incoming.map(shift);
        if w.iter().any(|q| q.step_value.is_some()) {
            let held = w[1].y(true);
            p.step_value = Some(held + ((w[0].y(true) + w[2].y(true)) * 0.5 - held) * amount);
        }
        if let Some(h) = &mut p.handles {
            h[0][1] = shift(h[0][1]);
        }
        if let Some(h) = &mut shape.points[idx].handles {
            h[1][1] = shift(h[1][1]);
        }
    }
}

fn retime(shape: &mut CurveSource, f: impl Fn(f64) -> f64) -> Result<(), String> {
    for j in 0..shape.points.len() {
        let (left, right) = shape.points.split_at_mut(j + 1);
        let a = &mut left[j];
        let x = f(a.beat);
        if let Some(end) = right.first() {
            let next = f(end.beat);
            if next <= x || BeatRange::same_beat(next, x) {
                return Err("Time quantization would merge knots. Choose a finer grid.".into());
            }
            if let Some(h) = &mut a.handles {
                for [beat, _] in h {
                    let t = (*beat - a.beat) / (end.beat - a.beat);
                    *beat = (x + t * (next - x)).clamp(x, next);
                }
            }
        }
        a.beat = x;
    }
    Ok(())
}

fn repeat(shape: &mut CurveSource, cycles: usize) -> Result<(), String> {
    let last = shape.points.last().unwrap();
    let endpoint = last.beat == shape.length;
    let count = shape.points.len() - usize::from(endpoint);
    let size = count * cycles + usize::from(endpoint);
    if size > MAX_POINTS {
        return Err("Loop would exceed 20,000 curve points.".into());
    }
    let mut output = Vec::with_capacity(size);
    let used: HashSet<_> = shape.points.iter().map(|p| p.id.as_str()).collect();
    let mut ids = (1..)
        .map(|n| format!("repeat{n}"))
        .filter(|s| !used.contains(s.as_str()));
    for cycle in 0..cycles {
        let edge = |n: usize| {
            if n == cycles {
                shape.length
            } else {
                shape.length * n as f64 / cycles as f64
            }
        };
        let x = |beat: f64| {
            if beat == shape.length {
                edge(cycle + 1)
            } else {
                ((shape.length * cycle as f64 + beat) / cycles as f64)
                    .clamp(edge(cycle), edge(cycle + 1))
            }
        };
        for (j, p) in shape.points[..count].iter().enumerate() {
            let mut q = p.clone();
            if cycle > 0 {
                q.id = ids.next().unwrap();
                if j == 0 {
                    // The next cycle owns the exact seam, but retain the previous left limit.
                    q.incoming = Some(if endpoint {
                        last.incoming.unwrap_or(last.value)
                    } else {
                        last.value
                    });
                }
            }
            q.beat = x(p.beat);
            if let Some(h) = &mut q.handles {
                for [beat, _] in h {
                    *beat = x(*beat);
                }
            }
            output.push(q);
        }
    }
    if endpoint {
        output.push(last.clone());
    }
    shape.points = output;
    shape.validate()
}
