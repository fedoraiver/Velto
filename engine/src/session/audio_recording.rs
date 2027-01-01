//! One socket owns the armed input and one uncommitted take. The input frame
//! clock reaches the requested beat after count-in and ignores output seeks.
#[path = "audio_recording/cleanup.rs"]
mod cleanup;
#[cfg(test)]
#[path = "audio_recording/package_tests.rs"]
mod package_tests;
#[cfg(test)]
#[path = "audio_recording/tests.rs"]
mod tests;
#[path = "audio_recording/writer.rs"]
mod writer;

use super::{
    Outcome, Session, Value, conflict, count_in::CountIn, invalid, io_error, json,
    transaction::Publication,
};
use crate::{
    audio::capture::CaptureTiming,
    audio::wav::{FreezeOutput, FreezeTarget},
    media::access,
    model::{
        Project,
        devices::{AudioRecording, Punch, TakeAction, TakeStatus},
        media::Source,
    },
};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Seek},
    path::Path,
    time::{Duration, Instant},
};
use tempfile::NamedTempFile;

// Keep scheduling and project publication independent of sample storage.
trait Writer {
    fn timing(&mut self) -> CaptureTiming {
        CaptureTiming::default()
    }
    // Only a contiguous prefix can be returned, even after an overflow.
    fn pending(&self) -> usize;
    fn dropped(&self) -> u64;
    fn consume(&mut self, skip: usize, keep: usize) -> io::Result<()>;
    fn checkpoint(&mut self, _frames: u64, _ready: bool) -> io::Result<()> {
        Ok(())
    }
    fn discard(self: Box<Self>) -> io::Result<()>;
    fn finish(self: Box<Self>, frames: u64) -> io::Result<Finished>;
}

#[derive(Debug)]
struct Finished {
    temp: NamedTempFile,
    hash: String,
}

struct Window<'a> {
    take_id: &'a str,
    skip: u64,
    keep: u64,
}

// The handle originates in the authorized start request. No recovery
// operation accepts a path from a client, project, or directory listing.
fn retain(temp: &mut NamedTempFile) -> io::Result<String> {
    temp.disable_cleanup(true);
    access::check_published(temp.as_file(), temp.path())
        .map_err(|e| io::Error::other(format!("Unverified recording location. {e}")))?;
    Ok(temp
        .path()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned())
}

// A publication conflict can arrive long after finalization. Recheck the
// open file and its name before recommending any manual recovery.
fn verify_recovery(mut file: &File, path: &Path, expected: &str) -> io::Result<()> {
    access::check_published(file, path)?;
    let len = file.metadata()?.len();
    if len > access::MAX_BYTES {
        return Err(io::Error::other(
            "Recording exceeds the package media size limit.",
        ));
    }
    file.rewind()?;
    let mut hash = Sha256::new();
    if io::copy(&mut file.take(len + 1), &mut hash)? != len
        || format!("{:x}", hash.finalize()) != expected
        || file.metadata()?.len() != len
    {
        return Err(io::Error::other("Recording contents changed."));
    }
    access::check_published(file, path)
}

fn publication_error(
    (code, message): (&'static str, String),
    file: &File,
    path: &Path,
    hash: &str,
) -> (&'static str, String) {
    let name = path.file_name().unwrap().to_string_lossy();
    let note = match verify_recovery(file, path, hash) {
        Ok(()) => format!("Recover '{name}' next to the project package."),
        Err(error) => format!("Unverified recording '{name}'. {error}"),
    };
    (code, format!("{message} {note}"))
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
    fn timing(&mut self) -> Value {
        let observed = self.writer.timing();
        let rate = i128::from(self.status.sample_rate);
        // Compare the *whole* span once. Positive means the driver clock
        // advanced farther than the nominal duration of these input frames.
        // Callback scheduling jitter can affect the delta. Neither this nor
        // the one-way timestamp difference calibrates the round trip.
        let delta = observed.span.and_then(|(frames, ns)| {
            let nominal = (i128::from(frames) * 1_000_000_000 + rate / 2) / rate;
            i64::try_from(i128::from(ns) - nominal).ok()
        });
        json!({
            "clock":"input_frames",
            "input_timestamp_latency_ns":observed.latency_ns,
            "capture_span_frames":observed.span.map(|(frames, _)| frames),
            "capture_delta_ns":delta,
            "calibrated_round_trip_ns":null,
            "applied_offset_frames":0
        })
    }

    fn consume_snapshot(&mut self, xruns: &impl Fn() -> u64) -> Result<(u64, u64), String> {
        let available = self.writer.pending() as u64;
        // Driver overruns do not identify a frame boundary. Sample their
        // counter after the queue snapshot and reject that entire batch.
        // Read live first. A cutoff published between the two reads wins,
        // so an overrun after punch-out cannot invalidate a complete batch.
        let live = xruns();
        let end = self.writer.timing().end_xruns.unwrap_or(live);
        let overruns = end.wrapping_sub(self.xruns);
        if overruns != 0 {
            return Err(format!("Input interrupted by {overruns} driver overruns."));
        }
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
        }
        self.status.frames = self.next.saturating_sub(self.first);
        self.status.count_in_remaining = self.count_in.remaining(self.elapsed);
        self.status.waiting = self.status.count_in_remaining > 0 || self.next < self.first;
        self.status.ready = self.next == self.limit;
        Ok((lead, count))
    }

    fn advance(&mut self, project: &Project, xruns: impl Fn() -> u64) -> Result<(), String> {
        if self.status.ready {
            return Ok(());
        }
        let (lead, count) = self.consume_snapshot(&xruns)?;
        let dropped = self.writer.dropped();
        if dropped != 0 {
            // The recording producer stops at the first gap. One final
            // snapshot covers the prefix queued during the first write.
            // Reject it too if the driver reported an unlocated overrun.
            self.consume_snapshot(&xruns)?;
            return Err(format!("Input interrupted by {dropped} dropped frames."));
        }
        if lead + count == 0 && self.progress.elapsed() > self.timeout {
            return Err("The input stream stopped delivering frames.".into());
        }
        self.writer
            .checkpoint(self.status.frames, self.status.ready)
            .map_err(|e| format!("Cannot checkpoint the take: {e}"))?;
        // The inverse map cannot recover a fractional beat from a rounded
        // frame. Keep the exact anchors until the input clock advances.
        if count != 0 {
            self.status.beat = if self.status.ready {
                self.status.end
            } else if self.next == self.first {
                self.status.start
            } else {
                project.beat_at_frame(self.next, self.status.sample_rate as f64)
            };
        }
        Ok(())
    }
}

impl Session {
    pub(crate) fn allow_audio_recording(&mut self, allowed: bool) {
        if !allowed {
            if self.state.devices.recording_allowed
                && self.state.devices.monitoring
                && let Some(audio) = &self.audio
            {
                audio.realtime_export.invalidate();
            }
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
        if let Some(take) = self.take.take() {
            self.unsubscribe_take();
            self.state.devices.recording = None;
            self.state.devices.recording_error = Some(match take.writer.discard() {
                Ok(()) => reason.into(),
                Err(error) => {
                    format!("{reason} Could not clean up the discarded recording. {error}")
                }
            });
        }
    }

    // Device failure can precede the regular control poll. Drain one last
    // bounded snapshot before disarming, without attempting a project edit.
    pub(super) fn interrupt_take(&mut self, reason: &str) {
        self.poll_take();
        self.recover_take(reason);
    }

    fn recover_take(&mut self, reason: &str) {
        let Some(take) = self.take.take() else { return };
        self.unsubscribe_take();
        self.state.devices.recording = None;
        let frames = take.status.frames;
        let message = if frames == 0 {
            match take.writer.discard() {
                Ok(()) => format!("{reason} No complete frames to recover."),
                Err(error) => format!("{reason} Could not clean up the empty recording. {error}"),
            }
        } else {
            match take
                .writer
                .finish(frames)
                .and_then(|mut file| retain(&mut file.temp))
            {
                Ok(name) => format!(
                    "{reason} Recover {frames} frames from '{name}' next to the project package."
                ),
                Err(e) => format!("{reason} Cannot finalize the interrupted take: {e}"),
            }
        };
        self.state.devices.recording_error = Some(message);
    }

    pub(super) fn poll_take(&mut self) {
        let Some(take) = &mut self.take else { return };
        if take.status.ready {
            return;
        }
        let Some(project) = &self.doc.project else {
            self.abort_take("Recording project disappeared.");
            return;
        };
        let Some(input) = &self.state.devices.input else {
            self.recover_take("Recording input disappeared.");
            return;
        };
        let capture = self.capture.as_ref();
        if let Err(error) = take.advance(project, || capture.map_or(input.xruns, |c| c.xruns())) {
            self.recover_take(&error);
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
        open: impl FnOnce(&mut Self, u32, Window<'_>) -> io::Result<(Box<dyn Writer>, u64)>,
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
            let timing = self.take.as_mut().map(Take::timing);
            return Ok(
                json!({"take":devices.recording,"timing":timing,"error":devices.recording_error,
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
                if let Err(error) = take.writer.discard() {
                    self.state.devices.recording_error = Some(format!(
                        "Recording cancelled. Could not clean up the discarded recording. {error}"
                    ));
                }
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
        #[cfg(not(test))]
        if self.workspace.is_none() {
            return Err(invalid("Open a project package before recording."));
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
            count_in_remaining: count_in.remaining(0),
            waiting: count_in.duration() > 0 || next < first,
            ready: false,
        };
        let timeout = Duration::from_secs(5)
            + Duration::from_secs_f64(
                stream
                    .requested_frames
                    .or(stream.callback_frames)
                    .unwrap_or(0) as f64
                    / rate as f64,
            );
        let window = Window {
            take_id: &status.take_id,
            skip: count_in.duration() + (first - next),
            keep: limit - first,
        };
        let (writer, xruns) = open(self, rate, window).map_err(io_error)?;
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

    fn take_edits(&self, s: &TakeStatus, path: &str) -> Outcome<Vec<Value>> {
        self.check(s.revision)?;
        self.verify_source()?;
        let project = self.project()?;
        let duration = s.frames as f64 / s.sample_rate as f64;
        // Absolute frame rounding can put the last frame slightly beyond
        // punch-out. Preserve its source and trim only the placement.
        let length = duration.min(project.seconds_at(s.end) - project.seconds_at(s.start));
        Ok(vec![
            json!({"op":"edit_media","action":"add","id":s.take_id,"path":path,
                "frames":s.frames,"sample_rate":s.sample_rate}),
            json!({"op":"edit_clip","action":"add","track":s.track,"start":s.start,
                "media_id":s.take_id,"duration_seconds":length}),
        ])
    }

    fn embed_take(&mut self, s: &TakeStatus, path: &str, take: &mut Finished) -> Outcome<Value> {
        let file = take.temp.as_file_mut();
        let edits = self.take_edits(s, path)?;
        let size = file.metadata().map_err(io_error)?.len();
        self.workspace
            .as_ref()
            .ok_or_else(conflict)?
            .check_freeze(path, size)
            .map_err(|reason| ("conflict", reason))?;
        self.transaction_with_publication(
            s.revision,
            edits.clone(),
            true,
            Some(Publication::Embedded {
                media_id: &s.take_id,
                recording: true,
                output: None,
            }),
        )?;

        // Read the finalized handle, never a path supplied by a client. The
        // package check bounds the allocation, even for a very long take.
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size as usize)
            .map_err(|e| io_error(io::Error::other(e)))?;
        file.rewind().map_err(io_error)?;
        file.by_ref()
            .take(size)
            .read_to_end(&mut bytes)
            .map_err(io_error)?;
        if bytes.len() as u64 != size || file.metadata().map_err(io_error)?.len() != size {
            return Err(conflict());
        }
        let source = Source {
            id: s.take_id.clone(),
            path: path.into(),
            duration_seconds: Some(s.frames as f64 / f64::from(s.sample_rate)),
            frames: Some(s.frames),
            sample_rate: Some(s.sample_rate),
            line: 0,
        };
        let hash = format!("{:x}", Sha256::digest(&bytes));
        // Preview and package checks can take time. Bind publication to the
        // verified bytes even if an in-place edit preserved the file length.
        if hash != take.hash {
            return Err(conflict());
        }
        let loaded = self
            .media
            .decode_embedded(source.clone(), &bytes, hash)
            .map_err(invalid)?;
        if !loaded.matches(&source) {
            return Err(invalid("The prepared recording does not match the take."));
        }
        let output = FreezeOutput {
            target: FreezeTarget::Package(bytes),
            loaded,
        };
        self.transaction_with_publication(
            s.revision,
            edits,
            false,
            Some(Publication::Embedded {
                media_id: &s.take_id,
                recording: true,
                output: Some(&output),
            }),
        )
    }

    fn save_package_take(
        &mut self,
        s: &TakeStatus,
        path: &str,
        mut take: Finished,
    ) -> Outcome<Value> {
        let name = retain(&mut take.temp).map_err(io_error)?;
        let result = self.embed_take(s, path, &mut take).map_err(|error| {
            publication_error(error, take.temp.as_file(), take.temp.path(), &take.hash)
        })?;
        // A committed package stays successful even if the recovery file was
        // replaced or could not be removed. Never unlink a replacement.
        if let Err(error) = cleanup::remove(take.temp) {
            self.state.devices.recording_error = Some(format!(
                "Recording saved. Could not clean up '{name}' next to the project package. {error}"
            ));
        }
        Ok(result)
    }

    fn save_take(&mut self, mut take: Take) -> Outcome<Value> {
        let timing = take.timing();
        let s = take.status;
        if s.frames == 0 {
            take.writer.discard().map_err(io_error)?;
            return Err(invalid(
                "No frames inside the recording range. Take discarded.",
            ));
        }
        let mut path = format!("{}.wav", s.take_id);
        let mut result = if self.workspace.is_some() {
            path = format!("Media/{path}");
            let finished = take.writer.finish(s.frames).map_err(io_error)?;
            self.save_package_take(&s, &path, finished)?
        } else {
            let edits = self.take_edits(&s, &path)?;
            self.transaction(s.revision, edits.clone(), true)?;
            let Finished { temp, hash } = take.writer.finish(s.frames).map_err(io_error)?;
            let destination = self.path.with_file_name(&path);
            let file = temp
                .persist_noclobber(&destination)
                .map_err(|e| io_error(e.error))?;
            // Never delete a published file. A racing edit or failed project
            // replacement leaves a recoverable source, with no partial edit.
            self.transaction_with_publication(
                s.revision,
                edits,
                false,
                Some(Publication::Recording(&s.take_id)),
            )
            .map_err(|error| publication_error(error, &file, &destination, &hash))?
        };
        result["media_id"] = json!(s.take_id);
        result["resource_id"] = json!(format!("media:{}", s.take_id));
        result["sample_rate"] = json!(s.sample_rate);
        result["path"] = json!(path);
        result["frames"] = json!(s.frames);
        result["timing"] = timing;
        Ok(result)
    }
}
