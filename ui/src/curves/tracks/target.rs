//! Resolve global instances in project time. Gaps are local drafts until the first edit.
use super::*;
use std::borrow::Cow;
use velto_protocol::parameters::Curve;

pub(in crate::curves) struct Segment<'a> {
    pub curves: Cow<'a, Curves>,
    pub id: String,
}

impl Segment<'_> {
    pub fn lane(&self) -> Lane<'_> {
        Lane::get(&self.curves, &self.id).unwrap()
    }

    pub fn focus(&self, editor: &mut Editor) {
        editor.multi = false;
        editor.automation = None;
        if matches!(self.curves, Cow::Owned(_)) {
            editor.focus_lane(&self.id);
            editor.draft = Some(self.curves.as_ref().clone());
        } else {
            editor.select_instance(&self.id);
        }
        editor.track_binding = Some(self.lane().i.clone());
    }
}

pub(in crate::curves) fn segments<'a>(
    project: &'a Project,
    track: &Track,
    address: &str,
    initial: Option<f64>,
) -> Vec<Segment<'a>> {
    let mut result = Vec::new();
    let mut cursor = 0.;
    for i in instances(project, address) {
        if let Some(gap) = draft(project, track, address, initial, cursor, i.start) {
            result.push(gap);
        }
        result.push(Segment {
            curves: Cow::Borrowed(&project.curves),
            id: i.id.clone(),
        });
        cursor = i.start + i.length;
    }
    if let Some(gap) = draft(project, track, address, initial, cursor, project.beats()) {
        result.push(gap);
    }
    result
}

/// A native edit changes track points without creating a curve instance.
/// Rebuild the focused gap from the new snapshot only if its binding still fits.
pub(in crate::curves) fn refresh_draft(
    project: &Project,
    binding: &CurveInstance,
) -> Option<Curves> {
    let (track, _) = Parameter::resolve(project, &binding.target)?;
    segments(project, track, &binding.target, None)
        .into_iter()
        .find_map(|segment| match segment.curves {
            Cow::Owned(next) if next.instances.first() == Some(binding) => Some(next),
            _ => None,
        })
}

pub(in crate::curves) fn at<'a>(
    project: &Project,
    address: &str,
    segments: &'a [Segment<'_>],
    beat: f64,
) -> Option<&'a str> {
    // A draft is not yet a binding. At a shared endpoint the engine's
    // winner still owns the click, even if a draft starts there.
    if let Some((i, _)) = project.curves.active(address, beat) {
        return segments
            .iter()
            .find(|s| s.id == i.id)
            .map(|s| s.id.as_str());
    }
    segments
        .iter()
        .find(|s| s.lane().i.contains(beat))
        .map(|s| s.id.as_str())
}

fn draft<'a>(
    project: &Project,
    track: &Track,
    address: &str,
    initial: Option<f64>,
    start: f64,
    end: f64,
) -> Option<Segment<'a>> {
    if !(BeatRange { start, end }).within(project.beats()) {
        return None;
    }
    let target = project.curve_target(address).ok()?;
    let domain = target.domain();
    let key = match target {
        Target::Parameter { parameter, .. } => Some(parameter),
        _ => None,
    };
    let base = key.and_then(|p| p.at(track, start).as_f64()).or(initial)?;
    if !domain.contains(base) {
        return None;
    }
    let token = Id::new((address, start.to_bits())).value();
    let unique = |name| bind::unused(&project.curves, &format!("{name}_{token:x}_"));
    let length = end - start;
    let normalize = |v: f64| ((v - domain.min) / (domain.max - domain.min)).clamp(0., 1.);
    let mut points = Vec::new();
    if let Some(key) = key {
        let existing = key.points(track);
        let curve = |c| match c {
            Curve::Hold => Interpolation::Hold,
            Curve::Linear => Interpolation::Linear,
        };
        let mut anchor = edit::point(format!("base_{token:x}"), 0., normalize(base));
        anchor.curve = existing
            .iter()
            .rev()
            .find(|p| p.beat <= start)
            .map_or(Interpolation::Hold, |p| curve(p.curve));
        if let Some(p) = existing.iter().find(|p| same(p.beat, start)) {
            anchor.id.clone_from(&p.id);
            anchor.curve = curve(p.curve);
        }
        points.push(anchor);
        for p in existing
            .iter()
            .filter(|p| p.beat > start && !same(p.beat, start) && p.beat <= end)
        {
            let mut point = edit::point(p.id.clone(), p.beat - start, normalize(p.value));
            point.curve = curve(p.curve);
            points.push(point);
        }
        if existing.iter().any(|p| p.beat > end)
            && points
                .last()
                .is_some_and(|p| !same(p.beat, length) && p.curve == Interpolation::Linear)
        {
            points.push(edit::point(
                format!("end_{token:x}"),
                length,
                normalize(key.at(track, end).as_f64()?),
            ));
        }
    } else {
        points.push(edit::point("first".into(), 0., normalize(base)));
    }
    let source = CurveSource {
        id: unique("shape"),
        length,
        points,
    };
    let id = unique("lane");
    let instance = CurveInstance {
        id: id.clone(),
        source: source.id.clone(),
        target: address.into(),
        start,
        length,
        transform: CurveTransform {
            id: unique("map"),
            from: domain.min,
            to: domain.max,
        },
        note_id: None,
        link: None,
        chain: Vec::new(),
    };
    Some(Segment {
        curves: Cow::Owned(Curves {
            sources: vec![source],
            instances: vec![instance],
            ..Default::default()
        }),
        id,
    })
}

/// An instance can also feed an axis link on a different source.
pub(super) fn shared(lane: Lane<'_>) -> usize {
    lane.curves
        .instances
        .iter()
        .filter(|i| {
            i.source == lane.s.id
                || i.link.as_ref().is_some_and(|link| {
                    Lane::get(lane.curves, &link.driver)
                        .is_some_and(|driver| driver.s.id == lane.s.id)
                })
        })
        .count()
}

/// Keep editing an existing native envelope in place whenever its linear/hold
/// representation can express the result. A cubic needs the curve model.
pub(in crate::curves) fn native_edit(
    doc: &Document,
    draft: &Curves,
    next: &Curves,
) -> Option<Value> {
    let project = doc.project.as_ref()?;
    let i = draft.instances.first()?;
    let address = &i.target;
    let (track, key) = Parameter::resolve(project, address)?;
    let original = key.points(track);
    if original.is_empty() || i.start != 0. || i.length != project.beats() {
        return None;
    }
    let lane = Lane::get(next, &i.id)?;
    let before = draft.source(&i.source)?;
    let mut edits = Vec::new();
    let mut updates = Vec::new();
    let mut additions = Vec::new();
    let mut occupied = HashSet::new();
    let after: std::collections::HashMap<_, _> =
        lane.s.points.iter().map(|p| (p.id.as_str(), p)).collect();
    for old in original {
        occupied.insert(old.id.as_str());
        if !after.contains_key(old.id.as_str()) {
            edits.push(json!({"op":"edit_automation", "action":"delete", "address":address, "point_id":old.id}));
        }
    }
    let prior: std::collections::HashMap<_, _> =
        before.points.iter().map(|p| (p.id.as_str(), p)).collect();
    for p in &lane.s.points {
        if p.handles.is_some() || p.incoming.is_some() || p.step_value.is_some() {
            return None;
        }
        if prior.get(p.id.as_str()).is_some_and(|old| **old == *p) {
            continue;
        }
        let exists = occupied.contains(p.id.as_str());
        let mut edit = json!({"op":"edit_automation","address":address,"point_id":p.id,
            "beat":p.beat,"value":lane.native(p.value),"curve":p.curve});
        if exists {
            edit["action"] = json!("update");
            updates.push(edit);
        } else {
            edit["action"] = json!("add");
            additions.push(edit);
        }
    }
    // A moved point may occupy a beat vacated by another selected point.
    let mut moves = Vec::new();
    for update in updates {
        let id = update["point_id"].as_str()?;
        let old = prior.get(id)?;
        if update["beat"].as_f64()? > old.beat {
            moves.push(update);
        } else {
            edits.push(update);
        }
    }
    edits.extend(moves.into_iter().rev());
    edits.extend(additions);
    if edits.is_empty() || edits.len() > 128 {
        return None;
    }
    Some(json!({"op":"transaction","revision":doc.revision,"edits":edits}))
}
