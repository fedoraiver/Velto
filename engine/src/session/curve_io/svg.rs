//! Geometry only. Never resolve URLs, load resources or run a renderer.
use super::*;
use svgtypes::{PathParser, PathSegment, SimplePathSegment, SimplifyingPathParser};

const UNSUPPORTED: &str =
    "Use plain SVG paths without scripts, links, styles, transforms or external resources.";
const COORD: f64 = 1e7;

#[derive(Default)]
struct Drawing {
    paths: Vec<Vec<Pair>>,
    count: usize,
    view_y: Option<Pair>,
}

impl Drawing {
    fn xml(&mut self, text: &str) -> Checked<()> {
        if text.contains("<!DOCTYPE") || text.matches('=').take(4097).count() > 4096 {
            return Err(UNSUPPORTED.into());
        }
        let doc = roxmltree::Document::parse_with_options(
            text,
            roxmltree::ParsingOptions {
                allow_dtd: false,
                nodes_limit: 4096,
                entity_resolver: None,
            },
        )
        .map_err(|e| format!("Invalid SVG: {e}"))?;
        let root = doc.root_element();
        if !matches!(root.tag_name().name(), "svg" | "path") {
            return Err(UNSUPPORTED.into());
        }
        for node in doc.descendants() {
            if node.is_pi() {
                return Err(UNSUPPORTED.into());
            }
            if !node.is_element() {
                continue;
            }
            if node
                .tag_name()
                .namespace()
                .is_some_and(|ns| ns != "http://www.w3.org/2000/svg")
                || !matches!(
                    node.tag_name().name(),
                    "svg" | "g" | "path" | "title" | "desc"
                )
                || (node != root && node.tag_name().name() == "svg")
                || node.attributes().any(|a| {
                    !matches!(
                        a.name(),
                        "version"
                            | "id"
                            | "width"
                            | "height"
                            | "viewBox"
                            | "d"
                            | "fill"
                            | "stroke"
                            | "stroke-width"
                            | "stroke-linecap"
                            | "stroke-linejoin"
                            | "fill-rule"
                            | "opacity"
                            | "class"
                            | "preserveAspectRatio"
                    ) || a.value().to_ascii_lowercase().contains("url(")
                })
            {
                return Err(UNSUPPORTED.into());
            }
            if node.tag_name().name() == "path" {
                self.add(node.attribute("d").ok_or("Missing SVG path data.")?)?;
            }
        }
        if let Some(v) = root.attribute("viewBox") {
            let values: Vec<_> = svgtypes::NumberListParser::from(v)
                .take(5)
                .collect::<Result<_, _>>()
                .map_err(|_| "Invalid SVG viewBox.")?;
            if values.len() != 4
                || values.iter().any(|v| v.abs() > COORD)
                || values[2] <= 0.
                || values[3] <= 0.
            {
                return Err("Invalid SVG viewBox.".into());
            }
            self.view_y = Some([values[1], values[1] + values[3]]);
        }
        Ok(())
    }

    fn push(&mut self, p: Pair) -> Checked<()> {
        if p.iter().any(|v| !v.is_finite() || v.abs() > COORD) {
            return Err("SVG coordinates must be finite and within ten million units.".into());
        }
        let path = self
            .paths
            .last_mut()
            .ok_or("Begin an SVG path with a move.")?;
        if path.last() != Some(&p) {
            self.count += 1;
            if self.count > MAX_POINTS {
                return Err(LIMIT.into());
            }
            path.push(p);
        }
        Ok(())
    }

    fn add(&mut self, d: &str) -> Checked<()> {
        // Bound expansion before the simplifying parser builds arc segments or
        // recursively skips redundant close commands.
        let mut closed = false;
        for (index, segment) in PathParser::from(d).enumerate() {
            if index >= MAX_POINTS {
                return Err(LIMIT.into());
            }
            let segment = segment.map_err(|e| format!("Invalid SVG path: {e}"))?;
            match segment {
                PathSegment::ClosePath { .. } if closed => {
                    return Err("Redundant SVG close command.".into());
                }
                PathSegment::EllipticalArc {
                    rx,
                    ry,
                    x_axis_rotation,
                    x,
                    y,
                    ..
                } if !(0.001..=COORD).contains(&rx)
                    || !(0.001..=COORD).contains(&ry)
                    || !(0.001..=1000.).contains(&(rx / ry))
                    || [x, y, x_axis_rotation].iter().any(|n| n.abs() > COORD) =>
                {
                    return Err(
                        "SVG arc exceeds the supported radius, aspect or coordinate range.".into(),
                    );
                }
                _ => {}
            }
            closed = matches!(segment, PathSegment::ClosePath { .. });
        }
        let before = self.paths.len();
        for segment in SimplifyingPathParser::from(d) {
            use SimplePathSegment::*;
            match segment.map_err(|e| format!("Invalid SVG path: {e}"))? {
                MoveTo { x, y } => {
                    if self.paths.len() >= MAX_PATHS {
                        return Err(LIMIT.into());
                    }
                    self.paths.push(Vec::new());
                    self.push([x, y])?;
                }
                LineTo { x, y } => self.push([x, y])?,
                ClosePath => self.push(self.paths.last().unwrap()[0])?,
                Quadratic { x1, y1, x, y } => self.bezier([x1, y1], None, [x, y])?,
                CurveTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => self.bezier([x1, y1], Some([x2, y2]), [x, y])?,
            }
        }
        if self.paths.len() == before {
            return Err("Missing SVG path geometry.".into());
        }
        Ok(())
    }

    fn bezier(&mut self, b: Pair, c: Option<Pair>, d: Pair) -> Checked<()> {
        let a = *self.paths.last().unwrap().last().unwrap();
        for i in 1..=24 {
            let t = i as f64 / 24.;
            let u = 1. - t;
            let axis = |j: usize| match c {
                Some(c) => {
                    u * u * u * a[j]
                        + 3. * u * u * t * b[j]
                        + 3. * u * t * t * c[j]
                        + t * t * t * d[j]
                }
                None => u * u * a[j] + 2. * u * t * b[j] + t * t * d[j],
            };
            self.push([axis(0), axis(1)])?;
        }
        Ok(())
    }
}

// Split on verticals and reversals. Each nonvertical edge belongs to one run.
fn split(path: &[Pair]) -> Checked<Vec<Vec<Pair>>> {
    let mut runs = Vec::new();
    let mut i = 0;
    while i + 1 < path.len() {
        let first = i;
        let direction = path[i + 1][0] - path[i][0];
        i += 1;
        if direction == 0. {
            continue;
        }
        while i + 1 < path.len() && (path[i + 1][0] - path[i][0]) * direction > 0. {
            i += 1;
        }
        let mut run = path[first..=i].to_vec();
        if direction < 0. {
            run.reverse();
        }
        if runs.len() >= MAX_PATHS {
            return Err(LIMIT.into());
        }
        runs.push(run);
    }
    if runs.is_empty() {
        return Err("A vertical path needs progress unfolding.".into());
    }
    Ok(runs)
}

fn line(a: Pair, b: Pair, x: f64) -> f64 {
    a[1] + (b[1] - a[1]) * ((x - a[0]) / (b[0] - a[0]))
}

// An envelope can change ownership between knots. Include those crossings
// by walking pairs of sorted runs, never every pair of flattened edges.
fn envelope(path: &[Pair], runs: &[Vec<Pair>], upper: bool) -> Checked<Vec<Pair>> {
    let mut knots = path.to_vec();
    for (i, a) in runs.iter().enumerate() {
        for b in &runs[..i] {
            let (mut j, mut k) = (1, 1);
            while j < a.len() && k < b.len() {
                let (p, q, r, s) = (a[j - 1], a[j], b[k - 1], b[k]);
                let (lo, hi) = (p[0].max(r[0]), q[0].min(s[0]));
                if lo < hi {
                    let diff = |x| line(p, q, x) - line(r, s, x);
                    let (l, h) = (diff(lo), diff(hi));
                    if l * h < 0. {
                        let x = lo + (hi - lo) * l / (l - h);
                        knots.push([x, line(p, q, x)]);
                        if knots.len() > MAX_POINTS {
                            return Err(LIMIT.into());
                        }
                    }
                }
                if q[0] <= s[0] {
                    j += 1;
                }
                if s[0] <= q[0] {
                    k += 1;
                }
            }
        }
    }
    knots.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let extreme = if upper { f64::min } else { f64::max };
    let mut out: Vec<Pair> = Vec::new();
    for [x, mut y] in knots {
        if let Some(last) = out.last_mut().filter(|p| p[0] == x) {
            last[1] = extreme(last[1], y);
            continue;
        }
        for run in runs {
            let i = run.partition_point(|p| p[0] < x);
            if i > 0 && i < run.len() {
                y = extreme(y, line(run[i - 1], run[i], x));
            }
        }
        out.push([x, y]);
    }
    Ok(out)
}

pub(super) fn parse(text: &str, fold: Fold) -> Checked<Vec<Vec<Pair>>> {
    let mut drawing = Drawing::default();
    if text.starts_with('<') {
        drawing.xml(text)?;
    } else {
        drawing.add(text)?;
    }
    let [top, bottom] = drawing.view_y.unwrap_or_else(|| {
        drawing
            .paths
            .iter()
            .flatten()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[lo, hi], p| {
                [lo.min(p[1]), hi.max(p[1])]
            })
    });
    fold_paths(drawing.paths, [top, bottom], fold)
}

/// SVG geometry and pixel outlines share the same folding and output budgets.
pub(super) fn fold_paths(
    input: Vec<Vec<Pair>>,
    [top, bottom]: Pair,
    fold: Fold,
) -> Checked<Vec<Vec<Pair>>> {
    let mut paths = Vec::new();
    let mut count = 0;
    for mut path in input {
        if path.len() < 2 {
            return Err("Each path needs at least two distinct points.".into());
        }
        let output = match fold {
            Fold::Progress => {
                let mut distance = 0.;
                let mut previous = path[0];
                for p in &mut path {
                    distance += (p[0] - previous[0]).hypot(p[1] - previous[1]);
                    previous = *p;
                    p[0] = distance;
                }
                vec![path]
            }
            Fold::Split => split(&path)?,
            Fold::Upper | Fold::Lower => vec![envelope(
                &path,
                &split(&path)?,
                matches!(fold, Fold::Upper),
            )?],
        };
        for mut run in output {
            count += run.len();
            if count > MAX_POINTS || paths.len() >= MAX_PATHS {
                return Err(LIMIT.into());
            }
            let start = run[0][0];
            let width = run.last().unwrap()[0] - start;
            if width <= 0. {
                return Err("Path has zero width.".into());
            }
            for p in &mut run {
                p[0] = (p[0] - start) / width;
                p[1] = if bottom == top {
                    0.5
                } else {
                    ((bottom - p[1]) / (bottom - top)).clamp(0., 1.)
                };
            }
            paths.push(run);
        }
    }
    if paths.is_empty() {
        return Err("No SVG paths found.".into());
    }
    Ok(paths)
}
