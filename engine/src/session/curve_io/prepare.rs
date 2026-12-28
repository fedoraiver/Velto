use super::*;
use std::collections::HashMap;

fn unit(v: f64) -> bool {
    (0.0..=1.).contains(&v)
}

fn check(o: &Options) -> Checked<()> {
    if !(1..=128).contains(&o.repeat.unwrap_or(1))
        || !unit(o.smooth.unwrap_or(0.))
        || !unit(o.simplify.unwrap_or(0.))
        || o.blend.as_ref().is_some_and(|b| !unit(b.amount))
        || o.sample_step.is_some_and(|v| !v.is_finite() || v <= 0.)
        || o.length.is_some_and(|v| !v.is_finite() || v <= 0.)
        || o.range.is_some_and(|r| !r.into_iter().all(unit))
        || o.input_range
            .is_some_and(|[a, b]| a == b || !(b - a).is_finite())
    {
        return Err("Use a positive length and sample step, 1 to 128 repeats, distinct input limits and normalized range, smoothing, simplification and blend values.".into());
    }
    Ok(())
}

fn map_value(y: f64, o: &Options) -> f64 {
    let [lo, hi] = o.range.unwrap_or([0., 1.]);
    let v = if o.flip_y { 1. - y } else { y };
    (lo + (hi - lo) * v).clamp(0., 1.)
}

fn direct(mut source: CurveSource, o: &Options) -> Checked<PathPreview> {
    let length = o.length.unwrap_or(source.length);
    let old = source.length;
    let scale = |v: f64| if old == length { v } else { v / old * length };
    for p in &mut source.points {
        p.beat = scale(p.beat);
        p.value = map_value(p.value, o);
        p.incoming = p.incoming.map(|y| map_value(y, o));
        p.step_value = p.step_value.map(|y| map_value(y, o));
        if let Some(sequence) = &mut p.midi {
            for (_, value) in &mut sequence.before {
                *value = map_value(*value, o);
            }
        }
        for [x, y] in p.handles.iter_mut().flatten() {
            *x = scale(*x);
            *y = map_value(*y, o);
        }
    }
    source.length = length;
    source.validate()?;
    Ok(PathPreview {
        index: 0,
        start: o.start.unwrap_or(0.),
        input_count: source.points.len(),
        source,
        conflicts: vec![],
        max_error: 0.,
        max_shift: 0.,
        sampled_preset: false,
    })
}

pub(super) fn paths(project: &Project, data: Data, o: &Options) -> Checked<Vec<PathPreview>> {
    check(o)?;
    let start = o.start.unwrap_or(0.);
    if !(0.0..=project.beats()).contains(&start) {
        return Err("Align the curve inside the project.".into());
    }
    let preset = matches!(data, Data::Brush(_));
    let rows = match data {
        Data::Samples(rows) => rows,
        Data::Brush(source) => {
            if o.unit != Unit::Beats || o.sample_step.is_some() {
                return Err("A native preset uses source beats.".into());
            }
            if o.crop.is_none()
                && o.repeat.unwrap_or(1) == 1
                && !o.flip_x
                && o.input_range.is_none()
                && o.smooth.unwrap_or(0.) == 0.
                && o.simplify.unwrap_or(0.) == 0.
                && o.blend.is_none()
                && o.x.is_none()
                && o.y.is_none()
            {
                let p = direct(source, o)?;
                if start + p.source.length > project.beats() {
                    return Err("The preset exceeds the project. Specify a shorter length.".into());
                }
                return Ok(vec![p]);
            }
            vec![formats::samples(&source, None)?]
        }
    };
    let blend = o
        .blend
        .as_ref()
        .map(|b| {
            let source = project
                .curves
                .source(&b.source)
                .ok_or("Unknown blend source.")?;
            Ok::<_, String>((source, formats::samples(source, None)?, b.amount))
        })
        .transpose()?;
    let mut budget = MAX_POINTS;
    let mut work = 2_000_000;
    let mut paths = Vec::new();
    for (index, row) in rows.into_iter().enumerate() {
        let mut points = place(project, row, o, budget)?;
        if let Some((base, knots, amount)) = &blend {
            mix(&mut points, base, knots, *amount, budget)?;
        }
        budget = budget.checked_sub(points.len()).ok_or(LIMIT)?;
        let original = points.clone();
        if let Some(amount) = o.smooth {
            for (p, window) in points.iter_mut().skip(1).zip(original.windows(3)) {
                let [a, b, c] = window else { unreachable!() };
                if a.x < b.x && b.x < c.x {
                    p.y += amount * ((a.y + c.y) * 0.5 - b.y);
                }
            }
        }
        let mut preview = quantize::Quantize {
            points,
            x: o.x.clone(),
            y: o.y.clone(),
            merge: o.merge,
        }
        .preview(project)?;
        let max_shift = max_shift(&original, &preview);
        // The next repetition owns the beat. Retain the previous one's left
        // limit, including its independent value snap, on the surviving knot.
        let ends = preview
            .conflicts
            .iter()
            .filter_map(|c| {
                let mut p = c
                    .candidates
                    .iter()
                    .find(|p| p.id.starts_with("end"))?
                    .clone();
                p.id.clone_from(&c.kept_id);
                Some(p)
            })
            .collect::<Vec<_>>();
        let mut incoming = HashMap::new();
        if !ends.is_empty() {
            let snapped = quantize::Quantize {
                points: ends,
                y: o.y.clone(),
                ..Default::default()
            }
            .preview(project)?;
            incoming.extend(snapped.points.into_iter().map(|p| (p.id, p.y)));
            incoming.remove(&preview.points[0].id);
        }
        if let Some(tolerance) = o.simplify {
            simplify(&mut preview.points, tolerance, &mut work, &incoming)?;
        }
        let start = preview.points[0].x;
        let end = preview.points.last().unwrap().x;
        let length = if preview.points.len() == 1 {
            let duration = original.last().unwrap().x - original[0].x;
            duration.min(project.beats() - start)
        } else {
            end - start
        };
        let points = preview
            .points
            .into_iter()
            .map(|p| CurvePoint {
                incoming: incoming.remove(&p.id),
                id: p.id,
                beat: p.x - start,
                value: p.y,
                curve: Interpolation::Linear,
                handles: None,
                step_value: None,
                midi: None,
            })
            .collect();
        let source = CurveSource {
            id: "preview".into(),
            length,
            points,
        };
        source.validate()?;
        let max_error = original
            .iter()
            .map(|p| {
                let local = (p.x - start).clamp(0., length);
                (p.y - source.at(local, false).unwrap()).abs()
            })
            .fold(0., f64::max);
        paths.push(PathPreview {
            index,
            start,
            source,
            input_count: original.len(),
            conflicts: preview.conflicts,
            max_error,
            max_shift,
            sampled_preset: preset,
        });
    }
    Ok(paths)
}

fn crop(row: &mut Vec<Pair>, [start, end]: Pair) -> Checked<()> {
    if !(row[0][0] <= start && start < end && end <= row.last().unwrap()[0]) {
        return Err("Crop to an increasing interval inside the source.".into());
    }
    for x in [start, end] {
        let i = row.partition_point(|p| p[0] < x);
        if row[i][0] != x {
            let [a, y] = row[i - 1];
            let [b, z] = row[i];
            row.insert(i, [x, y + (z - y) * ((x - a) / (b - a))]);
        }
    }
    row.retain(|p| p[0] >= start && p[0] <= end);
    Ok(())
}

fn place(project: &Project, mut row: Vec<Pair>, o: &Options, budget: usize) -> Checked<Vec<Point>> {
    if row.len() > MAX_POINTS {
        return Err(LIMIT.into());
    }
    if row.is_empty() || row.iter().flatten().any(|v| !v.is_finite()) {
        return Err("Supply finite time and value samples.".into());
    }
    row.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let [lo, hi] = o.input_range.unwrap_or_else(|| {
        let [min, max] = row
            .iter()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[min, max], p| {
                [min.min(p[1]), max.max(p[1])]
            });
        if unit(min) && unit(max) {
            [0., 1.]
        } else {
            [min, max]
        }
    });
    if hi == lo || !(hi - lo).is_finite() {
        return Err("Set input_range to two distinct source values.".into());
    }
    for p in &mut row {
        let v = (p[1] - lo) / (hi - lo);
        if !v.is_finite() {
            return Err("Unresolvable input range.".into());
        }
        p[1] = map_value(v.clamp(0., 1.), o);
    }
    if let Some(bounds) = o.crop {
        crop(&mut row, bounds)?;
    }
    let repeats = o.repeat.unwrap_or(1);
    let first = row[0][0];
    let last = row.last().unwrap()[0];
    let width = last - first;
    if !width.is_finite() || width <= 0. {
        return Err("Use samples with a positive time span.".into());
    }
    if row.len() * repeats > budget {
        return Err(LIMIT.into());
    }
    if o.flip_x {
        row.reverse();
    }
    let start = o.start.unwrap_or(0.);
    let seconds = project.seconds_at(start);
    let mut points = Vec::with_capacity(row.len() * repeats);
    for r in 0..repeats {
        for (i, &[x, y]) in row.iter().enumerate() {
            let delta = if o.flip_x { last - x } else { x - first };
            let elapsed = r as f64 * width + delta;
            let x = if let Some(length) = o.length {
                start + length * ((r as f64 + delta / width) / repeats as f64)
            } else {
                match o.unit {
                    Unit::Beats => start + elapsed,
                    Unit::Seconds => project.beat_at_seconds(seconds + elapsed),
                    Unit::Milliseconds => project.beat_at_seconds(seconds + elapsed / 1000.),
                }
            };
            if !x.is_finite() || x > project.beats() {
                return Err(
                    "The curve exceeds the project. Crop or stretch to a shorter duration.".into(),
                );
            }
            points.push(Point {
                id: if i + 1 == row.len() && r + 1 < repeats {
                    format!("end{r}")
                } else {
                    format!("p{}", points.len())
                },
                x,
                y,
            });
        }
    }
    Ok(points)
}

fn mix(
    points: &mut Vec<Point>,
    base: &CurveSource,
    knots: &[Pair],
    amount: f64,
    budget: usize,
) -> Checked<()> {
    let start = points[0].x;
    let length = points.last().unwrap().x - start;
    if length <= 0. {
        return Err("Cannot blend a zero length curve.".into());
    }
    let mut extra = Vec::new();
    for &[beat, y] in knots {
        let x = start + beat / base.length * length;
        let i = points.partition_point(|p| p.x < x && !BeatRange::same_beat(p.x, x));
        if points.get(i).is_some_and(|p| BeatRange::same_beat(p.x, x)) {
            continue;
        }
        if points.len() + extra.len() >= budget {
            return Err(LIMIT.into());
        }
        let value = value_at(points, x, false);
        extra.push(Point {
            id: format!("blend{}", extra.len()),
            x,
            y: y + (value - y) * amount,
        });
    }
    for p in &mut *points {
        let y = base
            .at(
                ((p.x - start) / length * base.length).clamp(0., base.length),
                false,
            )
            .ok_or("Invalid blend position.")?;
        p.y = y + (p.y - y) * amount;
    }
    points.extend(extra);
    points.sort_by(|a, b| a.x.total_cmp(&b.x));
    Ok(())
}

// Iterative vertical-error simplification with a shared work cap for all paths.
fn simplify(
    points: &mut Vec<Point>,
    tolerance: f64,
    work: &mut usize,
    incoming: &HashMap<String, f64>,
) -> Checked<()> {
    if tolerance == 0. || points.len() < 3 {
        return Ok(());
    }
    let mut keep = vec![false; points.len()];
    let last = points.len() - 1;
    keep[0] = true;
    keep[last] = true;
    let mut pending = Vec::new();
    let mut previous = 0;
    for i in 1..=last {
        if i == last || incoming.contains_key(&points[i].id) {
            keep[i] = true;
            pending.push((previous, i));
            previous = i;
        }
    }
    while let Some((lo, hi)) = pending.pop() {
        *work = work.checked_sub(hi - lo - 1).ok_or(
            "Simplification exceeds the work limit. Use fewer points or a larger tolerance.",
        )?;
        let (a, b) = (&points[lo], &points[hi]);
        let end = incoming.get(&b.id).copied().unwrap_or(b.y);
        let mut best = tolerance;
        let mut split = None;
        for (i, p) in points.iter().enumerate().take(hi).skip(lo + 1) {
            let y = a.y + (end - a.y) * ((p.x - a.x) / (b.x - a.x));
            if (p.y - y).abs() > best {
                best = (p.y - y).abs();
                split = Some(i);
            }
        }
        if let Some(i) = split {
            keep[i] = true;
            pending.extend([(lo, i), (i, hi)]);
        }
    }
    let mut keep = keep.into_iter();
    points.retain(|_| keep.next().unwrap());
    Ok(())
}
