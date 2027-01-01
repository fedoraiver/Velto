//! One tentative review and one previously accepted set per Arrangement.
//! Both are local to the current document and prepared media generation.
use super::{Theme, Timeline, menu_item};
use crate::{remote::Remote, tr};
use egui::{Button, Painter, Rect, Slider, Ui, pos2};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::atomic::{AtomicU64, Ordering},
};
use velto_protocol::{
    BeatRange, Clip, Document,
    media::{TransientMarker, TransientPage, TransientQuery},
};

mod controls;
#[cfg(test)]
mod tests;

const MAX_MARKERS: usize = 16_384;
const UNAVAILABLE: &str = "Detection unavailable. Check the prepared source and try again.";

#[derive(Default)]
pub(crate) struct Transients {
    session: Option<(u64, u64)>,
    preview: Option<Review>,
    accepted: Option<Review>,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Ready,
    Pending(u64),
    Complete,
    Failed(&'static str),
}

struct Review {
    query: TransientQuery,
    source: String,
    start: f64,
    end: f64,
    reverse: bool,
    offset: f64,
    duration: f64,
    output: f64,
    state: State,
    // Accumulate a contiguous prefix. Keep the header for source verification.
    prefix: Option<TransientPage>,
    threshold: f32,
    excluded: HashSet<u64>,
    first: usize,
}

impl Transients {
    pub(crate) fn sync(&mut self, doc: Option<&Document>, generation: Option<u64>) {
        let session = doc
            .filter(|d| d.error.is_none() && d.project.is_some())
            .map(|d| d.revision)
            .zip(generation);
        if self.session != session {
            *self = Self {
                session,
                ..Default::default()
            };
        }
    }

    pub(super) fn menu(&mut self, ui: &mut Ui, clip: &Clip, zh: bool) {
        if clip.media.is_none() {
            return;
        }
        if self.session.is_none() {
            ui.add_enabled(false, Button::new(tr(zh, "Detect onsets…")))
                .on_disabled_hover_text(tr(zh, UNAVAILABLE));
        } else if menu_item(ui, zh, "Detect onsets…", "") {
            self.begin(clip);
        }
    }

    fn begin(&mut self, clip: &Clip) {
        let (Some((revision, media_generation)), Some(region)) = (self.session, &clip.media) else {
            return;
        };
        self.preview = Some(Review {
            query: TransientQuery {
                revision,
                media_generation,
                clip_uid: clip.uid.clone(),
                // Peak filtering is independent of onset location. Read once so
                // dragging the threshold never queues a new scan.
                threshold_dbfs: TransientQuery::MIN_DBFS,
                offset_frames: 0,
            },
            source: region.source.clone(),
            start: clip.start,
            end: clip.start + clip.length,
            reverse: region.edits.reverse,
            offset: region.offset_seconds,
            duration: region.duration_seconds,
            output: region.output_seconds(),
            state: State::Ready,
            prefix: None,
            threshold: self.accepted.as_ref().map_or(-24., |r| r.threshold),
            excluded: HashSet::new(),
            first: 0,
        });
    }

    pub(crate) fn request(&mut self, remote: &Remote) {
        self.enqueue(|ticket, request| remote.media_transients(ticket, request));
    }

    fn enqueue(&mut self, send: impl FnOnce(u64, Value) -> bool) {
        let Some(review) = self.preview.as_mut().filter(|r| r.state == State::Ready) else {
            return;
        };
        let mut request = json!(review.query);
        request["op"] = "read_media_transients".into();
        // Never reuse an in-flight ticket when a canvas or connection is replaced.
        static NEXT_TICKET: AtomicU64 = AtomicU64::new(1);
        let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
        if send(ticket, request) {
            review.state = State::Pending(ticket);
        }
    }

    pub(crate) fn receive(&mut self, ticket: u64, page: Option<TransientPage>) {
        let Some(review) = self
            .preview
            .as_mut()
            .filter(|r| r.state == State::Pending(ticket))
        else {
            return;
        };
        if let Err(message) = review.append(page) {
            // A denied read can arrive before the snapshot that revokes access.
            self.accepted = None;
            review.prefix = None;
            review.state = State::Failed(message);
        }
    }

    fn accept(&mut self) {
        if let Some(mut review) = self
            .preview
            .take_if(|r| r.state == State::Complete && r.candidates() > 0)
        {
            if let Some(page) = &mut review.prefix {
                page.markers.retain(|m| {
                    m.slice_candidate
                        && m.peak_dbfs >= review.threshold
                        && !review.excluded.contains(&m.source_frame)
                });
            }
            review.first = 0;
            review.excluded.clear();
            self.accepted = Some(review);
        }
    }
}

impl Review {
    fn append(&mut self, page: Option<TransientPage>) -> Result<(), &'static str> {
        let page = page.ok_or(UNAVAILABLE)?;
        let q = &self.query;
        let rate = f64::from(page.sample_rate);
        let start = (self.offset * rate).round() as u64;
        let end = ((self.offset + self.duration) * rate).round() as u64;
        let length = end.saturating_sub(start);
        let next = q.page_end(page.sample_rate, length).ok_or(UNAVAILABLE)?;
        if page.revision != q.revision
            || page.media_generation != q.media_generation
            || page.clip_uid != q.clip_uid
            || page.id != self.source
            || page.fingerprint.is_empty()
            || !(1..=2).contains(&page.channels)
            || page.reverse != self.reverse
            || page.source_start_frame != start
            || page.source_end_frame != end
            || !BeatRange::same_beat(page.start_beat, self.start)
            || !BeatRange::same_beat(page.end_beat, self.end)
            || !BeatRange::same_beat(page.duration_seconds, self.output)
            || page.threshold_dbfs != q.threshold_dbfs
            || page.offset_frames != q.offset_frames
            || page.end_offset_frames != next
            || page.next_offset_frames != (next < length).then_some(next)
            || self.prefix.as_ref().is_some_and(|old| {
                old.fingerprint != page.fingerprint
                    || old.reverse_automation_ignored != page.reverse_automation_ignored
                    || old.sample_rate != page.sample_rate
                    || old.channels != page.channels
            })
        {
            return Err(UNAVAILABLE);
        }
        if self.markers().len() + page.markers.len() > MAX_MARKERS {
            return Err("Too many onsets to display. Try a shorter clip.");
        }
        let mut previous = self.markers().last();
        for m in &page.markers {
            let offset = if self.reverse {
                end.checked_sub(m.source_frame)
            } else {
                m.source_frame.checked_sub(start)
            };
            let source_seconds = if m.source_frame == start {
                self.offset
            } else if m.source_frame == end {
                self.offset + self.duration
            } else {
                m.source_frame as f64 / rate
            };
            if !offset.is_some_and(|v| (q.offset_frames..next).contains(&v))
                || !m.peak_dbfs.is_finite()
                || m.peak_dbfs < q.threshold_dbfs
                || !m.source_seconds.is_finite()
                || !BeatRange::same_beat(m.source_seconds, source_seconds)
                || !(0. ..self.output).contains(&m.local_seconds)
                || !(self.start..self.end).contains(&m.beat)
                || m.slice_candidate
                    && (offset == Some(0)
                        || BeatRange::same_beat(m.beat, self.start)
                        || BeatRange::same_beat(m.beat, self.end))
                || previous.is_some_and(|p| {
                    p.beat >= m.beat
                        || p.local_seconds >= m.local_seconds
                        || if self.reverse {
                            p.source_frame <= m.source_frame
                        } else {
                            p.source_frame >= m.source_frame
                        }
                })
            {
                return Err(UNAVAILABLE);
            }
            previous = Some(m);
        }
        self.query.offset_frames = next;
        self.state = if next < length {
            State::Ready
        } else {
            State::Complete
        };
        if let Some(prefix) = &mut self.prefix {
            prefix.end_offset_frames = next;
            prefix.next_offset_frames = page.next_offset_frames;
            prefix.markers.extend(page.markers);
        } else {
            self.prefix = Some(page);
        }
        Ok(())
    }

    fn markers(&self) -> &[TransientMarker] {
        self.prefix.as_ref().map_or(&[], |p| &p.markers)
    }

    fn included(&self, m: &TransientMarker) -> bool {
        m.slice_candidate
            && m.peak_dbfs >= self.threshold
            && !self.excluded.contains(&m.source_frame)
    }

    fn candidates(&self) -> usize {
        self.markers().iter().filter(|m| self.included(m)).count()
    }
}
