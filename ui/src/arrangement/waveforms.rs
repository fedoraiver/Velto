//! Keep only visible clip windows. All transport and page decoding run on Remote.
use super::{Timeline, clip_content, label};
use crate::{remote::Remote, tr};
use egui::{Color32, Mesh, Painter, Rect, Shape, pos2};
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};
use velto_protocol::{
    BeatRange, Clip, Document, Project,
    media::{PeakPage, PeakQuery},
};

#[cfg(test)]
pub(super) mod tests;

const MAX_CLIPS: usize = 512;
const MAX_COLUMNS: u32 = 65_536;

#[derive(Default)]
pub(crate) struct Waveforms {
    session: Option<(u64, u64)>,
    offline: HashSet<String>,
    visible: HashMap<String, Entry>,
    columns: u32,
    wanted: Option<Request>,
    pending: Option<(Instant, Request)>,
}

struct Request {
    source: String,
    query: PeakQuery,
}

struct Entry {
    seen: bool,
    query: PeakQuery,
    // A prefix can be extended only by the next page of this exact window.
    // Never project an incomplete prefix over the whole placement.
    peaks: Option<Vec<[f32; 2]>>,
}

// The engine accepts only beats inside the original placement. A trim keeps
// the overlapping audio at the same time. A move preserves elapsed seconds.
pub(super) struct Projection<'a> {
    pub project: &'a Project,
    pub original: &'a Clip,
    pub shift: f64,
}

#[derive(Debug, PartialEq)]
enum Preview<'a> {
    Ready(&'a [[f32; 2]]),
    Pending,
    Unloaded,
    Unavailable,
}

pub(super) fn content(rect: Rect) -> Rect {
    let mut inner = clip_content(rect);
    // Keep at least half of very short placements for the waveform.
    let inset = 3_f32.min(rect.width() * 0.25);
    inner.min.x = rect.left() + inset;
    inner.max.x = rect.right() - inset;
    inner
}

impl Waveforms {
    pub fn sync(&mut self, doc: Option<&Document>, generation: Option<u64>) {
        let session = doc
            .filter(|d| d.error.is_none())
            .map(|d| d.revision)
            .zip(generation);
        if session != self.session {
            *self = Self {
                session,
                ..Default::default()
            };
        }
    }

    pub fn request(&mut self, remote: &Remote) {
        self.enqueue(|ticket, query| {
            let mut request = serde_json::json!(query);
            request["op"] = "read_media_peaks".into();
            remote.media_peaks(ticket, request)
        });
    }

    fn enqueue(&mut self, send: impl FnOnce(Instant, &PeakQuery) -> bool) {
        self.visible.retain(|_, v| std::mem::take(&mut v.seen));
        self.columns = 0;
        let Some(request) = self.wanted.take() else {
            return;
        };
        let ticket = Instant::now();
        // If the command queue is full, the next draw can try again.
        if send(ticket, &request.query) {
            self.pending = Some((ticket, request));
        }
    }

    pub fn receive(&mut self, ticket: Instant, page: Option<PeakPage>) {
        let Some((_, request)) = self.pending.take_if(|(t, _)| *t == ticket) else {
            return;
        };
        let mut query = request.query;
        let offset = query.offset.take().unwrap_or(0);
        let end = (offset + PeakQuery::PAGE_SIZE).min(query.columns);
        let page = page.filter(|p| {
            p.revision == query.revision
                && Some(p.media_generation) == query.media_generation
                && p.clip_uid == query.clip_uid
                && p.id == request.source
                && BeatRange::same_beat(p.start, query.start)
                && BeatRange::same_beat(p.end, query.end)
                && p.columns == query.columns
                && p.offset == offset
        });
        // A prepared first page cannot become unloaded in the same generation.
        if offset == 0
            && let Some(p) = &page
            && !p.prepared
            && p.peaks.is_empty()
            && p.next_offset.is_none()
        {
            self.offline.insert(request.source);
            return;
        }
        let peaks = page
            .filter(|p| {
                p.prepared
                    && p.next_offset == (end < query.columns).then_some(end)
                    && p.peaks.len() == (end - offset) as usize
                    && p.peaks
                        .iter()
                        .all(|[lo, hi]| lo.is_finite() && hi.is_finite() && lo <= hi)
            })
            .map(|p| p.peaks);
        if offset != 0 {
            // The originating window may have scrolled out while in flight.
            if let Some(entry) = self.visible.get_mut(&query.clip_uid)
                && entry.query == query
                && let Some(prefix) = &mut entry.peaks
                && prefix.len() == offset as usize
            {
                match peaks {
                    Some(page) => prefix.extend(page),
                    None => entry.peaks = None,
                }
            }
            return;
        }
        self.visible.insert(
            query.clip_uid.clone(),
            Entry {
                seen: false,
                query,
                peaks,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &mut self,
        t: &Timeline,
        p: &Painter,
        inner: Rect,
        clip: &Clip,
        projection: Option<Projection<'_>>,
        color: Color32,
        zh: bool,
    ) {
        let visible = p.clip_rect();
        if !visible.is_positive() {
            return;
        }
        let px = p.pixels_per_point();
        let preview = if let Some(mapping) = projection {
            let source = mapping.original;
            let original_beat = |x: f32| {
                let fraction = f64::from((x - inner.left()) / inner.width());
                let beat = clip.start + clip.length * fraction;
                let seconds = mapping.project.seconds_at(beat) - mapping.shift;
                mapping
                    .project
                    .beat_at_seconds(seconds.max(0.))
                    .clamp(source.start, source.start + source.length)
            };
            let start = original_beat(visible.left());
            let end = original_beat(visible.right());
            // Reuse the prepared source window even when the inset, tempo or
            // clip duration changes. Never stretch peaks over a new extension.
            if let Some(entry) = self.visible.get_mut(&source.uid)
                && let Some(peaks) = &entry.peaks
                && peaks.len() == entry.query.columns as usize
                && (entry.query.start <= start || BeatRange::same_beat(entry.query.start, start))
                && (entry.query.end >= end || BeatRange::same_beat(entry.query.end, end))
                && self.columns + entry.query.columns <= MAX_COLUMNS
            {
                self.columns += entry.query.columns;
                entry.seen = true;
                let x = |i: usize| {
                    let beat = entry.query.beat(i as u32);
                    let seconds = mapping.project.seconds_at(beat) + mapping.shift;
                    let dest = mapping.project.beat_at_seconds(seconds.max(0.));
                    inner.left() + inner.width() * ((dest - clip.start) / clip.length) as f32
                };
                return paint_mapped(p, inner, peaks, color, x);
            }
            self.read(source, start, end, visible.width() * px)
        } else {
            self.preview(clip, inner, visible, px, |x| t.beat(x))
        };
        let hint = match preview {
            Preview::Ready(peaks) => {
                return paint_mapped(p, inner, peaks, color, |i| {
                    visible.left() + visible.width() * (i as f32 / peaks.len() as f32)
                });
            }
            Preview::Pending => "…",
            Preview::Unloaded if visible.width() >= 170. => "Not loaded · Prepare in Inspector",
            Preview::Unloaded => "Not loaded",
            Preview::Unavailable => "Waveform unavailable",
        };
        if visible.width() < 56. || visible.height() < 10. {
            let center = visible.center();
            let radius = 3_f32.min(visible.height() / 2.).min(visible.width() / 2.);
            let mark = |slope: f32| {
                p.line_segment(
                    [
                        pos2(center.x - radius, center.y - slope * radius),
                        pos2(center.x + radius, center.y + slope * radius),
                    ],
                    (1., color),
                );
            };
            if preview == Preview::Pending {
                mark(0.);
            } else {
                mark(1.);
                mark(-1.);
            }
        } else {
            label(p, visible, tr(zh, hint), 10., color);
        }
    }

    fn preview(
        &mut self,
        clip: &Clip,
        inner: Rect,
        visible: Rect,
        px: f32,
        beat: impl Fn(f32) -> f64,
    ) -> Preview<'_> {
        // Keep both onsets at the inset edges. Only scrolling crops the request.
        let start = if visible.left() == inner.left() {
            clip.start
        } else {
            beat(visible.left()).max(clip.start)
        };
        let end = if visible.right() == inner.right() {
            clip.start + clip.length
        } else {
            beat(visible.right()).min(clip.start + clip.length)
        };
        self.read(clip, start, end, visible.width() * px)
    }

    fn read(&mut self, clip: &Clip, start: f64, end: f64, width: f32) -> Preview<'_> {
        let Some((revision, generation)) = self.session else {
            return Preview::Unavailable;
        };
        let source = &clip.media.as_ref().unwrap().source;
        if generation == 0 || self.offline.contains(source) {
            return Preview::Unloaded;
        }
        // PAGE_SIZE bounds each reply, not the resolution of a wide or HiDPI view.
        let columns = (width.ceil() as u32).clamp(1, MAX_COLUMNS);
        if start >= end || self.columns + columns > MAX_COLUMNS {
            return Preview::Unavailable;
        }
        self.columns += columns;
        let full = self.visible.len() >= MAX_CLIPS;
        let offset = if let Some(entry) = self.visible.get_mut(&clip.uid)
            && (entry.query.start, entry.query.end, entry.query.columns) == (start, end, columns)
        {
            entry.seen = true;
            let Some(peaks) = entry.peaks.as_deref() else {
                return Preview::Unavailable;
            };
            if peaks.len() == columns as usize {
                return Preview::Ready(peaks);
            }
            Some(peaks.len() as u32)
        } else if full {
            return Preview::Unavailable;
        } else {
            None
        };
        if self.wanted.is_none() && self.pending.is_none() {
            self.wanted = Some(Request {
                source: source.clone(),
                query: PeakQuery {
                    revision,
                    clip_uid: clip.uid.clone(),
                    start,
                    end,
                    columns,
                    offset,
                    limit: None,
                    media_generation: Some(generation),
                },
            });
        }
        Preview::Pending
    }
}

fn paint_mapped(
    p: &Painter,
    inner: Rect,
    peaks: &[[f32; 2]],
    color: Color32,
    x: impl Fn(usize) -> f32,
) {
    let mut mesh = Mesh::default();
    mesh.reserve_vertices(peaks.len() * 4);
    mesh.reserve_triangles(peaks.len() * 2);
    for bar in mapped_columns(inner, peaks, p.pixels_per_point(), x) {
        let clipped = bar.intersect(p.clip_rect());
        if clipped.is_positive() {
            mesh.add_colored_rect(clipped, color);
        }
    }
    if !mesh.is_empty() {
        p.add(Shape::mesh(mesh));
    }
}

fn mapped_columns(
    inner: Rect,
    peaks: &[[f32; 2]],
    px: f32,
    x: impl Fn(usize) -> f32,
) -> impl Iterator<Item = Rect> {
    let middle = inner.center().y;
    let radius = 0.5 / px;
    let half = (inner.height() / 2. - radius).max(0.);
    // A fixed signed log scale keeps quiet peaks visible at normal track
    // heights. Zero stays centered and full scale reaches the clip edges.
    // No surrounding peak or viewport change can alter the same level.
    let y = move |level: f32| {
        let magnitude = (1. + 255. * level.abs().min(1.)).log2() / 8.;
        middle - magnitude.copysign(level) * half
    };
    let mut left = x(0);
    peaks.iter().enumerate().map(move |(i, &[lo, hi])| {
        let right = x(i + 1);
        let rect = Rect::from_min_max(pos2(left, y(hi) - radius), pos2(right, y(lo) + radius));
        left = right;
        rect
    })
}
