//! Trace the edges of selected pixels without loading a renderer or external assets.
use super::*;
use png::{ColorType, Decoder, Limits, Transformations};
use std::{collections::BTreeMap, io::Cursor};

const MAX_SIDE: u32 = 4096;
const MAX_PIXELS: u32 = 4 * 1024 * 1024;

fn decode(bytes: &[u8], mask: PngMask) -> Checked<(Vec<bool>, usize, usize)> {
    if mask.min_alpha == 0 {
        return Err("Use a PNG alpha threshold from 1 to 255.".into());
    }
    let invalid = |e| format!("Invalid PNG: {e}");
    let mut decoder = Decoder::new_with_limits(
        Cursor::new(bytes),
        Limits {
            bytes: 16 * 1024 * 1024,
        },
    );
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
    let header = decoder.read_header_info().map_err(invalid)?;
    let (w, h) = (header.width, header.height);
    if w > MAX_SIDE || h > MAX_SIDE || w * h > MAX_PIXELS {
        return Err("Use a PNG up to 4096 pixels per side and 4194304 pixels in total.".into());
    }
    let mut reader = decoder.read_info().map_err(invalid)?;
    if reader.info().animation_control.is_some() || reader.info().frame_control.is_some() {
        return Err("Use a static PNG image.".into());
    }
    let size = reader
        .output_buffer_size()
        .filter(|n| *n <= (w * h * 4) as usize)
        .ok_or("PNG decoded size exceeds the limit.")?;
    let mut pixels = vec![0; size];
    let frame = reader.next_frame(&mut pixels).map_err(invalid)?;
    reader.finish().map_err(invalid)?;
    let mut selected = Vec::with_capacity((w * h) as usize);
    for pixel in pixels.chunks_exact(frame.color_type.samples()) {
        let (rgb, alpha) = match pixel {
            [v] if frame.color_type == ColorType::Grayscale => ([*v; 3], 255),
            [v, a] => ([*v; 3], *a),
            [r, g, b] => ([*r, *g, *b], 255),
            [r, g, b, a] => ([*r, *g, *b], *a),
            _ => return Err("Unsupported PNG color type.".into()),
        };
        selected.push(
            alpha >= mask.min_alpha
                && mask.color.is_none_or(|color| {
                    rgb.into_iter()
                        .zip(color)
                        .all(|(a, b)| a.abs_diff(b) <= mask.tolerance)
                }),
        );
    }
    Ok((selected, w as usize, h as usize))
}

// Each bit marks an outgoing unit edge. Ordering corners by row, then column
// gives stable path indices even when two islands have the same area.
type Corner = (usize, usize);
type Edges = BTreeMap<Corner, u8>;
const RIGHT: u8 = 0;
const DOWN: u8 = 1;
const LEFT: u8 = 2;
const UP: u8 = 3;

fn boundary(pixels: &[bool], w: usize, h: usize) -> Checked<Edges> {
    let mut edges = Edges::new();
    let mut count = 0;
    for (i, _) in pixels.iter().enumerate().filter(|(_, on)| **on) {
        let (x, y) = (i % w, i / w);
        for (exposed, corner, direction) in [
            (y == 0 || !pixels[i - w], (y, x), RIGHT),
            (x + 1 == w || !pixels[i + 1], (y, x + 1), DOWN),
            (y + 1 == h || !pixels[i + w], (y + 1, x + 1), LEFT),
            (x == 0 || !pixels[i - 1], (y + 1, x), UP),
        ] {
            if exposed {
                count += 1;
                if count > MAX_POINTS {
                    return Err("PNG outlines exceed 20000 pixel edges. Use a simpler mask.".into());
                }
                *edges.entry(corner).or_default() |= 1 << direction;
            }
        }
    }
    Ok(edges)
}

fn outline(edges: &mut Edges, start: Corner) -> Checked<Vec<Pair>> {
    let mut path = Vec::new();
    let mut current = start;
    let mut previous = RIGHT;
    loop {
        let (y, x) = current;
        let outgoing = edges.get_mut(&current).ok_or("Incomplete PNG contour.")?;
        // At a diagonal contact turn left to keep a one-pixel diagonal stroke connected.
        let left = (previous + 3) % 4;
        let direction = if *outgoing & (1 << left) != 0 {
            left
        } else {
            outgoing.trailing_zeros() as u8
        };
        *outgoing &= !(1 << direction);
        if *outgoing == 0 {
            edges.remove(&current);
        }
        if current == start || direction != previous {
            path.push([x as f64, y as f64]);
        }
        previous = direction;
        current = match direction {
            RIGHT => (y, x + 1),
            DOWN => (y + 1, x),
            LEFT => (y, x - 1),
            UP => (y - 1, x),
            _ => unreachable!(),
        };
        if current == start {
            return Ok(path);
        }
    }
}

fn area(path: &[Pair]) -> f64 {
    path.iter()
        .zip(path.iter().cycle().skip(1))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum::<f64>()
        .abs()
        * 0.5
}

fn close(mut path: Vec<Pair>, fold: Fold) -> Vec<Pair> {
    if fold != Fold::Progress {
        // Start at a turn so the seam does not split an increasing run. Collapse
        // staircase risers within a run, retaining both sides of actual reversals.
        let first = (0..path.len())
            .min_by(|&a, &b| path[a][0].total_cmp(&path[b][0]))
            .unwrap();
        path.rotate_left(first);
        let mut line = Vec::new();
        let mut i = 0;
        while i < path.len() {
            let mut p = path[i];
            if i > 0 && i + 1 < path.len() && p[0] == path[i + 1][0] {
                let next = path[(i + 2) % path.len()];
                if (p[0] - path[i - 1][0]) * (next[0] - p[0]) > 0. {
                    i += 1;
                    p[1] = (p[1] + path[i][1]) * 0.5;
                }
            }
            line.push(p);
            i += 1;
        }
        path = line;
    }
    path.push(path[0]);
    path
}

pub(super) fn trace(bytes: &[u8], mask: PngMask, fold: Fold) -> Checked<Vec<Vec<Pair>>> {
    let (pixels, w, h) = decode(bytes, mask)?;
    let mut edges = boundary(&pixels, w, h)?;
    if edges.is_empty() {
        return Err("No PNG pixels match the alpha and color thresholds.".into());
    }
    let mut paths = Vec::new();
    let mut largest = 0.;
    while let Some((&start, _)) = edges.first_key_value() {
        let path = outline(&mut edges, start)?;
        if mask.largest_only {
            let size = area(&path);
            if size <= largest {
                continue;
            }
            largest = size;
            paths.clear();
        }
        if paths.len() == MAX_PATHS {
            return Err(LIMIT.into());
        }
        paths.push(close(path, fold));
    }
    svg::fold_paths(paths, [0., h as f64], fold)
}
