//! Native window, shortcut and reconnect authority stays with the desktop
//! process. An editor ID, a challenge on a different socket or a PID is not a grant.
use super::{Outcome, Runtime, Session, Value, denied, invalid, json, native};
use crate::{
    model::keyboard::editor::Query,
    plugins::host::{EditorDesktop, EditorPlacement, Hosts, Key},
};
use std::{
    path::PathBuf,
    process::Child,
    sync::{Mutex, Weak},
};
use velto_protocol::editor_surface::EditorSurface;

#[derive(Clone)]
pub(super) struct Owner {
    pub(super) epoch: u64,
    pub(super) desktop: Option<EditorDesktop>,
    process: Weak<Mutex<Child>>,
    scope: Option<super::super::participants::EditorScope>,
    package: Option<PathBuf>,
}

impl Owner {
    pub(super) fn capture(session: &Session, uid: &str, embedded: bool) -> Outcome<Self> {
        let epoch = session.native_write_epoch(uid, None)?;
        let desktop =
            if session.trusted_desktop() && session.connection == session.desktop_connection {
                session.editor_desktop()?
            } else {
                None
            };
        if (embedded || epoch != 0) && desktop.is_none() {
            return Err(denied());
        }
        Ok(Self {
            epoch,
            desktop,
            process: session.editors.desktop_process.clone(),
            scope: session.editor_scope(),
            package: session.package_path.clone(),
        })
    }

    pub(super) fn check(&self, session: &Session, uid: &str, generation: u64) -> Outcome<()> {
        if self.epoch != session.native_write_epoch(uid, Some(generation))?
            || self.package != session.package_path
            || self.scope != session.editor_scope()
        {
            return Err(denied());
        }
        if let Some(desktop) = self.desktop
            && (!self.process.ptr_eq(&session.editors.desktop_process)
                || Some(desktop) != session.editor_desktop()?)
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn can_reconnect(&self, next: &Self) -> bool {
        let (Some(old), Some(new)) = (self.desktop, next.desktop) else {
            return false;
        };
        self.process.ptr_eq(&next.process)
            && self.process.upgrade().is_some()
            && old.pid == new.pid
            && old.connection != new.connection
            && self.package == next.package
            && (self.epoch == 0 || self.scope.is_some())
            && self.scope == next.scope
    }
}

impl Session {
    pub(in super::super) fn place_ara_editor(
        &mut self,
        revision: u64,
        instance: &str,
        generation: u64,
        surface: Option<EditorSurface>,
    ) -> Outcome<Value> {
        self.check(revision)?;
        if !self.trusted_desktop()
            || self.connection != self.desktop_connection
            || self.ara.pending.is_some()
        {
            return Err(denied());
        }
        let desktop = self.editor_desktop()?.ok_or_else(denied)?;
        let live = self.ara.live.as_ref().ok_or_else(denied)?;
        live.current(self)?;
        if live.owner.desktop != Some(desktop)
            || live.target.uid != instance
            || live.generation != generation
            || live.close_requested
        {
            return Err(denied());
        }
        self.ara
            .live
            .as_mut()
            .unwrap()
            .worker
            .place(EditorPlacement {
                desktop,
                revision,
                surface,
            })
            .map_err(invalid)?;
        Ok(json!({"revision":revision,"instance":instance,"generation":generation,"pending":true}))
    }

    pub(in super::super) fn ara_binding_query(&self) -> Option<Query> {
        let live = self.ara.live.as_ref()?;
        if !live.shortcuts || live.owner.desktop.is_none() || self.ara.pending.is_some() {
            return None;
        }
        live.current(self).ok()?;
        let row = live.worker.editor_status();
        if row["editor_open"] != true || row["editor_focused"] != true || row["text_input"] != false
        {
            return None;
        }
        Some(Query {
            instance: live.target.uid.clone(),
            generation: live.generation,
            revision: self.doc.revision,
            desktop: self.settings.desktop_id()?,
            track: self.state.track.clone(),
            clip: self.state.clip.clone(),
            playing: self.state.playing,
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
        })
    }
}

// Keep the existing lease, private pipe, fresh desktop re-resolution and
// history permission checks shared with ordinary plug-in editor windows.
pub(in super::super) trait EditorKeys {
    fn bind_editor(&mut self, id: &str, generation: u64, epoch: u64, steps: Vec<[u32; 8]>);
    fn editor_keys(&mut self, id: &str, generation: u64) -> Option<Key>;
}

impl Runtime {
    fn key_worker(&mut self, id: &str, generation: u64) -> Option<&mut native::Worker> {
        let live = self.live.as_mut()?;
        (live.shortcuts && live.generation == generation && live.target.uid == id)
            .then_some(&mut live.worker)
    }
}

impl EditorKeys for (&mut Hosts, &mut Runtime) {
    fn bind_editor(&mut self, id: &str, generation: u64, epoch: u64, steps: Vec<[u32; 8]>) {
        if id.contains(':') {
            if let Some(worker) = self.1.key_worker(id, generation) {
                worker.bind_editor(epoch, steps);
            }
        } else {
            self.0.bind_editor(id, generation, epoch, steps);
        }
    }

    fn editor_keys(&mut self, id: &str, generation: u64) -> Option<Key> {
        if id.contains(':') {
            self.1.key_worker(id, generation)?.editor_keys()
        } else {
            self.0.editor_keys(id, generation)
        }
    }
}

impl EditorKeys for Hosts {
    fn bind_editor(&mut self, id: &str, generation: u64, epoch: u64, steps: Vec<[u32; 8]>) {
        Hosts::bind_editor(self, id, generation, epoch, steps);
    }

    fn editor_keys(&mut self, id: &str, generation: u64) -> Option<Key> {
        Hosts::editor_keys(self, id, generation)
    }
}
