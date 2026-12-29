//! One socket owns the armed input and one uncommitted take. The input frame
//! clock reaches the requested beat after count-in and ignores output seeks.
#[cfg(test)]
#[path = "audio_recording/tests.rs"]
mod tests;
#[path = "audio_recording/writer.rs"]
mod writer;

use super::{Outcome, Session, Value, conflict, count_in::CountIn, invalid, io_error, json};
use crate::model::{
    Project,
    devices::{AudioRecording, Punch, TakeAction, TakeStatus},
};
use std::{
    io,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

// Keep scheduling and project publication independent of sample storage.
trait Writer {
    fn pending(&self) -> usize;
    fn dropped(&self) -> u64;
    fn consume(&mut self, skip: usize, keep: usize) -> io::Result<()>;
    fn finish(self: Box<Self>, frames: u64) -> io::Result<NamedTempFile>;
}

pub(super) struct Take {
    writer: Box<dyn Writer>,
    status: TakeStatus,
    count_in: CountIn,
    elapsed: u64,
    first: u64,
    next: u64,
    limit: u64,
    xruns: u64,
    progress: Instant,
    timeout: Duration,
}

impl Take {
    fn advance(&mut self, project: &Project, xruns: u64) -> Result<(), String> {
        if self.status.ready {
            return Ok(());
        }
        // Snapshot once so even a continuously refilled ring bounds one poll.
        let available = self.writer.pending() as u64;
        let lead = available.min(self.count_in.duration() - self.elapsed);
        let count = (available - lead).min(self.limit - self.next);
        if lead + count > 0 {
            let skip = self.first.saturating_sub(self.next).min(count);
            self.writer
                .consume((lead + skip) as usize, (count - skip) as usize)
                .map_err(|e| format!("Cannot write the take: {e}"))?;
            self.next += count;
            self.elapsed += lead;
            self.progress = Instant::now();
        } else if self.progress.elapsed() > self.timeout {
            return Err("The input stream stopped delivering frames.".into());
        }
        let dropped = self.writer.dropped();
        if dropped != 0 || xruns != self.xruns {
            return Err(format!(
                "Input interrupted: {dropped} dropped frames and {} driver overruns. Take discarded.",
                xruns.wrapping_sub(self.xruns)
            ));
        }
        self.status.frames = self.next.saturating_sub(self.first);
        self.status.count_in_remaining = self.count_in.remaining(self.elapsed);
        self.status.waiting = self.status.count_in_remaining > 0 || self.next < self.first;
        self.status.ready = self.next == self.limit;
        self.status.beat = if self.status.ready {
            self.status.end
        } else {
            project.beat_at_frame(self.next, self.status.sample_rate as f64)
        };
        Ok(())
    }
}

impl Session {
    pub(crate) fn allow_audio_recording(&mut self, allowed: bool) {
        if !allowed {
            self.abort_take("Recording permission was revoked.");
        }
        self.state.devices.recording_allowed = allowed;
    }

    fn unsubscribe_take(&mut self) {
        if let Some(capture) = self.capture.as_mut() {
            capture.feeds[1].unsubscribe();
        }
    }

    pub(super) fn abort_take(&mut self, reason: &str) {
        if self.take.is_some() {
            self.unsubscribe_take();
            self.take = None;
            self.state.devices.recording = None;
            self.state.devices.recording_error = Some(reason.into());
        }
    }

    pub(super) fn poll_take(&mut self) {
        let Some(take) = &mut self.take else { return };
        if take.status.ready {
            return;
        }
        let (Some(input), Some(project)) = (&self.state.devices.input, &self.doc.project) else {
            self.abort_take("Recording input or project disappeared.");
            return;
        };
        if let Err(error) = take.advance(project, input.xruns) {
            self.abort_take(&error);
            return;
        }
        self.state.devices.recording = Some(take.status.clone());
        if take.status.ready {
            self.unsubscribe_take();
        }
    }

    pub(super) fn audio_recording(&mut self, request: AudioRecording) -> Outcome<Value> {
        self.take_command(request, writer::open)
    }

    fn take_command(
        &mut self,
        request: AudioRecording,
        open: impl FnOnce(&mut Self, u32, u64) -> io::Result<Box<dyn Writer>>,
    ) -> Outcome<Value> {
        use TakeAction::*;
        let AudioRecording {
            action,
            revision,
            project_id,
            input,
            track,
            beat,
            count_in_beats,
            punch,
            take_id,
        } = request;
        let start = action == Start;
        if start && self.workspace.is_some() {
            return Err(invalid(
                "Collect a direct copy into a folder before recording new media.",
            ));
        }
        if start != project_id.is_some()
            || start != input.is_some()
            || start != track.is_some()
            || start != beat.is_some()
            || (!start && (punch.is_some() || count_in_beats.is_some()))
            || matches!(action, Start | Stop) != revision.is_some()
            || matches!(action, Stop | Cancel) != take_id.is_some()
        {
            return Err(invalid(
                "Missing or unexpected fields for this audio recording action.",
            ));
        }
        let devices = &self.state.devices;
        if action == Status {
            return Ok(
                json!({"take":devices.recording,"error":devices.recording_error,
                "allowed":self.recording_allowed(),"owns_input":self.connection.is_some() && self.connection == self.input_owner}),
            );
        }
        if !self.recording_allowed() || (!devices.input_allowed && !self.trusted_device_request) {
            return Err((
                "denied",
                "Audio recording requires the verified desktop or local startup approval.".into(),
            ));
        }
        if self.connection.is_none() || self.connection != self.input_owner {
            return Err((
                "denied",
                "Arm the input explicitly on this connection first.".into(),
            ));
        }
        if !start {
            if let Some(revision) = revision {
                self.check(revision)?;
            }
            let take = self
                .take
                .as_ref()
                .filter(|t| Some(&t.status.take_id) == take_id.as_ref())
                .ok_or_else(|| invalid("Unknown audio take. Check audio_recording status."))?;
            if action == Stop && revision != Some(take.status.revision) {
                return Err(conflict());
            }
            self.unsubscribe_take();
            let take = self.take.take().unwrap();
            self.state.devices.recording = None;
            if action == Cancel {
                return Ok(json!({"cancelled":true,"take_id":take_id}));
            }
            let result = self.save_take(take);
            if let Err((_, message)) = &result {
                self.state.devices.recording_error = Some(message.clone());
            }
            return result;
        }

        if self.take.is_some() {
            return Err(("busy", "Save or cancel the active audio take first.".into()));
        }
        let revision = revision.unwrap();
        self.check(revision)?;
        let project = self.project()?;
        if Some(&project.id) != project_id.as_ref() {
            return Err(conflict());
        }
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        self.verify_source()?;
        let stream = devices
            .input
            .as_ref()
            .ok_or_else(|| ("audio", "Input unavailable.".into()))?;
        if input.as_ref() != Some(&stream.id)
            || input != devices.settings.input
            || track != devices.armed_track
        {
            return Err(invalid("Use the currently armed input and track IDs."));
        }
        let rate = stream.sample_rate;
        let beat = beat.unwrap();
        let Punch { start, end } = punch.unwrap_or(Punch {
            start: beat,
            end: project.beats(),
        });
        if !(0. <= beat && beat <= start && start < end && end <= project.beats()) {
            return Err(invalid(
                "Expected 0 <= beat <= punch start < punch end <= project length.",
            ));
        }
        let at = |b| project.frame_at(b, rate as f64);
        let count_in_beats = count_in_beats.unwrap_or_default();
        let count_in = CountIn::new(project, beat, count_in_beats, rate as f64)?;
        let (next, first, limit) = (at(beat), at(start), at(end));
        if limit <= first {
            return Err(invalid(
                "The recording range must contain at least one input frame.",
            ));
        }
        let status = TakeStatus {
            take_id: format!("take_{:032x}", rand::random::<u128>()),
            revision,
            track: track.unwrap(),
            start,
            end,
            beat,
            sample_rate: rate,
            frames: 0,
            count_in_beats,
            count_in_remaining: count_in_beats,
            waiting: count_in_beats > 0 || next < first,
            ready: false,
        };
        let xruns = stream.xruns;
        let timeout = Duration::from_secs(5)
            + Duration::from_secs_f64(
                stream
                    .requested_frames
                    .or(stream.callback_frames)
                    .unwrap_or(0) as f64
                    / rate as f64,
            );
        let writer = open(self, rate, limit - first).map_err(io_error)?;
        self.take = Some(Take {
            writer,
            count_in,
            elapsed: 0,
            status: status.clone(),
            next,
            first,
            limit,
            xruns,
            progress: Instant::now(),
            timeout,
        });
        self.state.devices.recording_error = None;
        self.state.devices.recording = Some(status.clone());
        Ok(json!(status))
    }

    fn save_take(&mut self, take: Take) -> Outcome<Value> {
        let s = take.status;
        if s.frames == 0 {
            return Err(invalid(
                "No frames inside the recording range. Take discarded.",
            ));
        }
        self.check(s.revision)?;
        self.verify_source()?;
        let project = self.project()?;
        let duration = s.frames as f64 / s.sample_rate as f64;
        // Absolute frame rounding can put the last frame slightly beyond
        // punch-out. Preserve its source and trim only the placement.
        let length = duration.min(project.seconds_at(s.end) - project.seconds_at(s.start));
        let path = format!("{}.wav", s.take_id);
        let edits = vec![
            json!({"op":"edit_media","action":"add","id":s.take_id,"path":path,
                "frames":s.frames,"sample_rate":s.sample_rate}),
            json!({"op":"edit_clip","action":"add","track":s.track,"start":s.start,
                "media_id":s.take_id,"duration_seconds":length}),
        ];
        self.transaction(s.revision, edits.clone(), true)?;
        let temp = take.writer.finish(s.frames).map_err(io_error)?;
        let destination = self.path.with_file_name(&path);
        temp.persist_noclobber(&destination)
            .map_err(|e| io_error(e.error))?;
        // Never delete a published file. A racing edit or failed project
        // replacement leaves a recoverable source, with no partial edit.
        let mut result = self
            .transaction_with_publication(
                s.revision,
                edits,
                false,
                Some(super::transaction::Publication::Recording(&s.take_id)),
            )
            .map_err(|(code, message)| {
                (
                    code,
                    format!("{message} Recover {path} from the project directory."),
                )
            })?;
        result["media_id"] = json!(s.take_id);
        result["resource_id"] = json!(format!("media:{}", s.take_id));
        result["sample_rate"] = json!(s.sample_rate);
        result["path"] = json!(path);
        result["frames"] = json!(s.frames);
        Ok(result)
    }
}
