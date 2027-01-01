//! Approval, snapshot creation, worker handshake and native view creation
//! complete independently. Each reply is consumed against its original ticket.
use super::editor::Owner;
use super::*;
use crate::plugins::host::LocalDecision;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{Builder, JoinHandle},
};

type Launched = (native::Worker, tempfile::TempDir);

pub(super) enum Stage {
    Permission(LocalDecision<bool>),
    Launch(JoinHandle<Result<Launched, String>>),
    Handshake,
    View(LocalDecision<Option<bool>>),
    Ready(bool),
    Opening(bool),
}

impl Stage {
    fn running(&self) -> bool {
        match self {
            Self::Permission(p) => !p.is_finished(),
            Self::View(p) => !p.is_finished(),
            Self::Launch(task) => !task.is_finished(),
            _ => false,
        }
    }
}

pub(super) struct Pending {
    target: Target,
    revision: u64,
    generation: u64,
    owner: Owner,
    original: Option<AraBinding>,
    action: String,
    reopen: bool,
    launched: Option<Launched>,
    stage: Stage,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl Pending {
    pub(super) fn uid(&self) -> &str {
        &self.target.uid
    }

    fn check(&self, session: &Session) -> Outcome<()> {
        session.check(self.revision)?;
        session.check_realtime_command(&crate::api::Command::ControlPluginHost {
            revision: self.revision,
            action: crate::api::PluginHostAction::Start,
            instance: self.uid().into(),
            isolated: true,
            generation: None,
        })?;
        self.owner.check(session, self.uid(), self.generation)?;
        let project = session.project()?;
        if session.doc.error.is_some()
            || self.target.project_id != project.id
            || self.target.rate != session.ara_rate()
            || !self.target.source.is_current(&session.media)
            || region(project, self.uid())?.edits.ara != self.original
            || (self.original.is_some() && !self.target.matches(project, &session.media))
            || (self.reopen
                && !session.ara.live.as_ref().is_some_and(|live| {
                    live.generation == self.generation
                        && live.target.uid == self.uid()
                        && live.valid_worker()
                }))
            || (!self.reopen && session.ara.generation != self.generation)
        {
            return Err(conflict());
        }
        self.target.verify_device(session)
    }

    fn worker<'a>(&'a mut self, session: &'a mut Session) -> Outcome<&'a mut native::Worker> {
        let worker = if self.reopen {
            &mut session.ara.live.as_mut().ok_or_else(conflict)?.worker
        } else {
            &mut self.launched.as_mut().ok_or_else(conflict)?.0
        };
        if worker.generation() != self.generation || worker.instance() != self.target.uid {
            return Err(conflict());
        }
        Ok(worker)
    }

    fn ask_editor(&mut self, session: &Session) -> Outcome<()> {
        let lang = session.settings.language();
        let revision = self.revision;
        let generation = self.generation;
        let binding = self.target.binding.clone();
        let uid = self.uid().to_owned();
        let desktop = self.owner.desktop.is_some();
        #[cfg(test)]
        let prompt = session.ara.prompt;
        let handle = Builder::new()
            .name("ara-editor-approval".into())
            .spawn(move || {
                #[cfg(test)]
                if let Some(prompt) = prompt {
                    return prompt(true).then_some(false);
                }
                super::super::plugin_editor::confirm_ara(
                    lang, revision, &uid, generation, &binding, desktop,
                )
            })
            .map_err(super::super::io_error)?;
        self.stage = Stage::View(LocalDecision::Prompt(handle));
        Ok(())
    }

    fn publish(&mut self, session: &mut Session, shortcuts: bool) -> Outcome<()> {
        if !self.reopen
            && let Some(live) = &session.ara.live
        {
            live.owner
                .check(session, &live.target.uid, live.generation)?;
            session.ara.live.as_mut().unwrap().check_saved(true)?;
        }
        self.check(session)?;
        session.verify_source()?;
        let uid = self.uid();
        let project = session.project()?;
        let text = &session.doc.source;
        let edit = match &self.original {
            None => Some(edit::ara::bind(
                project,
                text,
                uid,
                self.target.binding.clone(),
            )),
            Some(b) if b.bypassed && self.action == "enable" => {
                Some(edit::ara::set_bypassed(project, text, uid, false))
            }
            _ => None,
        };
        if let Some(edit) = edit {
            session.publish_ara(self.revision, uid, edit.map_err(invalid)?)?;
        }
        if self.reopen {
            let live = session.ara.live.as_mut().ok_or_else(conflict)?;
            live.owner = self.owner.clone();
            live.shortcuts = shortcuts;
            live.verified_closed = false;
        } else {
            let (worker, resources) = self.launched.take().ok_or_else(conflict)?;
            session.ara.live = Some(Live {
                target: self.target.clone(),
                worker,
                _resources: resources,
                owner: self.owner.clone(),
                generation: self.generation,
                shortcuts,
                verified_closed: self.action == "enable",
                close_requested: false,
                audible: self.action == "enable"
                    || !self.original.as_ref().is_some_and(|b| b.bypassed),
            });
        }
        Ok(())
    }

    /// Return true only after the control thread accepted the whole operation.
    fn advance(&mut self, session: &mut Session) -> Outcome<bool> {
        self.check(session)?;
        if self.launched.is_some() && !self.worker(session)?.poll().map_err(invalid)? {
            return Ok(false);
        }
        let stage = std::mem::replace(&mut self.stage, Stage::Handshake);
        match stage {
            Stage::Permission(decision) if decision.is_finished() => {
                if decision.resolve().ok() != Some(true) {
                    return Err(("denied", "ARA execution was declined.".into()));
                }
                session.verify_source()?;
                let target = self.target.clone();
                let generation = self.generation;
                let cancelled = self.cancelled.clone();
                self.stage = Stage::Launch(
                    Builder::new()
                        .name("ara-launch".into())
                        .spawn(move || {
                            if cancelled.load(Ordering::Acquire) {
                                return Err("ARA launch cancelled.".into());
                            }
                            let (start, store, resources) =
                                target.start(generation, target.rate, false)?;
                            if cancelled.load(Ordering::Acquire) {
                                return Err("ARA launch cancelled.".into());
                            }
                            let worker = native::launch(start, store, &cancelled)?;
                            Ok((worker, resources))
                        })
                        .map_err(super::super::io_error)?,
                );
            }
            Stage::Launch(handle) if handle.is_finished() => {
                self.launched = Some(
                    handle
                        .join()
                        .map_err(|_| invalid("The ARA launch task failed."))?
                        .map_err(invalid)?,
                );
            }
            Stage::Handshake => {
                session.verify_source()?;
                if self.action == "enable" {
                    self.publish(session, false)?;
                    return Ok(true);
                }
                if self.worker(session)?.editor_status()["editor_supported"] != true {
                    return Err(invalid(
                        "This ARA companion has no supported native editor.",
                    ));
                }
                self.ask_editor(session)?;
            }
            Stage::View(decision) if decision.is_finished() => {
                let approved = decision
                    .resolve()
                    .ok()
                    .flatten()
                    .ok_or_else(|| ("denied", "ARA editor access was declined.".into()))?;
                self.stage = Stage::Ready(approved);
            }
            Stage::Ready(shortcuts) if self.worker(session)?.can_open() => {
                session.verify_source()?;
                let action = self.action.clone();
                self.worker(session)?.editor(&action).map_err(invalid)?;
                self.stage = Stage::Opening(shortcuts);
            }
            Stage::Opening(shortcuts) => {
                // Keep cancellation tied to the view even when a subsequent
                // source check or publication fails after the native reply.
                self.stage = Stage::Opening(shortcuts);
                let row = self.worker(session)?.editor_status();
                if row["pending"] == true {
                    return Ok(false);
                } else if row["editor_open"] == true {
                    self.publish(session, shortcuts)?;
                    return Ok(true);
                } else {
                    return Err(invalid(
                        row["error"]
                            .as_str()
                            .unwrap_or("ARA editor failed to open."),
                    ));
                }
            }
            other => self.stage = other,
        }
        Ok(false)
    }
}

impl Runtime {
    pub(super) fn cancel(&mut self) {
        if let Some(mut pending) = self.pending.take() {
            if pending.reopen
                && matches!(pending.stage, Stage::Opening(_))
                && let Some(live) = &mut self.live
            {
                live.close_requested = true;
            }
            // The old prompt may still be visible. Do not stack new prompts
            // or let a cancelled snapshot outlive an unbounded series of starts.
            if pending.stage.running() {
                self.draining = Some(std::mem::replace(&mut pending.stage, Stage::Handshake));
            }
        }
        self.error = None;
    }
}

impl Session {
    pub(super) fn request_ara(
        &mut self,
        uid: &str,
        action: &str,
        selection: Option<(&str, &str)>,
    ) -> Outcome<()> {
        if self.ara.draining.as_ref().is_some_and(Stage::running) {
            return Err(busy());
        }
        self.ara
            .availability()
            .map_err(|error| ("unsupported", error.into()))?;
        self.ara.draining = None;
        let owner = Owner::capture(self, uid, action == "open_embedded")?;
        let project = self.project()?;
        let region = region(project, uid)?;
        let original = region.edits.ara.clone();
        let declared = project
            .media
            .iter()
            .find(|s| s.id == region.source)
            .ok_or_else(|| invalid("Unknown media source."))?;
        let source = self.media.ara_source(declared).map_err(invalid)?;
        let mut binding = if let Some(binding) = &original {
            if selection.is_some_and(|(module, class)| {
                module != binding.module_id || class != binding.class_id
            }) {
                return Err(invalid(
                    "Remove the existing ARA binding before selecting another companion.",
                ));
            }
            binding.clone()
        } else {
            let (module, class) =
                selection.ok_or_else(|| invalid("Select an ARA companion first."))?;
            let (_, _, fingerprint) = native::candidates(self.discovery.catalog(), Some(module))
                .find(|(_, c, _)| c.cid == class)
                .ok_or_else(|| invalid("Discover the selected VST3 candidate first."))?;
            edit::ara::new_binding(module, class, fingerprint, source.info()).map_err(invalid)?
        };
        binding.bypassed = false;
        let device = native::device(&self.discovery, uid, &binding, None).map_err(invalid)?;
        // Validate the exact text before asking for execution. It becomes a
        // project edit only after ARA roles and the requested view succeeded.
        let staged;
        let prepared = if original.is_none() {
            let edit = edit::ara::bind(project, &self.doc.source, uid, binding.clone())
                .map_err(invalid)?;
            staged =
                crate::format::parse_with_id(&edit.source, &self.temporary_id).map_err(invalid)?;
            &staged
        } else {
            project
        };
        let playback = edit::ara::playback(prepared, uid, source.info()).map_err(invalid)?;
        let target = Target {
            path: self.path.clone(),
            project_id: project.id.clone(),
            uid: uid.into(),
            binding,
            playback,
            source,
            device,
            rate: self.ara_rate(),
        };
        let mut reopen = false;
        if let Some(live) = &self.ara.live {
            if live.close_requested {
                return Err(busy());
            }
            if live.target.uid == uid
                && live.target.rate == target.rate
                && live.target.device == target.device
                && live.target.matches(project, &self.media)
            {
                if live.current(self).is_err() && !live.owner.can_reconnect(&owner) {
                    return Err(denied());
                }
                if live.worker.editor_status()["editor_open"] == true {
                    live.current(self)?;
                    return self
                        .ara
                        .live
                        .as_mut()
                        .unwrap()
                        .worker
                        .editor("focus")
                        .map_err(invalid);
                }
                reopen = true;
            }
        }
        let generation = if reopen {
            self.ara.live.as_ref().unwrap().generation
        } else {
            if let Some(live) = &self.ara.live {
                live.owner.check(self, &live.target.uid, live.generation)?;
                self.ara.live.as_mut().unwrap().check_saved(true)?;
            }
            self.ara.generation = self
                .ara
                .generation
                .checked_add(1)
                .filter(|n| *n < 1u64 << 53)
                .ok_or_else(|| invalid("ARA worker generation limit reached."))?;
            self.ara.generation
        };
        let mut pending = Pending {
            target,
            revision: self.doc.revision,
            generation,
            owner,
            original,
            action: action.into(),
            reopen,
            launched: None,
            stage: Stage::Handshake,
            cancelled: Arc::new(AtomicBool::new(false)),
        };
        if reopen {
            pending.ask_editor(self)?;
        } else {
            let device = pending.target.device.clone();
            let binding = pending.target.binding.clone();
            let lang = self.settings.language();
            #[cfg(test)]
            let prompt = self.ara.prompt;
            let handle = Builder::new()
                .name("ara-execution-approval".into())
                .spawn(move || {
                    #[cfg(test)]
                    if let Some(prompt) = prompt {
                        return prompt(false);
                    }
                    device.confirm(lang, &binding, None).unwrap_or(false)
                })
                .map_err(super::super::io_error)?;
            pending.stage = Stage::Permission(LocalDecision::Prompt(handle));
        }
        self.ara.pending = Some(pending);
        Ok(())
    }

    pub(in super::super) fn poll_ara(&mut self) -> bool {
        if self.ara.draining.as_ref().is_some_and(|s| !s.running()) {
            self.ara.draining = None;
        }
        let mut changed = self.poll_live_ara();
        if let Some(mut pending) = self.ara.pending.take() {
            match pending.advance(self) {
                Ok(true) => {
                    self.ara.error = None;
                    changed = true;
                }
                Ok(false) => self.ara.pending = Some(pending),
                Err((_, error)) => {
                    self.ara.pending = Some(pending);
                    self.ara.cancel();
                    self.ara.error = Some(error);
                }
            }
        }
        changed
    }

    fn poll_live_ara(&mut self) -> bool {
        let Some(mut live) = self.ara.live.take() else {
            return false;
        };
        if let Err(error) = live.worker.poll() {
            self.ara.error = Some(error);
            return true;
        }
        let current = live.current(self);
        let busy = matches!(current, Err(("busy", _)));
        let reopening = self.ara.pending.as_ref().is_some_and(|p| p.reopen);
        let row = live.worker.editor_status();
        if busy {
            self.ara.live = Some(live);
            return false;
        }
        if current.is_err() && live.verified_closed && !reopening && !self.discovery.busy() {
            return true;
        }
        if !self.discovery.busy() {
            if live.close_requested || (current.is_err() && !reopening) {
                if let Err((_, error)) = live.close() {
                    self.ara.error = Some(error);
                }
            } else if row["editor_open"] != true {
                live.shortcuts = false;
            }
            let desktop = current.is_ok().then_some(live.owner.desktop).flatten();
            live.worker.poll_placement(desktop, self.doc.revision);
        }
        let audible = current.is_ok()
            && live.target.rate == self.ara_rate()
            && self
                .doc
                .project
                .as_ref()
                .and_then(|p| region(p, &live.target.uid).ok())
                .and_then(|r| r.edits.ara.as_ref())
                .is_some_and(|b| !b.bypassed);
        let changed = audible != live.audible;
        live.audible = audible;
        if audible
            && row["editor_open"] == true
            && !self.state.playing
            && let Some(audio) = &self.audio
            && self.realtime.can_auto_connect()
        {
            audio.wake_editor();
        }
        self.ara.live = Some(live);
        changed
    }
}
