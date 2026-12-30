//! Keep only visible clip windows. All transport and page decoding run on Remote.
use super::{Timeline, clip_content, label};
use crate::{remote::Remote, tr};
use egui::{Color32, Mesh, Painter, Rect, Shape, pos2};
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};
use velto_protocol::{
    BeatRange, Clip, Document,
    media::{PeakPage, PeakQuery},
};

#[cfg(test)]
mod tests;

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
    peaks: Option<Vec<[f32; 2]>>,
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
        let query = request.query;
        let page = page.filter(|p| {
            p.revision == query.revision
                && Some(p.media_generation) == query.media_generation
                && p.clip_uid == query.clip_uid
                && p.id == request.source
                && BeatRange::same_beat(p.start, query.start)
                && BeatRange::same_beat(p.end, query.end)
                && p.columns == query.columns
                && p.offset == 0
                && p.next_offset.is_none()
        });
        if let Some(p) = &page
            && !p.prepared
            && p.peaks.is_empty()
        {
            self.offline.insert(request.source);
            return;
        }
        let peaks = page
            .filter(|p| {
                p.prepared
                    && p.peaks.len() == query.columns as usize
                    && p.peaks
                        .iter()
                        .all(|[lo, hi]| lo.is_finite() && hi.is_finite() && lo <= hi)
            })
            .map(|p| p.peaks);
        self.visible.insert(
            query.clip_uid.clone(),
            Entry {
                seen: false,
                query,
                peaks,
            },
        );
    }

    pub(super) fn draw(
        &mut self,
        t: &Timeline,
        p: &Painter,
        inner: Rect,
        clip: &Clip,
        color: Color32,
        zh: bool,
    ) {
        let visible = p.clip_rect();
        if !visible.is_positive() {
            return;
        }
        let px = p.pixels_per_point();
        let preview = self.preview(clip, inner, visible, px, |x| t.beat(x));
        let hint = match preview {
            Preview::Ready(peaks) => return paint(p, inner, peaks, color),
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
        let Some((revision, generation)) = self.session else {
            return Preview::Unavailable;
        };
        let source = &clip.media.as_ref().unwrap().source;
        if generation == 0 || self.offline.contains(source) {
            return Preview::Unloaded;
        }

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
        let columns = ((visible.width() * px).ceil() as u32).clamp(1, PeakQuery::PAGE_SIZE);
        if start >= end || self.columns + columns > MAX_COLUMNS {
            return Preview::Unavailable;
        }
        self.columns += columns;
        let full = self.visible.len() >= MAX_CLIPS;
        if let Some(entry) = self.visible.get_mut(&clip.uid)
            && (entry.query.start, entry.query.end, entry.query.columns) == (start, end, columns)
        {
            entry.seen = true;
            return entry
                .peaks
                .as_deref()
                .map_or(Preview::Unavailable, Preview::Ready);
        }
        if full {
            return Preview::Unavailable;
        }
        if self.wanted.is_none() && self.pending.is_none() {
            self.wanted = Some(Request {
                source: source.clone(),
                query: PeakQuery {
                    revision,
                    clip_uid: clip.uid.clone(),
                    start,
                    end,
                    columns,
                    offset: None,
                    limit: None,
                    media_generation: Some(generation),
                },
            });
        }
        Preview::Pending
    }
}

fn paint(p: &Painter, inner: Rect, peaks: &[[f32; 2]], color: Color32) {
    let mut mesh = Mesh::default();
    mesh.reserve_vertices(peaks.len() * 4);
    mesh.reserve_triangles(peaks.len() * 2);
    for bar in columns(inner, p.clip_rect(), peaks, p.pixels_per_point()) {
        mesh.add_colored_rect(bar, color);
    }
    p.add(Shape::mesh(mesh));
}

fn columns(inner: Rect, visible: Rect, peaks: &[[f32; 2]], px: f32) -> impl Iterator<Item = Rect> {
    let middle = inner.center().y;
    let half = inner.height() / 2.;
    let radius = 0.5 / px;
    peaks.iter().enumerate().map(move |(i, &[lo, hi])| {
        let y = |level: f32| middle - level.clamp(-1., 1.) * half;
        let x = |i: usize| visible.left() + visible.width() * (i as f32 / peaks.len() as f32);
        Rect::from_min_max(pos2(x(i), y(hi) - radius), pos2(x(i + 1), y(lo) + radius))
    })
}
