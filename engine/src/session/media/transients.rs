//! Read a single analysis page. A caller can cancel by dropping the continuation.
use super::super::time_map::Placement;
use super::{Outcome, Session, Value, invalid, json};
use crate::audio::media::transients::{Attack, analyze};
use crate::model::{
    BeatRange, Project,
    media::{ClipParameter, Source, TransientMarker, TransientPage, TransientQuery},
};

#[cfg(test)]
#[path = "transients/tests.rs"]
mod tests;

impl Session {
    pub(in crate::session) fn read_media_transients(
        &self,
        query: TransientQuery,
    ) -> Outcome<Value> {
        self.check(query.revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        if query.media_generation != self.media.generation() {
            return Err((
                "conflict",
                "Prepared media changed. Restart transient detection.".into(),
            ));
        }
        let project = self.project()?;
        let placement = Placement::find(project, &query.clip_uid).map_err(invalid)?;
        let region = placement.region;
        let loaded = self
            .media
            .loaded(&region.source)
            .ok_or_else(|| invalid("Prepare the media source before detecting transients."))?;
        let analysis = analyze(loaded, region, &query).map_err(invalid)?;
        let markers = analysis
            .attacks
            .into_iter()
            .map(|attack| marker(project, &placement, &loaded.native, attack))
            .collect::<Result<_, _>>()
            .map_err(invalid)?;
        let end = analysis.end_offset_frames;
        let length = analysis.bounds.end - analysis.bounds.start;
        Ok(json!(TransientPage {
            revision: query.revision,
            media_generation: query.media_generation,
            reverse_automation_ignored: has_reverse_automation(project, &query.clip_uid),
            clip_uid: query.clip_uid,
            id: region.source.clone(),
            fingerprint: loaded.fingerprint.clone(),
            sample_rate: analysis.rate,
            channels: analysis.channels,
            reverse: region.edits.reverse,
            source_start_frame: analysis.bounds.start,
            source_end_frame: analysis.bounds.end,
            start_beat: placement.clip.start,
            end_beat: placement.clip.start + placement.clip.length,
            duration_seconds: region.output_seconds(),
            threshold_dbfs: query.threshold_dbfs,
            offset_frames: query.offset_frames,
            end_offset_frames: end,
            next_offset_frames: (end < length).then_some(end),
            markers,
        }))
    }
}

fn has_reverse_automation(project: &Project, uid: &str) -> bool {
    let address = ClipParameter::Reverse.address(uid);
    project
        .curves
        .instances
        .iter()
        .any(|lane| lane.target == address)
}

fn marker(
    project: &Project,
    placement: &Placement<'_>,
    native: &Source,
    attack: Attack,
) -> Result<TransientMarker, String> {
    let region = placement.region;
    let start = placement.clip.start;
    let end = start + placement.clip.length;
    let source_seconds = region.seconds_at_frame(native, attack.source_frame)?;
    let local_seconds = region.local_at(source_seconds);
    let beat = if local_seconds == 0. {
        start
    } else {
        project.beat_at_seconds(project.seconds_at(start) + local_seconds)
    };
    if !(0. ..region.output_seconds()).contains(&local_seconds) || !(start..end).contains(&beat) {
        return Err("Transient outside the media placement.".into());
    }
    let slice_candidate = !BeatRange::same_beat(beat, start) && !BeatRange::same_beat(beat, end);
    Ok(TransientMarker {
        source_frame: attack.source_frame,
        source_seconds,
        local_seconds,
        beat,
        peak_dbfs: attack.peak_dbfs,
        slice_candidate,
    })
}
