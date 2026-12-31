//! One preview plan owns a fixed set of track records. Only the final owner
//! of an adopted source/strip pair publishes timings, once per sampled fragment.
use super::{BLOCK, Bus, Channel, Graph, Project};
use crate::{
    audio::Audio,
    plugins::host::shared::metering::{Meter, TrackLoad},
};
use serde_json::{Value, json};
use std::{mem::size_of_val, sync::Arc};

#[cfg(test)]
mod tests;

struct Track {
    index: usize,
    id: String,
    buffer_bytes: usize,
    processing: Meter<1>,
}

#[derive(Clone, Default)]
pub(crate) struct TrackMeters {
    generation: u64,
    tracks: Arc<[Track]>,
}

#[derive(Default)]
pub(super) struct Sampler {
    meters: TrackMeters,
    next: usize,
    remaining: usize,
}

impl Sampler {
    // Round-robin by scheduled slot. Tiny loop fragments share one clock
    // budget, and unpublished graphs (including export) have no meters.
    pub(super) fn select(&mut self, frames: usize) -> Option<usize> {
        let count = self.meters.tracks.len();
        if count == 0 || frames == 0 {
            return None;
        }
        if self.remaining >= frames {
            self.remaining -= frames;
            return None;
        }
        self.remaining = (self.remaining + BLOCK).saturating_sub(frames);
        let slot = self.next;
        self.next = (slot + 1) % count;
        Some(slot)
    }

    pub(super) fn publish(&self, slot: usize, frames: usize, [source, strip]: [u64; 2]) {
        self.meters.tracks[slot].processing.record(
            self.meters.generation,
            frames as u32,
            &[source.saturating_add(strip)],
        );
    }
}

impl Channel {
    // Count only owned sample storage with a known size. A helper owns two
    // scratch buses but borrows the same instrument and media as its channel.
    fn buffer_bytes(&self, scratch: usize) -> usize {
        let mut bytes =
            2 * (1 + scratch) * size_of::<Bus>() + size_of_val(&*self.source_delay.frames);
        for insert in &self.inserts {
            bytes += size_of_val(insert.keys.as_slice())
                + size_of_val(insert.returns.as_slice())
                + size_of_val(&*insert.align.frames)
                + size_of_val(&*insert.latency.frames)
                + insert
                    .worker
                    .as_ref()
                    .map_or(0, |worker| worker.buffer_bytes());
        }
        for output in &self.outputs {
            bytes += size_of_val(&*output.delay.frames);
        }
        bytes
    }
}

impl Graph {
    // Called once on the control thread after attaching all live endpoints.
    pub(in crate::audio) fn track_meters(&mut self, project: &Project) -> TrackMeters {
        let channels = &self.nodes.channels;
        let scratch = self.schedule.scratch_copies(channels.len());
        let tracks = channels
            .iter()
            .zip(scratch)
            .map(|(channel, copies)| Track {
                index: channel.track,
                id: project.tracks[channel.track].id.clone(),
                buffer_bytes: channel.buffer_bytes(copies),
                processing: Meter::default(),
            })
            .collect();
        let meters = TrackMeters {
            generation: rand::random_range(1..1u64 << 53),
            tracks,
        };
        self.schedule.sampler = Sampler {
            meters: meters.clone(),
            ..Default::default()
        };
        meters
    }
}

impl TrackMeters {
    fn annotate(&self, status: &mut Value, project: &Project, rate: u32) {
        let Some(rows) = status["track_load"].as_object_mut() else {
            return;
        };
        for track in self.tracks.iter() {
            if project
                .tracks
                .get(track.index)
                .is_none_or(|t| t.id != track.id)
            {
                continue;
            }
            let row = rows
                .entry(track.id.as_str())
                .or_insert_with(|| TrackLoad::default().row());
            row["graph_generation"] = json!(self.generation);
            row["graph_buffer_bytes"] = json!(track.buffer_bytes);
            row["sampled_graph_processing"] = track
                .processing
                .read(self.generation, 1)
                .and_then(|snapshot| snapshot.processing(0, rate))
                .unwrap_or(Value::Null);
        }
    }
}

pub(crate) fn annotate_track_load(status: &mut Value, project: &Project, audio: Option<&Audio>) {
    if let Some(audio) = audio
        && let Some(meters) = &audio.track_meters
    {
        meters.annotate(status, project, audio.sample_rate());
    }
}
