//! Combine a normalized stroke with an immutable input, then reconnect the next knot.
use super::*;

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BrushMode {
    #[default]
    Replace,
    Add,
    Subtract,
    Multiply,
    Minimum,
    Maximum,
    Mix,
    Smooth,
}

impl CurveSource {
    pub(super) fn brush(
        &self,
        mut points: Vec<CurvePoint>,
        mode: BrushMode,
        amount: f64,
        stepped: bool,
    ) -> Result<Self, String> {
        self.validate()?;
        if points.is_empty() || points.len() > MAX_POINTS || !(0.0..=1.).contains(&amount) {
            return Err("Provide a brush amount from 0 to 1 and 1 to 20,000 points.".into());
        }
        let start = points[0].beat;
        let last = points.last().unwrap().beat;
        if !(0.0..=self.length).contains(&start)
            || points
                .iter()
                .any(|p| p.incoming.is_some() || p.step_value.is_some())
        {
            return Err("Use plain stroke points inside the source.".into());
        }
        // Validate the entire stroke before interpolation, even if it starts midway.
        let mut stroke = Self {
            id: self.id.clone(),
            length: self.length,
            points: std::mem::take(&mut points),
        };
        let offset = usize::from(start > 0.);
        if offset > 0 {
            let mut first = stroke.points[0].clone();
            let ids: HashSet<_> = stroke.points.iter().map(|p| p.id.as_str()).collect();
            first.id = (0..)
                .map(|n| format!("start{n}"))
                .find(|s| !ids.contains(s.as_str()))
                .unwrap();
            first.curve = Interpolation::Hold;
            first.beat = 0.;
            first.handles = None;
            stroke.points.insert(0, first);
        }
        stroke.validate()?;
        if amount == 0. && matches!(mode, BrushMode::Mix | BrushMode::Smooth) {
            return Ok(self.clone());
        }
        if mode == BrushMode::Replace {
            points = stroke.points.split_off(offset);
        } else if mode == BrushMode::Smooth {
            let mut result = self.clone();
            super::chain::smooth(&mut result, amount, start..=last);
            return Ok(result);
        } else {
            // At the union of both sets of knots, evaluate the original cubic/hold
            // paths before combining them. Do not discard accents inside a long stroke.
            let mut beats: Vec<_> = stroke.points[offset..]
                .iter()
                .map(|p| (p.beat, p, false))
                .collect();
            beats.extend(
                self.points
                    .iter()
                    .filter(|p| p.beat >= start && p.beat <= last)
                    .map(|p| (p.beat, p, true)),
            );
            beats.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (beat, knot, original) in beats {
                if let Some(p) = points.last_mut()
                    && BeatRange::same_beat(p.beat, beat)
                {
                    if original {
                        p.id.clone_from(&knot.id);
                        p.midi.clone_from(&knot.midi);
                    }
                    continue;
                }
                let a = self.at(beat, stepped).ok_or("Invalid source beat.")?;
                let b = stroke.at(beat, stepped).ok_or("Invalid stroke beat.")?;
                let value = match mode {
                    BrushMode::Add => a + b,
                    BrushMode::Subtract => a - b,
                    BrushMode::Multiply => a * b,
                    BrushMode::Minimum => a.min(b),
                    BrushMode::Maximum => a.max(b),
                    BrushMode::Mix => a + (b - a) * amount,
                    _ => unreachable!(),
                }
                .clamp(0., 1.);
                let index = stroke
                    .points
                    .partition_point(|p| p.beat <= beat || BeatRange::same_beat(p.beat, beat))
                    - 1;
                let curve = if stepped || stroke.points[index].curve == Interpolation::Hold {
                    Interpolation::Hold
                } else {
                    Interpolation::Linear
                };
                points.push(CurvePoint {
                    id: knot.id.clone(),
                    beat,
                    value,
                    curve,
                    handles: None,
                    incoming: None,
                    step_value: None,
                    midi: if original { knot.midi.clone() } else { None },
                });
            }
        }
        if BeatRange::same_beat(start, self.length) {
            let mut result = self.clone();
            let point = points.first_mut().unwrap();
            point.beat = self.length;
            if let Some(previous) = result.points.last()
                && BeatRange::same_beat(previous.beat, self.length)
            {
                point.incoming = previous.incoming;
                result.points.pop();
            }
            result.points.extend(points);
            result.validate()?;
            return Ok(result);
        }
        let next = self
            .points
            .iter()
            .find(|p| p.beat > last && !BeatRange::same_beat(p.beat, last));
        let end = next.map_or(self.length, |p| p.beat);
        if let Some(p) = next
            && end == self.length
        {
            points.push(p.clone());
        }
        self.replace_range(BeatRange { start, end }, points)
    }
}
