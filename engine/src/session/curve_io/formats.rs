use super::*;
use serde::Deserialize;
use std::{
    fmt::Write as _,
    fs,
    io::{Read, Write},
    path::{Component, PathBuf},
};

const MAX_BYTES: usize = 4 * 1024 * 1024;
const SIZE_ERROR: &str = "Use a UTF-8 curve file up to 4 MiB.";

pub(super) fn file_path(project: &Path, name: &str, format: FileFormat) -> Outcome<PathBuf> {
    let path = Path::new(name);
    templates::check_destination(path)?;
    if name.is_empty()
        || name.len() > 4096
        || name.chars().any(char::is_control)
        || path.components().any(|c| match c {
            Component::Prefix(p) => {
                !path.is_absolute()
                    || !matches!(
                        p.kind(),
                        std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
                    )
            }
            Component::Normal(part) => {
                let part = part.to_string_lossy();
                let stem = part
                    .split('.')
                    .next()
                    .unwrap()
                    .trim_end()
                    .to_ascii_uppercase();
                part.ends_with(['.', ' '])
                    || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                    || ((stem.starts_with("COM") || stem.starts_with("LPT"))
                        && stem.len() == 4
                        && stem.as_bytes()[3].is_ascii_digit())
            }
            _ => false,
        })
    {
        return Err(invalid("Choose a regular local curve file."));
    }
    let suffix = match format {
        FileFormat::Png => "png",
        FileFormat::Text(Format::Svg) => "svg",
        FileFormat::Text(Format::Csv) => "csv",
        FileFormat::Text(Format::Json) => "json",
        FileFormat::Text(Format::Txt) => "txt",
        FileFormat::Text(Format::Preset) => "velto-curve",
    };
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(suffix))
    {
        return Err(invalid(format!("Expected a .{suffix} file.")));
    }
    let path = project.with_file_name(path);
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Missing curve directory."))?;
    let parent = parent.canonicalize().map_err(io_error)?;
    Ok(parent.join(
        path.file_name()
            .ok_or_else(|| invalid("Missing curve file name."))?,
    ))
}

fn read_file(path: &Path) -> Outcome<Vec<u8>> {
    let meta = fs::symlink_metadata(path).map_err(io_error)?;
    if !meta.is_file() || templates::linked(&meta) || meta.len() > MAX_BYTES as u64 {
        return Err(invalid(
            "Expected a regular curve file without links, up to 4 MiB.",
        ));
    }
    let file = fs::File::open(path).map_err(io_error)?;
    if !file.metadata().map_err(io_error)?.is_file() {
        return Err(invalid("Expected a regular curve file."));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() > MAX_BYTES {
        return Err(invalid("Use a curve file up to 4 MiB."));
    }
    Ok(bytes)
}

pub(super) fn write(path: &Path, settings: &Path, text: &str) -> Outcome<()> {
    if settings
        .parent()
        .and_then(|d| d.canonicalize().ok())
        .zip(settings.file_name())
        .is_some_and(|(dir, file)| {
            dir.join(file)
                .to_string_lossy()
                .eq_ignore_ascii_case(&path.to_string_lossy())
        })
    {
        return Err(invalid(
            "Choose a destination other than the settings file.",
        ));
    }
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap()).map_err(io_error)?;
    file.write_all(text.as_bytes()).map_err(io_error)?;
    file.as_file().sync_all().map_err(io_error)?;
    file.persist_noclobber(path)
        .map_err(|e| io_error(e.error))?;
    Ok(())
}

pub(super) fn read(input: Input, project: &Path, options: &Options) -> Outcome<Data> {
    if options.png.is_some()
        && !matches!(
            input,
            Input::File {
                format: FileFormat::Png,
                ..
            }
        )
    {
        return Err(invalid("Use options.png only with a PNG file."));
    }
    let (format, text) = match input {
        Input::Points { points, .. } => return Ok(Data::Samples(vec![points])),
        Input::Text { format, text } => (format, text),
        Input::File { format, path } => {
            if format == FileFormat::Png
                && (options.unit != Unit::Beats || options.sample_step.is_some())
            {
                return Err(invalid(
                    "PNG paths span one beat. Set length to stretch them.",
                ));
            }
            let bytes = read_file(&file_path(project, &path, format)?)?;
            match format {
                FileFormat::Text(format) => (
                    format,
                    String::from_utf8(bytes).map_err(|_| invalid(SIZE_ERROR))?,
                ),
                FileFormat::Png => {
                    return raster::trace(&bytes, options.png.unwrap_or_default(), options.fold)
                        .map(Data::Samples)
                        .map_err(invalid);
                }
            }
        }
    };
    if text.len() > MAX_BYTES {
        return Err(invalid(SIZE_ERROR));
    }
    let text = text.trim_start_matches('\u{feff}').trim();
    let step = options.sample_step.unwrap_or(1.);
    let points = match format {
        Format::Preset => {
            let preset: Preset = serde_json::from_str(text).map_err(|e| invalid(e.to_string()))?;
            if preset.version != 1 {
                return Err(invalid("Unsupported curve preset version."));
            }
            preset.source.validate().map_err(invalid)?;
            return Ok(Data::Brush(preset.source));
        }
        Format::Svg => {
            return svg::parse(text, options.fold)
                .map(Data::Samples)
                .map_err(invalid);
        }
        Format::Csv | Format::Txt => table(text, format, step).map_err(invalid)?,
        Format::Json => {
            #[derive(Deserialize)]
            #[serde(untagged, deny_unknown_fields)]
            enum Sample {
                Pair(Pair),
                Object { x: f64, y: f64 },
                Value(f64),
            }
            let mut points = Vec::new();
            let mut uniform = None;
            let mut decoder = serde_json::Deserializer::from_str(text);
            struct Samples<'a> {
                step: f64,
                points: &'a mut Vec<Pair>,
                uniform: &'a mut Option<bool>,
            }
            impl<'de> serde::de::Visitor<'de> for Samples<'_> {
                type Value = ();
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("an array of samples or time/value pairs")
                }
                fn visit_seq<A: serde::de::SeqAccess<'de>>(
                    self,
                    mut seq: A,
                ) -> Result<(), A::Error> {
                    use serde::de::Error;
                    while let Some(row) = seq.next_element::<Sample>()? {
                        if self.points.len() >= MAX_POINTS {
                            return Err(A::Error::custom(LIMIT));
                        }
                        let scalar = matches!(row, Sample::Value(_));
                        if self.uniform.replace(scalar).is_some_and(|v| v != scalar) {
                            return Err(A::Error::custom("Use consistent sample columns."));
                        }
                        self.points.push(match row {
                            Sample::Value(y) => [self.points.len() as f64 * self.step, y],
                            Sample::Object { x, y } | Sample::Pair([x, y]) => [x, y],
                        });
                    }
                    Ok(())
                }
            }
            serde::Deserializer::deserialize_seq(
                &mut decoder,
                Samples {
                    step,
                    points: &mut points,
                    uniform: &mut uniform,
                },
            )
            .and_then(|()| decoder.end())
            .map_err(|e| invalid(e.to_string()))?;
            points
        }
    };
    Ok(Data::Samples(vec![points]))
}

fn table(text: &str, format: Format, step: f64) -> Checked<Vec<Pair>> {
    let mut points = Vec::new();
    let mut width = None;
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if points.len() == MAX_POINTS {
            return Err(LIMIT.into());
        }
        let fields: Vec<_> = if format == Format::Csv {
            line.split(',').take(3).map(str::trim).collect()
        } else {
            line.split_whitespace().take(3).collect()
        };
        if width.is_none()
            && matches!(
                fields.as_slice(),
                ["x", "y"] | ["beat", "value"] | ["time", "value"] | ["value"]
            )
        {
            width = Some(fields.len());
            continue;
        }
        let bad = || format!("Invalid sample columns at line {}.", i + 1);
        if width
            .replace(fields.len())
            .is_some_and(|n| n != fields.len())
        {
            return Err(bad());
        }
        let number = |v: &str| v.parse::<f64>().map_err(|_| bad());
        points.push(match fields.as_slice() {
            [y] => [points.len() as f64 * step, number(y)?],
            [x, y] => [number(x)?, number(y)?],
            _ => return Err(bad()),
        });
    }
    Ok(points)
}

pub(super) fn samples(source: &CurveSource, interval: Option<f64>) -> Checked<Vec<Pair>> {
    let mut samples = Vec::new();
    if let Some(step) = interval {
        let count = (source.length / step).ceil();
        if !step.is_finite() || step <= 0. || count >= MAX_POINTS as f64 {
            return Err("Choose a positive interval yielding at most 20000 samples.".into());
        }
        for i in 0..count as usize {
            let beat = i as f64 * step;
            if !BeatRange::same_beat(beat, source.length) {
                samples.push([
                    beat,
                    source.at(beat, false).ok_or("Invalid sample position.")?,
                ]);
            }
        }
    } else {
        for (i, p) in source.points.iter().enumerate() {
            samples.push([p.beat, p.value]);
            if let Some(next) = source.points.get(i + 1)
                && (p.curve != Interpolation::Linear || next.incoming.is_some())
            {
                for k in 1..16 {
                    let x = p.beat + (next.beat - p.beat) * (k as f64 / 16.);
                    samples.push([x, source.at(x, false).ok_or("Invalid sample position.")?]);
                }
            }
            if samples.len() > MAX_POINTS {
                return Err(LIMIT.into());
            }
        }
    }
    if samples.last().is_none_or(|p| p[0] != source.length) {
        samples.push([source.length, source.at(source.length, false).unwrap()]);
    }
    if samples.len() > MAX_POINTS {
        return Err(LIMIT.into());
    }
    Ok(samples)
}

pub(super) fn encode(
    source: &CurveSource,
    format: Format,
    interval: Option<f64>,
) -> Checked<String> {
    let mut text = String::new();
    if format == Format::Preset {
        if interval.is_some() {
            return Err("Presets preserve native points. Omit interval.".into());
        }
        text = serde_json::to_string(&Preset {
            version: 1,
            source: source.clone(),
        })
        .map_err(|e| e.to_string())?;
    } else {
        let points = samples(source, interval)?;
        match format {
            Format::Json => text = serde_json::to_string(&points).map_err(|e| e.to_string())?,
            Format::Svg => {
                write!(text, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {} 1"><path fill="none" stroke="black" stroke-width="0.01" d=""#,source.length).unwrap();
                for (i, [x, y]) in points.into_iter().enumerate() {
                    let cmd = if i == 0 { 'M' } else { 'L' };
                    write!(text, "{cmd}{x:?} {:?}", 1. - y).unwrap();
                }
                text.push_str(r#""/></svg>"#);
            }
            Format::Csv | Format::Txt => {
                let separator = if format == Format::Csv {
                    text.push_str("x,y\n");
                    ','
                } else {
                    '\t'
                };
                for [x, y] in points {
                    writeln!(text, "{x:?}{separator}{y:?}").unwrap();
                }
            }
            Format::Preset => unreachable!(),
        }
    }
    if text.len() > MAX_BYTES {
        return Err(SIZE_ERROR.into());
    }
    Ok(text)
}
