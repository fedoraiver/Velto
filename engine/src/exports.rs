//! A session owns one bounded queue. Only the worker parses the frozen source
//! again, so queued stems share text instead of retaining expanded note lists.
use super::{Outcome, Session, Value, invalid, io_error, json};
use crate::{
    api::{Command, ExportBatch, ExportOutput},
    audio::ara,
    audio::codecs,
    audio::media::Snapshot,
    audio::wav::{self, Progress},
    background::{Ticket, Work},
    model::{
        Consolidation, ExportFormat, ExportJob, ExportState::*, ExportStatus,
        MAX_EXPORT_JOBS as LIMIT, default_export_bit_depth,
    },
    plugins::host::offline::{self, Frozen},
};
use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashMap, HashSet, hash_map::Entry},
    path::Path,
    sync::{Arc, atomic::Ordering},
    thread::{Builder, JoinHandle},
};

#[path = "exports/consolidate.rs"]
mod consolidate;
#[path = "exports/realtime.rs"]
mod realtime;
#[cfg(test)]
#[path = "exports/tests.rs"]
mod tests;

enum Rendered {
    Offline(Option<wav::FreezeOutput>),
    Realtime(crate::audio::realtime_export::Publication),
}

struct Worker {
    id: u64,
    progress: Arc<Progress>,
    handle: JoinHandle<Result<Rendered, String>>,
    realtime: Option<realtime::Control>,
}

pub(super) struct Queue {
    next: u64,
    snapshots: HashMap<u64, Arc<str>>,
    media: HashMap<u64, Arc<Snapshot>>,
    hosted: HashMap<u64, Arc<Frozen>>,
    ara: HashMap<u64, ara::Frozen>,
    realtime: HashMap<u64, Option<realtime::Reservation>>,
    waiting: Option<Ticket>,
    active: Option<Worker>,
    render: fn(&str, &ExportJob, &Progress, &Snapshot) -> wav::Output,
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            next: 0,
            snapshots: HashMap::new(),
            media: HashMap::new(),
            hosted: HashMap::new(),
            ara: HashMap::new(),
            realtime: HashMap::new(),
            waiting: None,
            active: None,
            render: wav::write_file,
        }
    }
}

impl Queue {
    pub(super) fn needs_hosts(&self, id: u64) -> bool {
        self.hosted.contains_key(&id) || self.ara.contains_key(&id)
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        if let Some(worker) = &self.active {
            worker.progress.cancel();
        }
    }
}

fn destination(project: &str, path: &str, format: ExportFormat) -> Outcome<String> {
    if !format.matches_path(Path::new(path)) {
        return Err(invalid(match format {
            ExportFormat::Wav => "WAV exports require a .wav destination.",
            ExportFormat::Aiff => "AIFF exports require an .aiff or .aif destination.",
            ExportFormat::Mp3 => "MP3 exports require a .mp3 destination.",
            ExportFormat::Flac => "FLAC exports require a .flac destination.",
            ExportFormat::OggVorbis => "Ogg Vorbis exports require an .ogg destination.",
            ExportFormat::Aac => "AAC exports require an .aac destination.",
        }));
    }
    let path = Path::new(project).with_file_name(path);
    crate::package_workspace::check_destination(&path).map_err(invalid)?;
    if path.as_os_str().len() > 4096 || path.to_string_lossy().contains('\0') {
        return Err(invalid("Expected a valid export destination."));
    }
    Ok(path.to_string_lossy().into_owned())
}

fn path_key(path: &str) -> String {
    let normalized: std::path::PathBuf = Path::new(path).components().collect();
    let path = normalized.to_string_lossy();
    if cfg!(windows) {
        path.replace('/', "\\").to_lowercase()
    } else {
        path.into_owned()
    }
}

fn summary(job: &ExportJob) -> ExportStatus {
    ExportStatus {
        path: job.path.clone(),
        written: job.written,
        frames: job.frames,
        done: job.state.finished(),
        error: if job.state == Cancelled {
            Some("Export cancelled.".into())
        } else {
            job.error.clone()
        },
    }
}

impl ExportBatch {
    fn output_frames(&self, input: u64, rate: u32) -> Outcome<u64> {
        if self.tail_frames > 30 * rate {
            return Err(invalid("Export tails cannot exceed 30 seconds."));
        }
        let frames = input
            .checked_add(u64::from(self.tail_frames))
            .ok_or_else(|| invalid("Export frame count overflow."))?;
        if let Some(settings) = self.loudness {
            settings.validate_for_frames(frames).map_err(invalid)?;
        }
        Ok(frames)
    }
}

impl Session {
    pub(super) fn export_wav(&mut self, path: String) -> Outcome<Value> {
        let target = destination(
            &self.output_base().to_string_lossy(),
            &path,
            ExportFormat::Wav,
        )?;
        if Path::new(&target).try_exists().map_err(io_error)? {
            return Err(invalid(
                "The destination already exists. Choose a new file.",
            ));
        }
        self.queue_exports(ExportBatch {
            revision: self.doc.revision,
            realtime: false,
            realtime_input: None,
            request_plugin_hosts: false,
            tail_frames: 0,
            loudness: None,
            outputs: vec![ExportOutput {
                path,
                source: None,
                through_master: None,
            }],
            start: None,
            end: None,
            sample_rate: None,
            format: ExportFormat::Wav,
            bit_depth: default_export_bit_depth(),
            priority: None,
        })
    }

    pub(super) fn queue_exports(&mut self, batch: ExportBatch) -> Outcome<Value> {
        self.enqueue(batch, None)
    }

    fn enqueue(
        &mut self,
        mut batch: ExportBatch,
        mut consolidation: Option<Consolidation>,
    ) -> Outcome<Value> {
        self.check(batch.revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let p = self.project()?;
        let start = batch.start.unwrap_or(0.);
        let end = batch.end.unwrap_or_else(|| p.beats());
        let rate = batch.sample_rate.unwrap_or_else(|| {
            if batch.realtime {
                self.audio
                    .as_ref()
                    .map_or(48000, |audio| audio.sample_rate())
            } else {
                48000
            }
        });
        let reservation = if batch.realtime {
            if consolidation.is_some() {
                return Err(invalid("Realtime export supports mixes and stems only."));
            }
            Some(self.reserve_export(
                rate,
                batch.realtime_input.as_deref(),
                batch.request_plugin_hosts,
            )?)
        } else {
            if batch.realtime_input.is_some() {
                return Err(invalid("A monitored input requires realtime export."));
            }
            None
        };
        let (first_frame, frames) = wav::frame_range(p, start, end, rate).map_err(invalid)?;
        // The tail drains the graph after the input schedule has ended.
        let input = first_frame..first_frame + frames;
        let frames = batch.output_frames(frames, rate)?;
        let layout =
            codecs::validate(batch.format, batch.bit_depth, rate, frames).map_err(invalid)?;
        let package_size = || {
            layout
                .as_ref()
                .map(|spec| spec.file_bytes())
                .ok_or_else(|| invalid("Consolidation requires an uncompressed file."))
        };
        let mut isolated;
        let p = if let Some(selection) = &consolidation {
            if batch.loudness.is_some() {
                return Err(invalid(
                    "Loudness processing is limited to mix and stem exports.",
                ));
            }
            if package_size()? > crate::media::access::MAX_BYTES {
                return Err(invalid(
                    "Consolidated WAV exceeds the 256 MiB media preparation limit.",
                ));
            }
            isolated = p.clone();
            crate::media::isolate_selection(&mut isolated, selection, start, end, rate)
                .map_err(invalid)?;
            if selection.freeze_track.is_none()
                && ara::selection_requires_host(&isolated, &selection.clips)
            {
                // A replacement edits the project and needs the same local
                // plugin permission as a separately requested hosted export.
                batch.request_plugin_hosts = true;
                let command = Command::QueueExports(batch);
                self.check_realtime_command(&command)?;
                if self.managed.is_some() {
                    let connection = self.connection.ok_or_else(|| {
                        ("denied", "ARA requires an authorized connection.".into())
                    })?;
                    self.check_participant(connection, &command)?;
                }
                let Command::QueueExports(checked) = command else {
                    unreachable!()
                };
                batch = checked;
            }
            &isolated
        } else {
            p
        };
        let mut paths: HashSet<_> = self
            .state
            .exports
            .iter()
            .filter(|j| !j.state.finished())
            .map(|j| path_key(&j.path))
            .collect();
        if batch.outputs.is_empty() || batch.outputs.len() + paths.len() > LIMIT {
            return Err(invalid(
                "Supply at least one output and keep at most 128 exports pending.",
            ));
        }

        // Reject malformed batches before consuming IDs or evicting history.
        // Filesystem failures belong to individual attempts.
        let mut jobs = Vec::with_capacity(batch.outputs.len());
        let mut media = Vec::with_capacity(batch.outputs.len());
        // Every output in this request shares the input range and rate.
        // A later request at this revision can already have different loads.
        let mut routes = HashMap::new();
        let mut required = BTreeSet::new();
        let mut hosted = Vec::new();
        let mut ara_jobs = Vec::new();
        let mut ara_uid = None;
        for mut output in batch.outputs {
            if let Some(selection) = &consolidation {
                output.source = Some(
                    selection
                        .freeze_track
                        .clone()
                        .unwrap_or_else(|| p.tracks[0].id.clone()),
                );
                if let Some(workspace) = &self.workspace {
                    workspace
                        .check_freeze(&selection.media_path, package_size()?)
                        .map_err(|e| ("conflict", e))?;
                } else if selection.freeze_track.is_some() {
                    return Err(invalid("Freezing a track requires an open package."));
                }
            }
            let path = if consolidation
                .as_ref()
                .is_some_and(|c| c.freeze_track.is_some())
            {
                output.path
            } else {
                destination(
                    &self.output_base().to_string_lossy(),
                    &output.path,
                    batch.format,
                )?
            };
            if !paths.insert(path_key(&path)) {
                return Err(invalid("Each pending export needs a distinct path."));
            }
            let selected = output
                .source
                .as_ref()
                .map(|id| {
                    p.tracks
                        .iter()
                        .position(|t| t.id == *id)
                        .ok_or_else(|| invalid(format!("Unknown export source '{id}'.")))
                })
                .transpose()?;
            let through_master = output.through_master.unwrap_or(output.source.is_none());
            if !through_master && output.source.is_none() {
                return Err(invalid("The full mix must include the master."));
            }
            let id = self.export.next + jobs.len() as u64 + 1;
            let (frozen, needs_hosts, clip) = match routes.entry((selected, through_master)) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let mut route = p.routing().map_err(|(_, e)| invalid(e))?;
                    if let Some(target) = selected {
                        route.isolate(&p.tracks, target, through_master);
                    }
                    if let Some(id) = &batch.realtime_input
                        && !p
                            .tracks
                            .iter()
                            .enumerate()
                            .any(|(i, track)| &track.id == id && route.sources[i])
                    {
                        return Err(invalid(
                            "Every output must include the monitored input track.",
                        ));
                    }
                    let snapshot = if p.media.is_empty() {
                        Snapshot::default()
                    } else {
                        self.media
                            .freeze(p, &route, f64::from(rate), input.clone())
                            .map_err(invalid)?
                    };
                    let instances = if consolidation
                        .as_ref()
                        .is_none_or(|selection| selection.freeze_track.is_some())
                    {
                        offline::required(p, &route).map_err(invalid)?
                    } else {
                        Vec::new()
                    };
                    let needs_hosts = !instances.is_empty();
                    required.extend(instances);
                    let clip =
                        ara::required(p, &route, rate.into(), input.clone()).map_err(invalid)?;
                    if batch.realtime {
                        realtime::check_route(clip.is_some())?;
                    }
                    entry.insert((Arc::new(snapshot), needs_hosts, clip))
                }
            };
            if *needs_hosts {
                hosted.push(id);
            }
            if let Some(uid) = *clip {
                if ara_uid.replace(uid).is_some_and(|other| other != uid) {
                    return Err(invalid("Use one enabled ARA clip per export batch."));
                }
                ara_jobs.push(id);
            }
            media.push((id, Arc::clone(frozen)));
            jobs.push(ExportJob {
                id,
                attempt: 1,
                state: Queued,
                priority: batch.priority.unwrap_or(0),
                project: self.output_base().to_string_lossy().into_owned(),
                revision: batch.revision,
                realtime: batch.realtime,
                realtime_input: batch.realtime_input.clone(),
                source: output.source,
                through_master,
                master_gain: self.state.master_gain,
                start,
                end,
                sample_rate: rate,
                format: batch.format,
                bit_depth: batch.bit_depth,
                first_frame,
                tail_frames: batch.tail_frames,
                loudness: batch.loudness,
                frames,
                written: 0,
                path,
                error: None,
                consolidation: consolidation.take(),
            });
        }

        if !required.is_empty() || ara_uid.is_some() {
            if !batch.request_plugin_hosts {
                if jobs[0]
                    .consolidation
                    .as_ref()
                    .is_some_and(|c| c.freeze_track.is_some())
                {
                    return Err((
                        "denied",
                        "Freezing with plug-ins requires request_plugin_hosts and separate local approval.".into(),
                    ));
                }
                return Err((
                    "denied",
                    "Export requires plugin processing. Use queue_exports with request_plugin_hosts or explicitly bypass the devices.".into(),
                ));
            }
            self.verify_source()?;
        }
        let ara = if let Some(uid) = ara_uid {
            let frozen = self
                .freeze_ara(rate)?
                .ok_or_else(|| invalid("Open and save the ARA clip before exporting."))?;
            Some(frozen.pin(p, uid, rate, batch.revision).map_err(invalid)?)
        } else {
            None
        };
        let inserts = if required.is_empty() {
            None
        } else {
            Some(Arc::new(
                Frozen::capture(
                    p,
                    required,
                    &self.plugins.index,
                    &self.discovery,
                    &self.path,
                    self.settings.language(),
                )
                .map_err(invalid)?,
            ))
        };
        // Keep the pinned resources private until the replacement has passed
        // the same transaction preview as a built-in instrument freeze.
        if jobs[0].consolidation.is_some() {
            if self.workspace.is_some() {
                self.media
                    .check_capacity(frames as usize)
                    .map_err(invalid)?;
            }
            self.preview_consolidation(&jobs[0])?;
        }
        if let Some(frozen) = inserts {
            for id in hosted {
                self.export.hosted.insert(id, frozen.clone());
            }
        }
        if let Some(frozen) = ara {
            for id in ara_jobs {
                self.export.ara.insert(id, frozen.clone());
            }
        }
        let ids: Vec<_> = jobs.iter().map(|j| j.id).collect();
        if let Some(reservation) = reservation {
            for &id in &ids {
                self.export.realtime.insert(id, Some(reservation.clone()));
            }
        }
        self.export.next += ids.len() as u64;
        self.export.media.extend(media);
        let mut evict = (self.state.exports.len() + jobs.len()).saturating_sub(LIMIT);
        self.state.exports.retain(|j| {
            if evict > 0 && j.state.finished() {
                evict -= 1;
                false
            } else {
                true
            }
        });
        self.export
            .snapshots
            .entry(batch.revision)
            .or_insert_with(|| Arc::from(self.doc.source.as_str()));
        for job in &jobs {
            self.automation.export_event(job);
        }
        self.state.exports.extend(jobs);
        self.release_snapshots();
        self.start_next_export();
        Ok(json!({"revision":batch.revision,"jobs":ids,"status":self.state}))
    }

    fn release_snapshots(&mut self) {
        let mut jobs = HashSet::with_capacity(self.export.media.len());
        let mut revisions = HashSet::with_capacity(self.export.snapshots.len());
        for job in &self.state.exports {
            if job.realtime
                && job.state.finished()
                && let Some(reservation) = self.export.realtime.get_mut(&job.id)
            {
                *reservation = None;
            }
            if retains_snapshot(job) {
                jobs.insert(job.id);
                revisions.insert(job.revision);
            }
        }
        self.export.media.retain(|id, _| jobs.contains(id));
        self.export.hosted.retain(|id, _| jobs.contains(id));
        self.export.ara.retain(|id, _| jobs.contains(id));
        self.export.realtime.retain(|id, _| jobs.contains(id));
        self.export
            .snapshots
            .retain(|revision, _| revisions.contains(revision));
    }

    pub(super) fn cancel_export(&mut self, id: u64) -> Outcome<Value> {
        let job = self
            .state
            .exports
            .iter_mut()
            .find(|j| j.id == id)
            .ok_or_else(|| invalid("Unknown export job."))?;
        match job.state {
            Queued => {
                job.state = Cancelled;
                self.automation.export_event(job);
            }
            Running => {
                let active = self.export.active.as_ref().unwrap();
                if !active.progress.cancel() {
                    return Err(invalid("The export is already being published."));
                }
                job.state = Cancelling;
            }
            _ => return Err(invalid("Only queued or running exports can be cancelled.")),
        }
        let result = json!({"job":job});
        if self.export.waiting.is_some() {
            // The pending summary must follow the new head, or report the
            // cancellation if this was the last output waiting for capacity.
            self.state.export = Some(summary(job));
            self.start_next_export();
        }
        self.release_snapshots();
        Ok(result)
    }

    pub(super) fn retry_export(
        &mut self,
        id: u64,
        path: Option<String>,
        priority: Option<i8>,
    ) -> Outcome<Value> {
        let jobs = &self.state.exports;
        let index = jobs
            .iter()
            .position(|j| j.id == id)
            .ok_or_else(|| invalid("Unknown export job."))?;
        let job = &jobs[index];
        if job.consolidation.is_some() {
            return Err(invalid(
                "Submit a new consolidation or freeze against the current revision.",
            ));
        }
        if !matches!(job.state, Cancelled | Failed) {
            return Err(invalid("Only a failed or cancelled export can be retried."));
        }
        let reservation = if job.realtime {
            self.check(job.revision)?;
            realtime::check_route(self.export.ara.contains_key(&id))?;
            self.check_export_source(job).map_err(invalid)?;
            Some(self.reserve_export(
                job.sample_rate,
                job.realtime_input.as_deref(),
                self.export.needs_hosts(id),
            )?)
        } else {
            None
        };
        let path = match path {
            Some(path) => destination(&job.project, &path, job.format)?,
            None => job.path.clone(),
        };
        let key = path_key(&path);
        if jobs
            .iter()
            .any(|j| !j.state.finished() && key == path_key(&j.path))
        {
            return Err(invalid("Another pending export uses this path."));
        }
        if Path::new(&path).try_exists().map_err(io_error)? {
            return Err(invalid(
                "The destination already exists. Choose a new file.",
            ));
        }
        if let Some(reservation) = reservation {
            self.export.realtime.insert(id, Some(reservation));
        }
        let jobs = &mut self.state.exports;
        let mut job = jobs.remove(index);
        job.attempt += 1;
        job.state = Queued;
        job.written = 0;
        job.error = None;
        job.priority = priority.unwrap_or(job.priority);
        job.path = path;
        self.automation.export_event(&job);
        jobs.push(job);
        self.start_next_export();
        Ok(json!({"job":self.state.exports.last()}))
    }

    fn start_next_export(&mut self) {
        if self.export.active.is_some() {
            return;
        }
        let Some(job) = self
            .state
            .exports
            .iter_mut()
            .filter(|j| j.state == Queued)
            .min_by_key(|j| Reverse(j.priority))
        else {
            self.export.waiting = None;
            return;
        };
        // Reserve a turn for the queue, not a specific output. Later batches
        // and retries still participate in the original stable priority order.
        let Some(permit) = self
            .background
            .try_start(Work::Export, &mut self.export.waiting)
        else {
            self.state.export = Some(summary(job));
            return;
        };
        let source = self.export.snapshots[&job.revision].clone();
        let media = self.export.media[&job.id].clone();
        let mut progress = Progress::default();
        progress.package_freeze = job
            .consolidation
            .as_ref()
            .is_some_and(|c| c.freeze_track.is_some());
        let progress = Arc::new(progress);
        let control = progress.clone();
        let render = self.export.render;
        let frozen = self.export.hosted.get(&job.id).cloned();
        let ara = self.export.ara.get(&job.id).cloned();
        let (attempt, realtime) = realtime::channel(self.export.realtime.get(&job.id));
        job.state = Running;
        let plan = job.clone();
        match Builder::new()
            .name("velto-export".into())
            .spawn(permit.guard(move || {
                if plan.realtime {
                    return attempt
                        .ok_or("Missing realtime export reservation.")?
                        .write(&source, &plan, &control, &media, frozen.as_deref())
                        .map(Rendered::Realtime);
                }
                if frozen.is_some() || ara.is_some() {
                    wav::write_hosted(
                        &source,
                        &plan,
                        &control,
                        &media,
                        frozen.as_deref(),
                        ara.as_ref(),
                    )
                } else {
                    render(&source, &plan, &control, &media)
                }
                .map(Rendered::Offline)
            })) {
            Ok(handle) => {
                self.export.active = Some(Worker {
                    id: job.id,
                    handle,
                    progress,
                    realtime,
                })
            }
            Err(e) => {
                job.state = Failed;
                job.error = Some(e.to_string());
                self.automation.export_event(job);
            }
        }
        self.state.export = Some(summary(job));
        if job.state == Failed {
            self.release_snapshots();
        }
    }

    pub(super) fn poll_exports(&mut self) {
        self.poll_realtime_export();
        if self.export.waiting.as_ref().is_some_and(|t| !t.ready()) {
            return;
        }
        if let Some(worker) = &self.export.active {
            let index = self
                .state
                .exports
                .iter()
                .position(|j| j.id == worker.id)
                .unwrap();
            let job = &mut self.state.exports[index];
            job.written = worker.progress.written.load(Ordering::Relaxed);
            if !worker.handle.is_finished() {
                self.state.export.as_mut().unwrap().written = job.written;
                return;
            }
            let worker = self.export.active.take().unwrap();
            let result = worker
                .handle
                .join()
                .unwrap_or_else(|_| Err("The export worker stopped unexpectedly.".into()))
                .and_then(|rendered| match rendered {
                    Rendered::Offline(output) => Ok(output),
                    Rendered::Realtime(publication) => {
                        let control = worker.realtime.ok_or("Missing realtime export control.")?;
                        self.publish_realtime_export(
                            &self.state.exports[index],
                            control,
                            &worker.progress,
                            publication,
                        )?;
                        Ok(None)
                    }
                });
            let job = &mut self.state.exports[index];
            let mut publication = None;
            if job.state == Cancelling {
                job.state = Cancelled;
            } else {
                match result {
                    Err(error) => {
                        job.state = Failed;
                        job.error = Some(error);
                    }
                    Ok(output) => {
                        publication = output;
                        job.written = job.frames;
                        job.state = Completed;
                    }
                }
            }
            if job.state == Completed && job.consolidation.is_some() {
                let finished = job.clone();
                let result = self.commit_consolidation(&finished, publication);
                let job = &mut self.state.exports[index];
                let selection = job.consolidation.as_mut().unwrap();
                match result {
                    Ok((revision, uid)) => {
                        selection.committed_revision = Some(revision);
                        selection.clip_uid = Some(uid);
                    }
                    Err((_, error)) if selection.freeze_track.is_some() => {
                        // No standalone file was published for this job.
                        job.state = Failed;
                        job.error = Some(error);
                    }
                    Err((_, error)) => selection.error = Some(error),
                }
            }
            let job = &self.state.exports[index];
            self.state.export = Some(summary(job));
            self.automation.export_event(job);
            self.release_snapshots();
        }
        self.start_next_export();
    }
}

fn retains_snapshot(job: &ExportJob) -> bool {
    !job.state.finished() || (job.consolidation.is_none() && job.state != Completed)
}
