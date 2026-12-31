//! Pure edits over an immutable project revision. One replacement per distinct source.
use super::*;
use std::collections::HashMap;

#[derive(Clone, Copy)]
pub(super) struct Lane<'a> {
    pub curves: &'a Curves,
    pub i: &'a CurveInstance,
    pub s: &'a CurveSource,
    pub domain: Domain,
}

impl<'a> Lane<'a> {
    pub fn get(curves: &'a Curves, id: &str) -> Option<Self> {
        let i = curves.instances.iter().find(|i| i.id == id)?;
        Some(Self {
            curves,
            i,
            s: curves.source(&i.source)?,
            domain: Target::parse(&i.target)?.domain(),
        })
    }
    pub fn end(self) -> f64 {
        self.i.start + self.i.length
    }
    pub fn x(self, local: f64) -> f64 {
        self.i.project_beat(self.s, local)
    }
    pub fn local(self, beat: f64) -> f64 {
        self.i.local_beat(self.s, beat).clamp(0., self.s.length)
    }
    pub fn y(self, p: &CurvePoint) -> f64 {
        if self.domain.stepped {
            p.step_value.unwrap_or(p.value)
        } else {
            p.value
        }
    }
    pub fn native(self, value: f64) -> f64 {
        self.i.transform.native(value, self.domain)
    }
    pub fn normalized(self, native: f64) -> f64 {
        let map = &self.i.transform;
        let value = if self.domain.step > 0. {
            native.round()
        } else {
            native
        };
        ((value - map.from) / (map.to - map.from)).clamp(0., 1.)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Sample {
    pub beat: f64,
    pub value: f64,
}

#[derive(Clone, Copy)]
pub(super) struct Transform {
    pub shift: f64,
    pub lift: f64,
    pub time: f64,
    pub gain: f64,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            shift: 0.,
            lift: 0.,
            time: 1.,
            gain: 1.,
        }
    }
}

pub(super) enum Edit<'a> {
    Draw(Tool, &'a [Sample]),
    Handle(&'a str, usize, Sample),
    Bend(&'a str, f64),
    Exact(&'a str, f64, f64),
    Insert(Sample),
    Paste(&'a [CurvePoint], f64),
    Erase(f64, f64),
    Smooth(f64, f64),
    Move(Transform),
    Level(f64),
    Delete,
    Quantize,
    Resample,
    Staircase,
}

#[derive(Default)]
pub(super) struct Batch {
    pub changes: Vec<CurveChange>,
    pub conflicts: usize,
}

pub(super) fn point(id: String, beat: f64, value: f64) -> CurvePoint {
    CurvePoint {
        id,
        beat,
        value,
        curve: Interpolation::Linear,
        handles: None,
        incoming: None,
        step_value: None,
        midi: None,
    }
}

// A removed neighbor can shorten a segment or leave its start as the final point.
// Carry the relative handle times and endpoint offsets through a transform.
fn retime(old: &CurveSource, points: &mut [CurvePoint]) {
    let index: HashMap<_, _> = old
        .points
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), i))
        .collect();
    for i in 0..points.len() {
        let (left, rest) = points.split_at_mut(i + 1);
        let a = &mut left[i];
        if i == 0 {
            a.incoming = None;
        }
        let Some(handles) = &mut a.handles else {
            continue;
        };
        let Some(b) = rest.first() else {
            a.handles = None;
            a.curve = Interpolation::Linear;
            continue;
        };
        let Some(&j) = index.get(a.id.as_str()) else {
            continue;
        };
        let start = &old.points[j];
        if Some(*handles) != start.handles {
            continue;
        }
        let end = &old.points[j + 1];
        if a.beat != start.beat || b.beat != end.beat {
            for [x, _] in handles.iter_mut() {
                *x = (a.beat + (*x - start.beat) / (end.beat - start.beat) * (b.beat - a.beat))
                    .clamp(a.beat, b.beat);
            }
        }
        handles[0][1] = (handles[0][1] + (a.value - start.value)).clamp(0., 1.);
        handles[1][1] = (handles[1][1]
            + (b.incoming.unwrap_or(b.value) - end.incoming.unwrap_or(end.value)))
        .clamp(0., 1.);
    }
}

fn draw(
    project: &Project,
    lane: Lane<'_>,
    tool: Tool,
    samples: &[Sample],
    settings: &Settings,
    snap: Option<TimeSnap>,
) -> Result<(Vec<CurvePoint>, usize), String> {
    let mut input = Vec::with_capacity(samples.len());
    let mut push = |beat, value| {
        input.push(q::Point {
            id: format!("draw{}", input.len()),
            x: beat,
            y: lane.native(value),
        });
    };
    for (index, sample) in samples.iter().enumerate() {
        if index > 0 {
            let a = samples[index - 1];
            let b = *sample;
            // Clip the crossing segment, including when both endpoints are outside.
            let edges = if a.beat < b.beat {
                [lane.i.start, lane.end()]
            } else {
                [lane.end(), lane.i.start]
            };
            for beat in edges {
                if a.beat.min(b.beat) < beat && beat < a.beat.max(b.beat) {
                    let t = (beat - a.beat) / (b.beat - a.beat);
                    push(beat, a.value + (b.value - a.value) * t);
                }
            }
        }
        if lane.i.contains(sample.beat) {
            push(sample.beat.clamp(lane.i.start, lane.end()), sample.value);
        }
    }
    let preview = settings.grid.snap(project, lane, input, true, snap, None)?;
    let mut points = preview.points;
    if points.is_empty() {
        return Err(format!("Stroke misses instance '{}'.", lane.i.id));
    }
    if matches!(tool, Tool::Line | Tool::Bezier) && points.len() > 2 {
        points.drain(1..points.len() - 1);
    }
    let old = &lane.s.points;
    let used: HashSet<_> = old.iter().map(|p| p.id.as_str()).collect();
    let mut serial = 1;
    let mut new = Vec::with_capacity(points.len());
    for p in &points {
        let beat = lane.local(p.x);
        let idx = old.partition_point(|q| q.beat < beat && !same(q.beat, beat));
        let existing = old.get(idx).filter(|q| same(q.beat, beat));
        let id = if let Some(q) = existing {
            q.id.clone()
        } else {
            loop {
                let id = format!("knot{serial}");
                serial += 1;
                if !used.contains(id.as_str()) {
                    break id;
                }
            }
        };
        let mut knot = point(id, existing.map_or(beat, |p| p.beat), lane.normalized(p.y));
        // Redrawing an existing knot changes its final value. Earlier messages
        // at that beat keep their imported values and wire order.
        if settings.mode == BrushMode::Replace {
            knot.midi = existing.and_then(|p| p.midi.clone());
        }
        if tool == Tool::Step {
            knot.curve = Interpolation::Hold;
        }
        new.push(knot);
    }
    if tool == Tool::Bezier && new.len() == 2 {
        let (a, b) = (&new[0], &new[1]);
        let dx = (b.beat - a.beat) * settings.tension;
        let handles = [[a.beat + dx, a.value], [b.beat - dx, b.value]];
        new[0].curve = Interpolation::Bezier;
        new[0].handles = Some(handles);
    }
    Ok((new, preview.conflicts.len()))
}

// Include the release knot, then reconnect to the next original knot. The
// protocol splits the preceding segment and preserves its left limit.
fn stroke_change(source: &CurveSource, mut points: Vec<CurvePoint>) -> CurveChange {
    let mut start = points[0].beat;
    let last = points.last().unwrap().beat;
    let next = source.points.iter().find(|p| p.beat > last);
    let end = next.map_or(source.length, |p| p.beat);
    if start == source.length {
        // The final beat is writable, but an empty replacement range is invalid.
        let mut all = source.points.clone();
        all.retain(|p| p.beat < start);
        all.append(&mut points);
        points = all;
        start = 0.;
        retime(source, &mut points);
    } else if let Some(p) = next
        && end == source.length
    {
        points.push(p.clone());
    }
    CurveChange::ReplaceRange {
        source: source.id.clone(),
        start,
        end,
        points,
    }
}

fn change_value(knot: &mut CurvePoint, value: f64) {
    knot.value = value;
    knot.step_value = None;
}

fn modify(
    project: &Project,
    lane: Lane<'_>,
    op: &Edit<'_>,
    ids: Option<&HashSet<String>>,
    settings: &Settings,
    snap: Option<TimeSnap>,
) -> Result<(Vec<CurvePoint>, usize), String> {
    let selected = |p: &CurvePoint| ids.is_none_or(|set| set.contains(&p.id));
    let mut keep = lane.s.points.clone();
    match *op {
        Edit::Draw(tool, samples) => return draw(project, lane, tool, samples, settings, snap),
        Edit::Bend(id, lift) => {
            let j = keep
                .iter()
                .position(|p| p.id == id)
                .ok_or("Unknown segment.")?;
            let (left, right) = keep.split_at_mut(j + 1);
            let a = &mut left[j];
            let b = right.first().ok_or("Unknown segment.")?;
            let dx = (b.beat - a.beat) / 3.;
            let dy = (b.incoming.unwrap_or(b.value) - a.value) / 3.;
            let mut handles = a.handles.unwrap_or([
                [a.beat + dx, a.value + dy],
                [b.beat - dx, a.value + 2. * dy],
            ]);
            for handle in &mut handles {
                handle[1] = (handle[1] + lift * 4. / 3.).clamp(0., 1.);
            }
            a.curve = Interpolation::Bezier;
            a.handles = Some(handles);
        }
        Edit::Exact(id, beat, value) => {
            let p = keep
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or("Unknown point.")?;
            if !lane.i.contains(beat)
                || !lane.domain.contains(value)
                || (p.beat == 0. && !same(beat, lane.i.start))
            {
                return Err("Point outside the instance.".into());
            }
            p.beat = lane.local(beat);
            change_value(p, lane.normalized(value));
        }
        Edit::Insert(sample) => {
            let (points, conflicts) = draw(project, lane, Tool::Pencil, &[sample], settings, snap)?;
            let mut point = points.into_iter().next().ok_or("Missing point.")?;
            if let Some(old) = keep.iter_mut().find(|p| same(p.beat, point.beat)) {
                change_value(old, point.value);
            } else {
                point.midi = None;
                keep.push(point);
            }
            return Ok((keep, conflicts));
        }
        Edit::Paste(points, beat) => {
            let used: HashSet<_> = lane.s.points.iter().map(|p| p.id.as_str()).collect();
            let mut serial = 0;
            for source in points {
                let at = beat + source.beat;
                if !lane.i.contains(at) {
                    return Err("Pasted points must fit inside the instance.".into());
                }
                let mut knot = source.clone();
                knot.beat = lane.local(at);
                if let Some(handles) = &mut knot.handles {
                    for [x, _] in handles {
                        *x = lane.local(beat + *x);
                    }
                }
                if let Some(existing) = keep.iter_mut().find(|p| same(p.beat, knot.beat)) {
                    knot.id.clone_from(&existing.id);
                    knot.midi.clone_from(&existing.midi);
                    *existing = knot;
                } else {
                    knot.id = loop {
                        serial += 1;
                        let id = format!("paste{serial}");
                        if !used.contains(id.as_str()) {
                            break id;
                        }
                    };
                    keep.push(knot);
                }
            }
        }
        Edit::Handle(id, n, sample) => {
            let Some(j) = keep.iter().position(|p| p.id == id) else {
                return Err("Unknown handle.".into());
            };
            let mut h = keep[j].handles.ok_or("Select a Bezier segment.")?;
            let p = q::Point {
                id: id.into(),
                x: sample.beat.clamp(lane.i.start, lane.end()),
                y: lane.native(sample.value),
            };
            let reference = lane.x(h[n][0]);
            let p = &settings
                .grid
                .snap(project, lane, vec![p], true, snap, Some(reference))?
                .points[0];
            let (min, max) = if n == 0 {
                (keep[j].beat, h[1][0])
            } else {
                (h[0][0], keep[j + 1].beat)
            };
            h[n] = [lane.local(p.x).clamp(min, max), lane.normalized(p.y)];
            keep[j].handles = Some(h);
        }
        Edit::Erase(start, end) => {
            keep.retain(|p| p.beat == 0. || !(start..=end).contains(&lane.x(p.beat)))
        }
        Edit::Smooth(start, end) => {
            for (p, neighbors) in keep.iter_mut().skip(1).zip(lane.s.points.windows(3)) {
                if (start..=end).contains(&lane.x(p.beat)) {
                    let [a, b, c] = neighbors else { unreachable!() };
                    let target = (lane.y(a) + lane.y(c)) * 0.5;
                    change_value(p, lane.y(b) + (target - lane.y(b)) * settings.smoothing);
                }
            }
        }
        Edit::Delete => keep.retain(|p| p.beat == 0. || !selected(p)),
        Edit::Level(value) => {
            for p in keep.iter_mut().filter(|p| selected(p)) {
                change_value(p, value);
            }
        }
        Edit::Quantize | Edit::Move(_) | Edit::Resample | Edit::Staircase => {
            let old: HashMap<_, _> = lane.s.points.iter().map(|p| (p.id.as_str(), p)).collect();
            let mut points: Vec<_> = lane
                .i
                .native_points(lane.s)
                .filter(|(id, _, _)| ids.is_none_or(|set| set.contains(*id)))
                .map(|(id, x, y)| q::Point {
                    id: id.into(),
                    x,
                    y,
                })
                .collect();
            if points.is_empty() {
                return Err("Select points to edit.".into());
            }
            let first = points.first().unwrap().x;
            let last = points.last().unwrap().x;
            let merge = settings.grid.merge;
            let preview = match *op {
                Edit::Quantize => settings
                    .grid
                    .snap(project, lane, points, false, None, None)?,
                Edit::Move(t) => {
                    for p in &mut points {
                        if p.x != lane.i.start {
                            p.x = (first + (p.x - first) * t.time + t.shift)
                                .clamp(lane.i.start, lane.end());
                        }
                        if t.lift != 0. || t.gain != 1. {
                            let y = (lane.y(old[p.id.as_str()]) - 0.5) * t.gain + 0.5 + t.lift;
                            p.y = lane.native(y.clamp(0., 1.));
                        }
                    }
                    settings
                        .grid
                        .snap(project, lane, points, true, snap, None)?
                }
                Edit::Resample => {
                    if lane
                        .s
                        .points
                        .iter()
                        .any(|p| !selected(p) && (first..=last).contains(&lane.x(p.beat)))
                    {
                        return Err("Select a contiguous range to resample.".into());
                    }
                    q::Resample {
                        points,
                        interval: settings.grid.interval,
                        offset: settings.grid.offset,
                        interpolation: q::Interpolation::Linear,
                        merge,
                    }
                    .preview(project)?
                }
                Edit::Staircase => q::Staircase { points, merge }.preview(project)?,
                _ => unreachable!(),
            };
            keep.retain(|p| !selected(p));
            let mut serial = 1;
            let generated: HashSet<_> = preview.generated_ids.into_iter().collect();
            for p in preview.points {
                let before = old
                    .get(p.id.as_str())
                    .copied()
                    .filter(|_| !generated.contains(&p.id));
                let beat = lane.local(p.x);
                let mut knot = if let Some(q) = before {
                    q.clone()
                } else {
                    let id = loop {
                        let id = format!("sample{serial}");
                        serial += 1;
                        if !old.contains_key(id.as_str()) {
                            break id;
                        }
                    };
                    // The fixed grid comes from Resample. Read the actual cubic or held shape there.
                    point(
                        id,
                        beat,
                        lane.s
                            .at(beat, lane.domain.stepped)
                            .ok_or("Invalid sample.")?,
                    )
                };
                if let Some(q) = before {
                    if q.beat != 0. && !same(lane.x(q.beat), p.x) {
                        knot.beat = beat;
                    }
                    if lane.native(lane.y(q)) != p.y {
                        change_value(&mut knot, lane.normalized(p.y));
                    }
                }
                if let Some(interpolation) = preview.interpolation
                    && (!same(p.x, last) || matches!(op, Edit::Staircase))
                {
                    knot.curve = match interpolation {
                        q::Interpolation::Linear => Interpolation::Linear,
                        q::Interpolation::Hold => Interpolation::Hold,
                    };
                    knot.handles = None;
                }
                keep.push(knot);
            }
            return Ok((keep, preview.conflicts.len()));
        }
    }
    Ok((keep, 0))
}

pub(super) type Selection = HashMap<String, HashSet<String>>;

impl Batch {
    pub fn build<'a>(
        project: &Project,
        lanes: impl IntoIterator<Item = Option<Lane<'a>>>,
        selection: &Selection,
        op: Edit<'_>,
        settings: &Settings,
        snap: Option<TimeSnap>,
    ) -> Result<Self, String> {
        let targeted = matches!(
            op,
            Edit::Move(_)
                | Edit::Level(_)
                | Edit::Delete
                | Edit::Resample
                | Edit::Quantize
                | Edit::Staircase
        );
        if selection.is_empty() && matches!(op, Edit::Move(_) | Edit::Level(_) | Edit::Delete) {
            return Err("Select points to edit.".into());
        }
        let mut result = Batch::default();
        let mut seen = HashSet::new();
        for lane in lanes {
            let lane = lane.ok_or("Missing curve instance.")?;
            if !seen.insert(&lane.s.id) {
                continue;
            }
            let ids = selection.get(&lane.s.id);
            if targeted && !selection.is_empty() && ids.is_none() {
                continue;
            }
            let (mut points, conflicts) = modify(project, lane, &op, ids, settings, snap)?;
            result.conflicts += conflicts;
            if matches!(op, Edit::Draw(..)) {
                result.changes.push(if settings.mode == BrushMode::Replace {
                    stroke_change(lane.s, points)
                } else {
                    CurveChange::Brush {
                        id: lane.i.id.clone(),
                        mode: settings.mode,
                        amount: if settings.mode == BrushMode::Smooth {
                            settings.smoothing
                        } else {
                            settings.mix
                        },
                        points,
                    }
                });
                continue;
            }
            points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
            if points.windows(2).any(|p| same(p[0].beat, p[1].beat)) {
                return Err("A moved point would overwrite an unselected point.".into());
            }
            retime(lane.s, &mut points);
            if points != lane.s.points {
                result.changes.push(CurveChange::ReplaceRange {
                    source: lane.s.id.clone(),
                    start: 0.,
                    end: lane.s.length,
                    points,
                });
            }
        }
        Ok(result)
    }
}
