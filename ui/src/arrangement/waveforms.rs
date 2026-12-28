//! Keep only visible clip windows. All transport and page decoding run on Remote.
use super::{Timeline, label};
use crate::{remote::Remote, tr};
use egui::{Color32, Mesh, Painter, Rect, Shape, pos2};
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};
use velto_protocol::{
    Clip, Document,
    media::{PeakPage, PeakQuery},
};

const MAX_CLIPS: usize = 512;
const MAX_COLUMNS: u32 = 65_536;

#[derive(Default)]
pub(crate) struct Waveforms {
    session: Option<(u64, u64)>,
    offline: HashSet<String>,
    visible: HashMap<String, Entry>,
    columns: u32,
    wanted: Option<PeakQuery>,
    pending: Option<(Instant, PeakQuery)>,
}

struct Entry {
    seen: bool,
    query: PeakQuery,
    peaks: Option<Vec<[f32; 2]>>,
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
        self.visible.retain(|_, v| std::mem::take(&mut v.seen));
        self.columns = 0;
        let Some(query) = self.wanted.take() else {
            return;
        };
        let ticket = Instant::now();
        let mut request = serde_json::json!(query);
        request["op"] = "read_media_peaks".into();
        // If the command queue is full, the next draw can try again.
        if remote.media_peaks(ticket, request) {
            self.pending = Some((ticket, query));
        }
    }

    pub fn receive(&mut self, ticket: Instant, page: Option<PeakPage>) {
        let Some((_, query)) = self.pending.take_if(|(t, _)| *t == ticket) else {
            return;
        };
        let page = page.filter(|p| {
            p.revision == query.revision
                && Some(p.media_generation) == query.media_generation
                && p.clip_uid == query.clip_uid
                && p.columns == query.columns
                && p.offset == 0
        });
        if let Some(p) = &page
            && !p.prepared
        {
            self.offline.insert(p.id.clone());
            return;
        }
        let peaks = page
            .filter(|p| p.peaks.len() == query.columns as usize)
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
        let Some((revision, generation)) = self.session else {
            return;
        };
        let visible = p.clip_rect();
        if !visible.is_positive() {
            return;
        }
        let hint = |key| label(p, visible, tr(zh, key), 10., color);
        if generation == 0 || self.offline.contains(&clip.media.as_ref().unwrap().source) {
            hint(if visible.width() >= 170. {
                "Not loaded · Prepare in Inspector"
            } else {
                "Not loaded"
            });
            return;
        }

        // Keep both onsets at the inset edges. Only scrolling crops the request.
        let start = if visible.left() == inner.left() {
            clip.start
        } else {
            t.beat(visible.left()).max(clip.start)
        };
        let end = if visible.right() == inner.right() {
            clip.start + clip.length
        } else {
            t.beat(visible.right()).min(clip.start + clip.length)
        };
        let columns =
            ((visible.width() * p.pixels_per_point()).ceil() as u32).clamp(1, PeakQuery::PAGE_SIZE);
        if start >= end || self.columns + columns > MAX_COLUMNS {
            return;
        }
        self.columns += columns;
        if let Some(entry) = self.visible.get_mut(&clip.uid)
            && (entry.query.start, entry.query.end, entry.query.columns) == (start, end, columns)
        {
            entry.seen = true;
            if let Some(peaks) = &entry.peaks {
                paint(p, inner, peaks, color);
            } else {
                hint("Waveform unavailable");
            }
        } else if self.wanted.is_none() && self.pending.is_none() && self.visible.len() < MAX_CLIPS
        {
            self.wanted = Some(PeakQuery {
                revision,
                clip_uid: clip.uid.clone(),
                start,
                end,
                columns,
                offset: None,
                limit: None,
                media_generation: Some(generation),
            });
        }
    }
}

fn paint(p: &Painter, inner: Rect, peaks: &[[f32; 2]], color: Color32) {
    let visible = p.clip_rect();
    let middle = inner.center().y;
    let half = inner.height() / 2.;
    let y = |level: f32| middle - level.clamp(-1., 1.) * half;
    let x = |i: usize| visible.left() + visible.width() * (i as f32 / peaks.len() as f32);
    let mut mesh = Mesh::default();
    mesh.reserve_vertices(peaks.len() * 4);
    mesh.reserve_triangles(peaks.len() * 2);
    let radius = 0.5 / p.pixels_per_point();
    for (i, &[lo, hi]) in peaks.iter().enumerate() {
        mesh.add_colored_rect(
            Rect::from_min_max(pos2(x(i), y(hi) - radius), pos2(x(i + 1), y(lo) + radius)),
            color,
        );
    }
    p.add(Shape::mesh(mesh));
}
