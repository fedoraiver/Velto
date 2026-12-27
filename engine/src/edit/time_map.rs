use super::{Edit, Project, Text, code};
use crate::api::{TimeAction, TimeChange};
use crate::model::time_map::Curve;
use std::collections::{HashMap, HashSet};

#[derive(PartialEq, Clone, Copy)]
enum Point {
    Meter(u32, (u32, u32)),
    Tempo(u32, f64, f64, Curve),
}

impl TimeChange {
    fn apply(&self, previous: Option<Point>) -> Result<Option<Point>, String> {
        use TimeAction::*;
        let has_tempo = self.tempo.is_some() || self.beat_in_bar.is_some() || self.curve.is_some();
        let has_fields = has_tempo || self.bar.is_some() || self.meter.is_some();
        match (&self.action, previous) {
            (Add, Some(_)) => return Err(format!("Time map ID '{}' is in use.", self.id)),
            (Update | Delete, None) => return Err(format!("Unknown time map ID '{}'.", self.id)),
            (Delete, _) if has_fields => return Err("Delete accepts only action and id.".into()),
            (Delete, _) => return Ok(None),
            (Update, _) if !has_fields => {
                return Err("Supply at least one time map property.".into());
            }
            _ => (),
        }
        let bar = self
            .bar
            .or_else(|| {
                previous.map(|p| match p {
                    Point::Meter(bar, _) | Point::Tempo(bar, ..) => bar,
                })
            })
            .ok_or("Specify the target bar.")?;
        let result = match (self.meter, previous) {
            (Some(_), Some(Point::Tempo(..))) => {
                return Err("A tempo point cannot change type.".into());
            }
            (Some(_), _) | (_, Some(Point::Meter(..))) if has_tempo => {
                return Err("Meter points accept only bar and meter.".into());
            }
            (Some(meter), _) | (None, Some(Point::Meter(_, meter))) => Point::Meter(bar, meter),
            (None, previous) => {
                let (offset, tempo, curve) = match previous {
                    Some(Point::Tempo(_, beat, tempo, curve)) => (beat, tempo, curve),
                    _ => (
                        1.,
                        self.tempo.ok_or("Specify tempo or meter.")?,
                        Curve::Step,
                    ),
                };
                let curve = match self.curve.as_deref() {
                    None => curve,
                    Some("step") => Curve::Step,
                    Some("linear") => Curve::Linear,
                    _ => return Err("Use step or linear for a tempo curve.".into()),
                };
                Point::Tempo(
                    bar,
                    self.beat_in_bar.unwrap_or(offset),
                    self.tempo.unwrap_or(tempo),
                    curve,
                )
            }
        };
        Ok(Some(result))
    }
}

// Patch rows by ID in the same source revision. Validate positions together on
// reparse so a meter change and a move into the new bar can be one edit.
pub fn time_map(project: &Project, source: &str, changes: Vec<TimeChange>) -> Result<Edit, String> {
    if !(1..=16384).contains(&changes.len()) {
        return Err("Use 1 to 16,384 time map changes.".into());
    }
    let mut text = Text::new(source, project);
    let mut rows = HashMap::new();
    let mut insert = 0;
    for (line, row) in text.lines.iter().enumerate() {
        let mut words = code(row).split_whitespace();
        match words.next() {
            Some("tempo_point" | "meter_point") => {
                rows.insert(words.next().unwrap(), line);
                insert = line + 1;
            }
            Some("title" | "tempo" | "meter" | "bars") => insert = line + 1,
            _ => (),
        }
    }
    let mut points = HashMap::new();
    for m in &project.time_map.meters {
        points.insert(m.id.as_str(), Point::Meter(m.bar, m.meter));
    }
    for p in &project.time_map.tempos {
        let (bar, beat) = project.bar_position(p.beat);
        points.insert(p.id.as_str(), Point::Tempo(bar, beat, p.tempo, p.curve));
    }
    let mut seen = HashSet::new();
    for change in &changes {
        let id = change.id.as_str();
        if !crate::format::identifier(id) || !seen.insert(id) {
            return Err("Use a valid, distinct identifier for each time map change.".into());
        }
        let previous = points.get(id).copied();
        let next = change.apply(previous)?;
        if next == previous {
            continue;
        }
        let body = match next {
            None => String::new(),
            Some(Point::Meter(bar, (n, d))) => format!("meter_point {id} {bar} {n}/{d}"),
            Some(Point::Tempo(bar, beat, tempo, curve)) => {
                let shape = if curve == Curve::Linear {
                    "linear"
                } else {
                    "step"
                };
                format!("tempo_point {id} {bar}:{beat} {tempo} {shape}")
            }
        };
        if let Some(&line) = rows.get(id) {
            text.replace(line, &body);
        } else {
            text.insert(insert, format!("{body}{}", text.newline));
        }
    }
    Ok(text.finish(None))
}
