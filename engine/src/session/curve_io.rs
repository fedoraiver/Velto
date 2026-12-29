//! Control-thread reads. A proposal is data, committed only through edit_curves.
use super::{Outcome, Project, Session, Value, invalid, io_error, json, templates};
use crate::model::{
    BeatRange,
    curve_io::*,
    curves::{
        CurveChange, CurveInstance, CurvePoint, CurveSource, CurveTransform, Interpolation,
        MAX_POINTS,
    },
    quantize::{self, Point},
};
use std::{collections::HashSet, path::Path};

#[path = "curve_io/formats.rs"]
mod formats;
#[path = "curve_io/prepare.rs"]
mod prepare;
#[path = "curve_io/raster.rs"]
mod raster;
#[path = "curve_io/svg.rs"]
mod svg;

type Pair = [f64; 2];
type Checked<T> = Result<T, String>;
const MAX_PATHS: usize = 64;
const LIMIT: &str = "A curve import accepts at most 64 paths and 20000 points in total.";

fn value_at(points: &[Point], x: f64, hold: bool) -> f64 {
    let i = points.partition_point(|p| p.x <= x || BeatRange::same_beat(p.x, x));
    let a = &points[i.saturating_sub(1)];
    if hold || i == 0 || i == points.len() || x <= a.x {
        return a.y;
    }
    let b = &points[i];
    let t = (x - a.x) / (b.x - a.x);
    a.y * (1. - t) + b.y * t
}

// Compare the result at every input position, including merged and removed knots.
fn error(original: &[Point], output: &[Point], hold: bool) -> Checked<f64> {
    let mut max = 0_f64;
    for p in original {
        let diff = (p.y - value_at(output, p.x, hold)).abs();
        if !diff.is_finite() {
            return Err("Value error exceeds the numeric range.".into());
        }
        max = max.max(diff);
    }
    Ok(max)
}

fn max_shift(original: &[Point], preview: &quantize::Preview) -> f64 {
    let positions: std::collections::HashMap<_, _> =
        original.iter().map(|p| (&p.id, p.x)).collect();
    preview
        .points
        .iter()
        .chain(preview.conflicts.iter().flat_map(|c| &c.candidates))
        .filter_map(|p| positions.get(&p.id).map(|x| (p.x - x).abs()))
        .fold(0., f64::max)
}

pub(super) fn transform(project: &Project, revision: u64, request: Transform) -> Checked<Value> {
    let (points, preview) = match &request {
        Transform::Quantize(q) => (&q.points, q.preview(project)?),
        Transform::Resample(q) => (&q.points, q.preview(project)?),
        Transform::Staircase(q) => (&q.points, q.preview(project)?),
    };
    let hold = preview.interpolation == Some(quantize::Interpolation::Hold);
    serde_json::to_value(TransformPreview {
        revision,
        input_count: points.len(),
        max_shift: max_shift(points, &preview),
        max_error: error(points, &preview.points, hold)?,
        preview,
    })
    .map_err(|e| e.to_string())
}

pub(super) fn import<'a>(
    project: &Project,
    revision: u64,
    path: &Path,
    request: Import,
    reserved: impl Iterator<Item = &'a str>,
) -> Outcome<Value> {
    let Import {
        input,
        options,
        targets,
    } = request;
    if targets.len() > 127 {
        return Err(invalid("Use at most 128 source and instance changes."));
    }
    let data = formats::read(input, path, &options)?;
    propose(project, revision, data, options, targets, reserved).map_err(invalid)
}

enum Data {
    Samples(Vec<Vec<Pair>>),
    Brush(CurveSource),
}

fn propose<'a>(
    project: &Project,
    revision: u64,
    data: Data,
    options: Options,
    targets: Vec<Mapping>,
    reserved: impl Iterator<Item = &'a str>,
) -> Checked<Value> {
    let mut paths = prepare::paths(project, data, &options)?;
    let mut ids: HashSet<_> = project
        .curves
        .sources
        .iter()
        .map(|s| s.id.clone())
        .chain(
            project
                .curves
                .instances
                .iter()
                .flat_map(|i| [i.id.clone(), i.transform.id.clone()]),
        )
        .collect();
    ids.extend(reserved.map(str::to_owned));
    let mut next = 0;
    let mut unique = |prefix: &str| loop {
        next += 1;
        let id = format!("{prefix}_{next}");
        if ids.insert(id.clone()) {
            break id;
        }
    };
    let mut changes = Vec::new();
    for path in &mut paths {
        path.source.id = unique("shape");
        changes.push(CurveChange::AddSource {
            source: path.source.clone(),
        });
    }
    for mapping in targets {
        let path = paths
            .get(mapping.path)
            .ok_or("Unknown import path index.")?;
        let domain = project.curve_target(&mapping.target)?.domain();
        changes.push(CurveChange::AddInstance {
            instance: CurveInstance {
                chain: Vec::new(),
                note_id: None,
                link: None,
                id: unique("instance"),
                source: path.source.id.clone(),
                start: path.start,
                length: path.source.length,
                target: mapping.target,
                transform: CurveTransform {
                    id: unique("mapping"),
                    from: mapping.from.unwrap_or(domain.min),
                    to: mapping.to.unwrap_or(domain.max),
                },
            },
        });
    }
    project.curves.edited(project, changes.clone())?;
    serde_json::to_value(ImportPreview {
        revision,
        paths,
        changes,
    })
    .map_err(|e| e.to_string())
}

pub(super) fn export_text(project: &Project, revision: u64, request: &Export) -> Checked<Value> {
    let source = match &request.source {
        ExportSource::Id(id) => project.curves.source(id).ok_or("Unknown curve source.")?,
        ExportSource::Shape(shape) => {
            shape.validate()?;
            shape
        }
    };
    let text = formats::encode(source, request.format, request.interval)?;
    Ok(json!({"revision":revision,"format":request.format,"bytes":text.len(),"text":text}))
}

impl Session {
    pub(in crate::session) fn export_curve(&self, request: Export) -> Outcome<Value> {
        let mut result =
            export_text(self.project()?, self.doc.revision, &request).map_err(invalid)?;
        if let Some(name) = request.path {
            let path =
                formats::file_path(self.output_base(), &name, FileFormat::Text(request.format))?;
            crate::package_workspace::check_destination(&path).map_err(invalid)?;
            formats::write(
                &path,
                self.settings.path(),
                result["text"].as_str().unwrap(),
            )?;
            result.as_object_mut().unwrap().remove("text");
            result["path"] = json!(path);
        }
        Ok(result)
    }
}
