//! Patch by persistent ID. Reordering the knots of a stroke never reassigns comments.
use super::{Edit, Text, code};
use crate::model::{Project, curves::*};
use std::{collections::HashMap, fmt::Write};

#[derive(Clone, Copy, PartialEq)]
enum Row<'a> {
    Source(&'a str, f64),
    Point(&'a str, &'a CurvePoint),
    Instance(&'a CurveInstance),
}

impl<'a> Row<'a> {
    fn key(self) -> (&'a str, &'a str, &'a str) {
        match self {
            Self::Source(id, _) => ("curve_source", id, ""),
            Self::Point(source, p) => ("curve_point", source, &p.id),
            Self::Instance(i) => ("curve_instance", &i.id, ""),
        }
    }

    fn body(self) -> String {
        match self {
            Self::Source(id, length) => format!("curve_source {id} {length}"),
            Self::Instance(i) => format!(
                "curve_instance {} {} {} {} {} {} {} {}",
                i.id,
                i.source,
                i.start,
                i.length,
                i.target,
                i.transform.id,
                i.transform.from,
                i.transform.to
            ),
            Self::Point(source, p) => {
                let curve = match p.curve {
                    Interpolation::Linear => "linear",
                    Interpolation::Hold => "hold",
                    Interpolation::Bezier => "bezier",
                };
                let mut body = format!(
                    "curve_point {source} {} {} {} {curve}",
                    p.id, p.beat, p.value
                );
                if let Some([[x1, y1], [x2, y2]]) = p.handles {
                    write!(body, " {x1} {y1} {x2} {y2}").unwrap();
                }
                if let Some(value) = p.incoming {
                    write!(body, " incoming {value}").unwrap();
                }
                if let Some(value) = p.step_value {
                    write!(body, " step {value}").unwrap();
                }
                if let Some(sequence) = &p.midi {
                    write!(body, " midi {}", sequence.order).unwrap();
                    for (order, value) in &sequence.before {
                        write!(body, " before {order} {value}").unwrap();
                    }
                }
                body
            }
        }
    }
}

fn rows(curves: &Curves) -> impl Iterator<Item = Row<'_>> {
    curves
        .sources
        .iter()
        .flat_map(|s| {
            std::iter::once(Row::Source(&s.id, s.length))
                .chain(s.points.iter().map(|p| Row::Point(&s.id, p)))
        })
        .chain(curves.instances.iter().map(Row::Instance))
}

/// Use the same lossless decimal spelling as curve edits. Comments, line
/// order, placements and their transforms are independent of the shape.
pub(crate) fn curve_block(source: &CurveSource) -> String {
    let mut block = Row::Source(&source.id, source.length).body();
    block.push('\n');
    for point in &source.points {
        block.push_str(&Row::Point(&source.id, point).body());
        block.push('\n');
    }
    block
}

pub(crate) fn write_curves(text: &mut String, curves: &Curves) {
    for row in rows(curves) {
        writeln!(text, "{}", row.body()).unwrap();
    }
}

pub fn curves(project: &Project, source: &str, changes: Vec<CurveChange>) -> Result<Edit, String> {
    let next = project.curves.edited(project, changes)?;
    let mut text = Text::new(source, project);
    let mut old: HashMap<_, _> = rows(&project.curves).map(|r| (r.key(), (r, 0))).collect();
    let mut finish = None;
    for (line, raw) in text.lines.iter().enumerate() {
        let mut words = code(raw).split_whitespace();
        match words.next() {
            Some("finish") => finish = Some(line),
            Some(kind @ ("curve_source" | "curve_instance" | "curve_point")) => {
                let id = words.next().unwrap();
                let point = if kind == "curve_point" {
                    words.next().unwrap()
                } else {
                    ""
                };
                old.get_mut(&(kind, id, point))
                    .ok_or("Unknown curve row.")?
                    .1 = line;
            }
            _ => {}
        }
    }
    let mut added = String::new();
    for row in rows(&next) {
        if let Some((before, line)) = old.remove(&row.key()) {
            if row != before {
                text.replace(line, &row.body());
            }
        } else {
            added.push_str(&row.body());
            added.push_str(text.newline);
        }
    }
    for (_, line) in old.into_values() {
        text.replace(line, "");
    }
    if !added.is_empty() {
        text.insert(finish.ok_or("Missing finish command.")?, added);
    }
    Ok(text.finish(None))
}
