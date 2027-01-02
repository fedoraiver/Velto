//! One approved ARA source feeds its own strip before source delay. The
//! endpoint belongs exclusively to a published plan or a private export.
use super::{BLOCK, Project, Routing, Stereo, controls::StripClock, graph::Clock, media};
use crate::{
    model::{Clip, media::Region},
    plugins::host::{
        ara::Worker,
        shared::{Endpoint, NoteOns},
    },
};
use std::{collections::HashSet, ops::Range};

mod offline;
pub(crate) use offline::Frozen;
pub(super) use offline::authorize;
#[cfg(test)]
mod tests;

pub(super) fn enabled(region: &Region) -> bool {
    !region.edits.muted && region.edits.ara.as_ref().is_some_and(|b| !b.bypassed)
}

pub(crate) fn selection_requires_host(project: &Project, clips: &[String]) -> bool {
    let selected: HashSet<_> = clips.iter().collect();
    project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .any(|clip| selected.contains(&clip.uid) && clip.media.as_ref().is_some_and(enabled))
}

fn placements<'a>(
    p: &'a Project,
    routing: &Routing,
    rate: f64,
    range: Range<u64>,
) -> impl Iterator<Item = (usize, &'a Clip)> {
    p.tracks
        .iter()
        .enumerate()
        .filter(move |(i, _)| routing.sources[*i])
        .flat_map(|(i, track)| track.clips.iter().map(move |clip| (i, clip)))
        .filter(move |(_, clip)| {
            clip.media.as_ref().is_some_and(enabled)
                && media::placement(p, clip, rate, &range).is_some()
        })
}

pub(crate) fn required<'a>(
    p: &'a Project,
    routing: &Routing,
    rate: f64,
    range: Range<u64>,
) -> Result<Option<&'a str>, String> {
    let mut targets = placements(p, routing, rate, range);
    let first = targets.next().map(|(_, clip)| clip.uid.as_str());
    if targets.next().is_some() {
        return Err("Export supports one enabled ARA clip per output. Bypass the others.".into());
    }
    Ok(first)
}

pub(super) struct Renderer {
    pub(super) track: usize,
    pub(super) latency: usize,
    pub(super) level: media::Timeline,
    pub(super) audition: bool,
    endpoint: Endpoint,
    cursor: Option<StripClock>,
    remaining: usize,
}

impl Renderer {
    pub(super) fn stop_sounds(&mut self) {
        self.endpoint.stop_sounds();
    }

    pub(super) fn prepare(
        p: &Project,
        routing: &Routing,
        worker: Option<&Worker>,
        sources: &media::Input<'_>,
        rate: f64,
        range: Range<u64>,
        cursor: Option<StripClock>,
    ) -> Result<Option<Self>, String> {
        let Some(worker) = worker else {
            return Ok(None);
        };
        let cancelled = match sources {
            media::Input::Preview(_) => None,
            media::Input::Export(_, progress) => Some(progress.cancellation()),
        };
        let range = if cursor.is_some() { range } else { 0..u64::MAX };
        let target =
            placements(p, routing, rate, range).find(|(_, clip)| clip.uid == worker.instance());
        // A stopped editor may audition anywhere. A muted or bypassed
        // placement must never reactivate the endpoint.
        let Some((track, _)) = target else {
            return if cancelled.is_some() {
                Err("The ARA export worker does not match the scheduled clip.".into())
            } else {
                Ok(None)
            };
        };
        let Some(latency) = worker.latency_frames() else {
            // The media compiler reports this clip as unavailable. Other
            // preview sources keep playing, while an export fails closed.
            return Ok(None);
        };
        let endpoint = match worker.endpoint(cancelled) {
            Ok(endpoint) if endpoint.matches_buses(0, 0) => endpoint,
            _ if matches!(sources, media::Input::Preview(_)) => return Ok(None),
            Err(error) => return Err(error),
            Ok(_) => return Err("ARA clip processing cannot use auxiliary buses.".into()),
        };
        Ok(Some(Self {
            track,
            latency,
            level: media::Timeline::default(),
            audition: cursor.is_none() && matches!(sources, media::Input::Preview(_)),
            endpoint,
            cursor,
            remaining: latency,
        }))
    }

    // The clip cursor runs ahead by native plus pipeline latency. The
    // endpoint itself presents only due returns. Never delay those again.
    fn exchange(&mut self, clock: &Clock, mut output: &mut [Stereo]) {
        output.fill([0.; 2]);
        while !output.is_empty() {
            let (packet, _) = self.endpoint.begin();
            // begin() cleared the inputs. The ARA renderer reads its own
            // approved snapshot, never the contents of the destination strip.
            let n = clock.contexts(packet, std::iter::once(0), self.cursor, 0, 0, output.len());
            let (part, rest) = output.split_at_mut(n);
            self.endpoint.exchange(part, &mut [], 0, NoteOns::default());
            if let Some(cursor) = &mut self.cursor {
                cursor.advance(n);
            }
            output = rest;
        }
    }

    pub(super) fn prime(&mut self, clock: &Clock, frames: usize) -> usize {
        let n = self.remaining.min(frames);
        if n != 0 {
            self.exchange(clock, &mut [[0.; 2]; BLOCK][..n]);
            self.remaining -= n;
        }
        n
    }

    pub(super) fn mix(&mut self, clock: &Clock, start: Option<u64>, output: &mut [Stereo]) {
        if start.is_none() && !self.audition {
            // After the input range only the downstream delays and effects
            // drain. In particular an export tail cannot contain editor audio.
            return;
        }
        let mut wet = [[0.; 2]; BLOCK];
        let wet = &mut wet[..output.len()];
        self.exchange(clock, wet);
        let mut levels = [[1.; 2]; BLOCK];
        if let Some(frame) = start
            && !self.level.mix(frame, &mut levels[..output.len()], false)
        {
            return;
        }
        // Stopped editor auditions have no arrangement position or envelope.
        for ((out, input), level) in output.iter_mut().zip(wet).zip(levels) {
            out[0] += input[0] * level[0];
            out[1] += input[1] * level[1];
        }
    }
}
