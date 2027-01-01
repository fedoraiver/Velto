//! Queue immutable inputs, never a running document, endpoint or grant.
use super::{Project, Worker, media, required};
use crate::{
    audio::wav::Progress,
    edit,
    i18n::Lang,
    model::{
        ExportJob,
        media::{AraBinding, Region},
    },
    plugin_state::resources::Store,
    plugins::host::ara::{self, Start},
};
use std::{ops::Range, sync::Arc, time::Duration};
use tempfile::TempDir;

const MISMATCH: &str = "The ARA export snapshot does not match the scheduled clip.";

#[derive(Clone)]
pub(crate) struct Frozen {
    start: Arc<Start>,
    resources: Arc<TempDir>,
    language: Lang,
    placement: Option<Arc<Placement>>,
}

struct Placement {
    project_id: String,
    persisted: bool,
    revision: u64,
    binding: AraBinding,
}

impl Frozen {
    pub(crate) fn new(start: Start, store: Store, language: Lang) -> Result<Self, String> {
        if !start.offline || start.binding.bypassed {
            return Err(MISMATCH.into());
        }
        // The caller's temporary state directory expires on return. Copy
        // only the two streams referenced by this exact companion.
        let resources = tempfile::tempdir().map_err(|e| e.to_string())?;
        if let Some(state) = start.device.state() {
            let snapshot = state.load(&store).map_err(|e| e.to_string())?;
            let target = Store::beside(&resources.path().join("snapshot.velto"));
            state.save(&target, &snapshot).map_err(|e| e.to_string())?;
        }
        Ok(Self {
            start: Arc::new(start),
            resources: Arc::new(resources),
            language,
            placement: None,
        })
    }

    // Session unpacked and verified the container. Its project digest and
    // the native archive digest inside it are deliberately different.
    pub(crate) fn pin(
        mut self,
        p: &Project,
        uid: &str,
        rate: u32,
        revision: u64,
    ) -> Result<Self, String> {
        let start = &self.start;
        if start.device.instance() != uid || start.rate != rate {
            return Err(MISMATCH.into());
        }
        let binding = region(p, uid)?.edits.ara.as_ref().ok_or(MISMATCH)?;
        let mut native = binding.clone();
        native
            .archive_digest
            .clone_from(&start.binding.archive_digest);
        if binding.archive_digest.is_some() != start.archive.is_some()
            || native != start.binding
            || start.playback != edit::ara::playback(p, uid, start.source.info())?
        {
            return Err(MISMATCH.into());
        }
        self.placement = Some(Arc::new(Placement {
            project_id: p.id.clone(),
            persisted: p.id_persisted,
            revision,
            binding: binding.clone(),
        }));
        Ok(self)
    }

    pub(in super::super) fn project_id(&self) -> Result<&str, String> {
        self.placement
            .as_ref()
            .map(|p| p.project_id.as_str())
            .ok_or_else(|| MISMATCH.into())
    }
}

// A grant is consumed by one launch. Queued jobs and retries hold only Frozen.
pub(in super::super) struct Approved<'a>(&'a Frozen);

impl Approved<'_> {
    pub(in super::super) fn launch(self, progress: &Progress) -> Result<Worker, String> {
        if progress.cancelled() {
            return Err("Export cancelled.".into());
        }
        let frozen = &self.0.start;
        let cancelled = progress.cancellation();
        let start = Start {
            generation: rand::random_range(1..1u64 << 53),
            rate: frozen.rate,
            offline: true,
            device: frozen.device.clone(),
            source: frozen.source.clone(),
            binding: frozen.binding.clone(),
            playback: frozen.playback.clone(),
            name: frozen.name.clone(),
            archive: frozen.archive.clone(),
        };
        let store = Store::beside(&self.0.resources.path().join("snapshot.velto"));
        let mut worker = ara::launch(start, store, &cancelled)?;
        loop {
            if progress.cancelled() {
                return Err("Export cancelled.".into());
            }
            if worker.poll()? {
                return Ok(worker);
            }
            std::thread::sleep(Duration::from_millis(3));
        }
    }
}

fn region<'a>(p: &'a Project, uid: &str) -> Result<&'a Region, String> {
    p.tracks
        .iter()
        .flat_map(|track| &track.clips)
        .find(|clip| clip.uid == uid)
        .and_then(|clip| clip.media.as_ref())
        .ok_or_else(|| MISMATCH.into())
}

/// Recompute the stem and half-open input range before prompting, including
/// on retries. An ordinary VST3 approval cannot authorize an ARA worker.
pub(in super::super) fn authorize<'a>(
    frozen: Option<&'a Frozen>,
    project: &Project,
    job: &ExportJob,
    range: Range<u64>,
    media: &media::Snapshot,
    progress: &Progress,
) -> Result<Option<Approved<'a>>, String> {
    if frozen.is_none()
        && !project
            .tracks
            .iter()
            .flat_map(|track| &track.clips)
            .any(|clip| clip.media.as_ref().is_some_and(super::enabled))
    {
        return Ok(None);
    }
    let mut routing = project.routing().map_err(|(_, message)| message)?;
    if let Some(id) = &job.source {
        let target = project
            .tracks
            .iter()
            .position(|track| &track.id == id)
            .ok_or("Unknown export source.")?;
        routing.isolate(&project.tracks, target, job.through_master);
    }
    let target = required(project, &routing, job.sample_rate.into(), range)?;
    let (frozen, uid) = match (frozen, target) {
        (None, None) => return Ok(None),
        (Some(frozen), Some(uid)) => (frozen, uid),
        _ => return Err(MISMATCH.into()),
    };
    let start = &frozen.start;
    let placement = frozen.placement.as_ref().ok_or(MISMATCH)?;
    let info = start.source.info();
    let region = region(project, uid)?;
    if placement.project_id != project.id
        || placement.persisted != project.id_persisted
        || placement.revision != job.revision
        || start.device.instance() != uid
        || start.rate != job.sample_rate
        || region.edits.ara.as_ref() != Some(&placement.binding)
        || start.playback != edit::ara::playback(project, uid, info)?
    {
        return Err(MISMATCH.into());
    }
    media.verify_ara(region, info)?;
    if progress.cancelled() {
        return Err("Export cancelled.".into());
    }
    if !start
        .device
        .confirm(frozen.language, &start.binding, Some(job))?
    {
        return Err("Local ARA export permission was not granted.".into());
    }
    Ok(Some(Approved(frozen)))
}
