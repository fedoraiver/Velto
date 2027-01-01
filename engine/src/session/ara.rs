//! A user-approved ARA document belongs to one media placement. Text can
//! describe a document, but cannot start a worker or transfer an editor grant.
use super::{Change, Outcome, Project, Session, Value, conflict, invalid, json};
use crate::{
    audio::media::{Pool, ara::Source},
    edit,
    model::{
        history::{Edit, Operation},
        media::{AraBinding, AraPlayback, Region},
        plugins::{PluginCatalog, PluginFormat},
    },
    plugins::host::ara as native,
};
use std::path::PathBuf;

#[path = "ara/document.rs"]
mod document;
#[path = "ara/editor.rs"]
mod editor;
#[path = "ara/open.rs"]
mod open;
#[cfg(test)]
#[path = "ara/tests.rs"]
mod tests;
pub(super) use editor::EditorKeys;

fn denied() -> (&'static str, String) {
    (
        "denied",
        "A current local approval for this ARA document is required.".into(),
    )
}

fn busy() -> (&'static str, String) {
    ("busy", "An ARA editor request is pending.".into())
}

fn region<'a>(project: &'a Project, uid: &str) -> Outcome<&'a Region> {
    project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .find(|clip| clip.uid == uid)
        .and_then(|clip| clip.media.as_ref())
        .ok_or_else(|| invalid("ARA requires an active media clip UID."))
}

fn candidates(catalog: &PluginCatalog) -> impl Iterator<Item = (&str, &str, &str, &str)> {
    catalog
        .modules
        .iter()
        .filter_map(move |module| {
            let fingerprint = module.fingerprint.as_deref()?;
            (catalog.discovered
                && !catalog.busy
                && catalog.error.is_none()
                && module.error.is_none()
                && module.format == PluginFormat::Vst3
                && !fingerprint.is_empty())
            .then_some((module, fingerprint))
        })
        .flat_map(|(module, fingerprint)| {
            module.classes.iter().map(move |class| {
                (
                    module.id.as_str(),
                    class.cid.as_str(),
                    class.name.as_str(),
                    fingerprint,
                )
            })
        })
}

#[derive(Clone)]
pub(super) struct Target {
    path: PathBuf,
    project_id: String,
    uid: String,
    // The native instance remains bound while playback is bypassed.
    binding: AraBinding,
    playback: AraPlayback,
    source: Source,
    device: native::Device,
    rate: u32,
}

impl AsRef<str> for Target {
    fn as_ref(&self) -> &str {
        &self.uid
    }
}

impl Target {
    fn matches(&self, project: &Project, pool: &Pool) -> bool {
        if self.project_id != project.id
            || !self.source.is_current(pool)
            || !project.media.iter().any(|declared| {
                declared.id == self.source.info().media_id
                    && pool
                        .loaded(&declared.id)
                        .is_some_and(|s| s.matches(declared))
            })
        {
            return false;
        }
        let Ok(region) = region(project, &self.uid) else {
            return false;
        };
        let Some(binding) = region.edits.ara.as_ref() else {
            return false;
        };
        let same = if binding.bypassed {
            let mut active = binding.clone();
            active.bypassed = false;
            active == self.binding
        } else {
            binding == &self.binding
        };
        same && edit::ara::playback(project, &self.uid, self.source.info()).as_ref()
            == Ok(&self.playback)
    }

    fn verify_device(&self, session: &Session) -> Outcome<()> {
        let device =
            native::device(&session.discovery, &self.uid, &self.binding, None).map_err(invalid)?;
        if device != self.device || session.path != self.path {
            return Err(conflict());
        }
        Ok(())
    }
}

struct Live {
    target: Target,
    worker: native::Worker,
    _resources: tempfile::TempDir,
    owner: editor::Owner,
    generation: u64,
    shortcuts: bool,
    // No dirty notification is required of ARA processors. A closed window
    // alone is never evidence that the current archive matches the project.
    verified_closed: bool,
    close_requested: bool,
    audible: bool,
}

impl Live {
    fn valid_worker(&self) -> bool {
        self.worker.instance() == self.target.uid
            && self.worker.generation() == self.generation
            && self.worker.latency_frames().is_some()
    }

    fn current(&self, session: &Session) -> Outcome<()> {
        self.owner
            .check(session, &self.target.uid, self.generation)?;
        if !self.valid_worker()
            || session.doc.error.is_some()
            || session.read_error.is_some()
            || !self.target.matches(session.project()?, &session.media)
        {
            return Err(conflict());
        }
        self.target.verify_device(session)
    }

    fn close(&mut self) -> Outcome<()> {
        self.shortcuts = false;
        self.worker.bind_editor(0, vec![]);
        let row = self.worker.editor_status();
        self.close_requested = row["pending"] == true;
        if !self.close_requested && row["editor_open"] == true {
            self.worker.editor("close").map_err(invalid)?;
        }
        Ok(())
    }

    fn check_saved(&mut self, require_closed: bool) -> Outcome<()> {
        self.verified_closed = false;
        let open = self.worker.editor_status()["editor_open"] == true;
        if self.close_requested || (require_closed && open) {
            return Err(invalid("Close the ARA editor before switching documents."));
        }
        let Some(expected) = &self.target.binding.archive_digest else {
            return Err(invalid(
                "Save the ARA document before removing or switching it.",
            ));
        };
        let saved = self.worker.checkpoint().map_err(invalid)?;
        let bytes = document::encode(&self.target.binding, &saved);
        self.worker.finish_checkpoint(false).map_err(invalid)?;
        if expected != &document::digest(&bytes.map_err(invalid)?) {
            return Err(invalid(
                "Save the ARA document before removing or switching it.",
            ));
        }
        self.verified_closed = !open;
        Ok(())
    }
}

// Cancellation only needs a clip ID and ownership of the launch result.
// Keep it independent of the media snapshot and native worker.
pub(super) struct Runtime<T = Target, W = native::Worker> {
    generation: u64,
    pending: Option<open::Pending<T, W>>,
    draining: Option<open::Stage<W>>,
    live: Option<Live>,
    error: Option<String>,
    #[cfg(test)]
    prompt: Option<fn(bool) -> bool>,
}

impl<T, W> Default for Runtime<T, W> {
    fn default() -> Self {
        Self {
            generation: 0,
            pending: None,
            draining: None,
            live: None,
            error: None,
            #[cfg(test)]
            prompt: None,
        }
    }
}

impl Runtime {
    pub(super) fn blocker(&self) -> Option<&'static str> {
        if self.pending.is_some() {
            Some("Finish or cancel the ARA editor request first.")
        } else if self.live.as_ref().is_some_and(|live| !live.verified_closed) {
            Some("Close the ARA editor and save its changes before leaving the project.")
        } else {
            None
        }
    }

    pub(super) fn worker(
        &self,
        project: &Project,
        media: &Pool,
        rate: u32,
        epoch: Option<u64>,
    ) -> Option<&native::Worker> {
        let live = self.live.as_ref()?;
        let target = &live.target;
        (epoch == Some(live.owner.epoch)
            && target.rate == rate
            && live.valid_worker()
            && !region(project, &target.uid)
                .ok()?
                .edits
                .ara
                .as_ref()?
                .bypassed
            && target.matches(project, media))
        .then_some(&live.worker)
    }
}

impl Session {
    /// Called before the ordinary save path replaces a document, including
    /// during undo. A save of this ARA document holds its own worker locally.
    pub(super) fn check_ara_change(&mut self, next: &Project) -> Outcome<()> {
        let Some(live) = self.ara.live.as_ref() else {
            return Ok(());
        };
        if live.target.matches(next, &self.media)
            || !self
                .doc
                .project
                .as_ref()
                .is_some_and(|p| live.target.matches(p, &self.media))
        {
            return Ok(());
        }
        live.current(self)?;
        let live = self.ara.live.as_mut().unwrap();
        live.check_saved(false)?;
        if !live.verified_closed {
            // A final change can arrive while an editor is detaching.
            live.close()?;
            live.check_saved(true)?;
        }
        Ok(())
    }

    fn ara_rate(&self) -> u32 {
        self.audio
            .as_ref()
            .map(|audio| audio.sample_rate())
            .or(self.state.devices.settings.sample_rate)
            .unwrap_or(48000)
    }

    pub(super) fn ara_epoch(&self) -> Option<u64> {
        let live = self.ara.live.as_ref()?;
        live.current(self).ok()?;
        Some(live.owner.epoch)
    }

    pub(super) fn freeze_ara(&self, rate: u32) -> Outcome<Option<crate::audio::ara::Frozen>> {
        let project = self.project()?;
        let active = project.tracks.iter().flat_map(|t| &t.clips).any(|clip| {
            clip.media
                .as_ref()
                .and_then(|r| r.edits.ara.as_ref())
                .is_some_and(|b| !b.bypassed)
        });
        if !active {
            return Ok(None);
        }
        let live = self.ara.live.as_ref().ok_or_else(denied)?;
        live.current(self)?;
        // The export planner restricts each output to one clip and pins
        // its UID. Other stems can contain unrelated ARA placements.
        if region(project, &live.target.uid)?
            .edits
            .ara
            .as_ref()
            .is_none_or(|b| b.bypassed)
        {
            return Err(denied());
        }
        self.verify_source()?;
        if live.target.binding.archive_digest.is_none() {
            return Err(invalid("Save the ARA document before exporting."));
        }
        let generation = rand::random_range(1..1u64 << 53);
        let (start, store, _resources) =
            live.target.start(generation, rate, true).map_err(invalid)?;
        crate::audio::ara::Frozen::new(start, store, self.settings.language())
            .map(Some)
            .map_err(invalid)
    }

    pub(super) fn list_ara_editors(&self) -> Outcome<Value> {
        let project = self.project()?;
        let catalog = self.discovery.catalog();
        let mut editors = serde_json::Map::new();
        let mut stale = None;
        if let Some(live) = &self.ara.live {
            if let Err((_, reason)) = live.current(self) {
                stale = Some(reason);
            } else {
                let mut row = live.worker.editor_status();
                row["pending"] = json!(
                    live.close_requested
                        || row["pending"] == true
                        || self
                            .ara
                            .pending
                            .as_ref()
                            .is_some_and(|p| p.uid() == live.target.uid)
                );
                editors.insert(live.target.uid.clone(), row);
            }
        }
        let candidates: Vec<_> = candidates(catalog)
            .filter(|_| !self.discovery.busy())
            .map(|(module_id, class_id, name, _)| {
                json!({"module_id":module_id, "class_id":class_id, "name":name, "verified":false})
            })
            .collect();
        let pending = self.ara.pending.as_ref().map(open::Pending::uid);
        Ok(json!({
            "revision":self.doc.revision, "project_id":project.id,
            "candidates":candidates, "editors":editors, "pending_clip_uid":pending,
            "busy":pending.is_some() || self.discovery.busy(),
            "error":self.ara.error.as_ref().or(catalog.error.as_ref()).or(stale.as_ref())
        }))
    }

    fn publish_ara(&mut self, revision: u64, uid: &str, edit: edit::Edit) -> Outcome<()> {
        self.check(revision)?;
        self.native_write_epoch(uid, None)?;
        let history = Edit {
            operation: Operation::UpdateClip,
            targets: vec![format!("clip:{uid}")],
            ..Default::default()
        };
        self.with_history_edit(Some(history), |session| {
            session.save(edit.source, Change::Edit)
        })
    }

    pub(super) fn edit_ara_clip(
        &mut self,
        revision: u64,
        uid: &str,
        action: &str,
        module_id: Option<&str>,
        class_id: Option<&str>,
    ) -> Outcome<Value> {
        self.check(revision)?;
        if module_id.is_some() != class_id.is_some()
            || (module_id.is_some() && !matches!(action, "open" | "open_embedded"))
        {
            return Err(invalid(
                "Select a module and class together when opening ARA.",
            ));
        }
        if self.ara.cancel_close(action, uid) {
            return self.list_ara_editors();
        }
        if self.ara.pending.is_some() {
            return Err(busy());
        }
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        self.native_write_epoch(uid, None)?;
        self.verify_source()?;
        let bound = region(self.project()?, uid)?.edits.ara.as_ref();
        let running = self.ara.live.as_ref().is_some_and(|l| l.target.uid == uid);
        match action {
            "open" | "open_embedded" => {
                self.request_ara(uid, action, module_id.zip(class_id))?;
            }
            "enable" if !running => {
                self.request_ara(uid, action, None)?;
            }
            "focus" | "close" | "save" => {
                if !running {
                    return Err(invalid("This ARA clip has no active worker."));
                }
                if action == "save" {
                    self.save_ara(revision)?;
                } else if action == "close" {
                    self.close_ara(false)?;
                } else {
                    let live = self.ara.live.as_ref().unwrap();
                    live.current(self)?;
                    self.ara
                        .live
                        .as_mut()
                        .unwrap()
                        .worker
                        .editor("focus")
                        .map_err(invalid)?;
                }
            }
            "enable" | "bypass" | "remove" => {
                let binding = bound.ok_or_else(|| invalid("Clip has no ARA binding."))?;
                let edit = if action == "remove" {
                    edit::ara::remove(self.project()?, &self.doc.source, uid)
                } else {
                    edit::ara::set_bypassed(
                        self.project()?,
                        &self.doc.source,
                        uid,
                        action == "bypass",
                    )
                }
                .map_err(invalid)?;
                if running {
                    let live = self.ara.live.as_ref().unwrap();
                    if binding.modification_id != live.target.binding.modification_id {
                        return Err(conflict());
                    }
                    live.current(self)?;
                    if action != "enable" {
                        self.close_ara(action == "remove")?;
                    }
                }
                self.publish_ara(revision, uid, edit)?;
                if action == "remove" && running {
                    self.ara.live = None;
                }
            }
            _ => return Err(invalid("Unknown ARA clip action.")),
        }
        self.ara.error = None;
        self.list_ara_editors()
    }

    fn close_ara(&mut self, removing: bool) -> Outcome<()> {
        self.ara.live.as_ref().unwrap().current(self)?;
        let live = self.ara.live.as_mut().unwrap();
        live.close()?;
        if !removing && !live.close_requested {
            // Removal goes through check_ara_change before publication.
            // A failed probe leaves the document available for an explicit save.
            let _ = live.check_saved(true);
        }
        Ok(())
    }

    fn save_ara(&mut self, revision: u64) -> Outcome<()> {
        let mut live = self.ara.live.take().unwrap();
        let result = (|| {
            live.current(self)?;
            let saved = live.worker.checkpoint().map_err(invalid)?;
            let result: Outcome<()> = (|| {
                let bytes = document::encode(&live.target.binding, &saved).map_err(invalid)?;
                let hash = document::digest(&bytes);
                let uid = &live.target.uid;
                let edit = edit::ara::set_archive(self.project()?, &self.doc.source, uid, &hash)
                    .map_err(invalid)?;
                crate::format::parse_with_id(&edit.source, &self.temporary_id).map_err(invalid)?;
                live.current(self)?;
                self.check(revision)?;
                self.verify_source()?;
                let pending = crate::ara_archive::stage(&self.path, &bytes).map_err(invalid)?;
                if pending.digest() != hash {
                    return Err(invalid("The staged ARA resource changed."));
                }
                live.current(self)?;
                self.publish_ara(revision, uid, edit)?;
                pending.commit();
                live.target.binding.archive_digest = Some(hash);
                Ok(())
            })();
            let finish = live.worker.finish_checkpoint(result.is_ok());
            result?;
            finish.map_err(|error| {
                invalid(format!(
                    "The ARA document was saved, but the worker could not confirm it. {error}"
                ))
            })?;
            live.verified_closed = live.worker.editor_status()["editor_open"] == false;
            Ok(())
        })();
        self.ara.live = Some(live);
        // install() deliberately saw no worker while the checkpoint was unconfirmed.
        self.update_audio();
        result
    }
}
