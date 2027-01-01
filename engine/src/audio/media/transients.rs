//! Bounded, stateless analysis of prepared source frames on the request thread.
//! Each page uses its own snapshot reader, independent of playback and export.
use super::{Loaded, Stereo, storage::FRAMES};
use crate::model::media::{Region, TransientQuery};
use std::ops::Range;

#[cfg(test)]
mod paging;
#[cfg(test)]
mod tests;

// Compare with the preceding ~12 ms. Keep the strongest rise in a neighborhood
// of the same radius, breaking ties in playback order.
const RADIUS: usize = 6;

#[derive(Debug, PartialEq)]
pub(crate) struct Attack {
    pub source_frame: u64,
    pub peak_dbfs: f32,
}

pub(crate) struct Analysis {
    pub bounds: Range<u64>,
    pub end_offset_frames: u64,
    pub rate: u32,
    pub channels: usize,
    pub attacks: Vec<Attack>,
}

pub(crate) fn analyze(
    source: &Loaded,
    region: &Region,
    query: &TransientQuery,
) -> Result<Analysis, String> {
    let rate = source.native.sample_rate.ok_or("Missing source rate.")?;
    let bounds = region
        .frame_range(&source.native)
        .ok_or("Media clip outside the prepared source.")?;
    let length = bounds.end - bounds.start;
    let end = query
        .page_end(rate, length)
        .ok_or("Expected a native frame offset within the clip.")?;
    if !(TransientQuery::MIN_DBFS..=0.).contains(&query.threshold_dbfs) {
        return Err("Use a transient threshold from -72 to 0 dBFS.".into());
    }
    let page = query.offset_frames..end;
    let width = TransientQuery::window_frames(rate);
    let context = context_range(page.clone(), width, length);
    let reverse = region.edits.reverse;
    let span = source_span(&bounds, &context, reverse);
    let mut reader = source.reader();
    let mut levels = Vec::with_capacity((span.end - span.start) as usize);
    for block in storage_blocks(span.start as usize..span.end as usize) {
        levels.extend(reader.slice(block)?.iter().map(magnitude));
    }
    if reverse {
        levels.reverse();
    }
    let attacks = detect(
        &levels,
        width as usize,
        context.start,
        page,
        query.threshold_dbfs,
        |offset| {
            // In reverse, sample n is entered at boundary n + 1.
            if reverse {
                bounds.end - offset
            } else {
                bounds.start + offset
            }
        },
    );
    Ok(Analysis {
        bounds,
        end_offset_frames: end,
        rate,
        channels: source.channels,
        attacks,
    })
}

fn source_span(bounds: &Range<u64>, context: &Range<u64>, reverse: bool) -> Range<u64> {
    if reverse {
        bounds.end - context.end..bounds.end - context.start
    } else {
        bounds.start + context.start..bounds.start + context.end
    }
}

fn storage_blocks(mut span: Range<usize>) -> impl Iterator<Item = Range<usize>> {
    std::iter::from_fn(move || {
        if span.is_empty() {
            return None;
        }
        let at = span.start;
        span.start = at.saturating_add(FRAMES - at % FRAMES).min(span.end);
        Some(at..span.start)
    })
}

fn magnitude(&[left, right]: &Stereo) -> f32 {
    left.abs().max(right.abs())
}

fn context_range(page: Range<u64>, width: u64, length: u64) -> Range<u64> {
    // Anchor to the cut, never to a request or a storage block. The earliest
    // competing rise needs its own history. No context crosses a trim.
    let start = (page.start / width).saturating_sub(2 * RADIUS as u64);
    let end = page.end.div_ceil(width).saturating_add(RADIUS as u64);
    start * width..length.min(end.saturating_mul(width))
}

fn detect(
    levels: &[f32],
    width: usize,
    base: u64,
    page: Range<u64>,
    threshold_dbfs: f32,
    boundary: impl Fn(u64) -> u64,
) -> Vec<Attack> {
    let peaks: Vec<_> = levels
        .chunks(width)
        .map(|chunk| chunk.iter().copied().fold(0., f32::max))
        .collect();
    let mut rises = Vec::with_capacity(peaks.len());
    for (i, &peak) in peaks.iter().enumerate() {
        let prior = peaks[i.saturating_sub(RADIUS)..i]
            .iter()
            .copied()
            .fold(0., f32::max);
        rises.push(if peak >= 2. * prior { peak - prior } else { 0. });
    }
    let mut attacks = Vec::new();
    for (i, chunk) in levels.chunks(width).enumerate() {
        let rise = rises[i];
        if rise <= 0.
            || rises[i.saturating_sub(RADIUS)..i]
                .iter()
                .any(|&r| r >= rise)
            || rises[i + 1..rises.len().min(i + 1 + RADIUS)]
                .iter()
                .any(|&r| r > rise)
        {
            continue;
        }
        let peak = peaks[i];
        let peak_dbfs = 20. * peak.log10();
        if peak_dbfs < threshold_dbfs {
            continue;
        }
        // Locate the leading slope, not the peak or the fixed window edge.
        let floor = peak - rise * 0.75;
        let index = chunk.iter().position(|&v| v >= floor).unwrap();
        let offset = base + (i * width + index) as u64;
        if page.contains(&offset) {
            attacks.push(Attack {
                source_frame: boundary(offset),
                peak_dbfs,
            });
        }
    }
    attacks
}
