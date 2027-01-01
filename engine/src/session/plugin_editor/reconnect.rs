//! Reopening a window is a one-shot decision. The worker's original epoch
//! remains the only authority for unsolicited events and automatic saves.
use super::{Grant, Outcome, Session, Target};
use crate::{
    model::plugins::PluginDevice, plugins::host::EditorDesktop, session::participants::EditorScope,
};
use std::{
    path::PathBuf,
    process::Child,
    sync::{Mutex, Weak},
};

pub(super) fn denied() -> (&'static str, String) {
    (
        "denied",
        "Could not verify ownership of this running plug-in. Reconnect the original desktop and open the editor again. If that fails, use Save plug-in state for each affected instance and save the project. Keep the group running if saving fails. Stopping or restarting can discard unsaved edits.".into(),
    )
}

pub(in crate::session) struct EditorOrigin<P = Mutex<Child>> {
    desktop: EditorDesktop,
    process: Weak<P>,
    scope: EditorScope,
    package: PathBuf,
    workspace: PathBuf,
    track: String,
    slot: String,
    device: PluginDevice,
}

impl<P> EditorOrigin<P> {
    fn matches(&self, current: &Self, target: &Target) -> bool {
        // Retaining the weak reference prevents allocation reuse even if
        // another child later receives the same PID.
        self.process.ptr_eq(&current.process)
            && current.process.upgrade().is_some()
            && self.desktop.pid == current.desktop.pid
            && self.desktop.connection != current.desktop.connection
            && self.scope == current.scope
            && self.package == current.package
            && self.workspace == current.workspace
            && self.track == current.track
            && self.slot == current.slot
            && self.device == current.device
            && self.device.fingerprint.as_ref() == Some(&target.fingerprint)
            && target.matches(&self.device)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Reopen {
    pub(super) epoch: u64,
    connection: u64,
}

impl Session {
    pub(in crate::session) fn editor_origin(
        &self,
        instance: &str,
    ) -> Outcome<Option<EditorOrigin>> {
        let Some(scope) = self.editor_scope() else {
            return Ok(None);
        };
        let Some(desktop) = self.editor_desktop()? else {
            return Ok(None);
        };
        let Some((track, _, slot, device)) =
            self.project()?.plugin_devices().find(|(_, _, _, d)| {
                d.instance_id == instance
                    && !d.bypassed
                    && d.fingerprint.as_ref().is_some_and(|f| !f.is_empty())
            })
        else {
            return Ok(None);
        };
        Ok(Some(EditorOrigin {
            desktop,
            process: self.editors.desktop_process.clone(),
            scope,
            package: self.package_path.clone().ok_or_else(denied)?,
            workspace: self.path.clone(),
            track: track.id.clone(),
            slot: slot.id.clone(),
            device: device.clone(),
        }))
    }

    fn verify_reopen(&self, target: &Target) -> Outcome<Reopen> {
        let epoch = self
            .native_write_epoch(&target.instance, Some(target.generation))
            .map_err(|_| denied())?;
        let original = self
            .editors
            .grants
            .editor_origin(&target.instance, target.generation)
            .ok_or_else(denied)?;
        let current = self.editor_origin(&target.instance)?.ok_or_else(denied)?;
        if !original.matches(&current, target) {
            return Err(denied());
        }
        Ok(Reopen {
            epoch,
            connection: current.desktop.connection,
        })
    }

    pub(super) fn request_reopen(&self, target: &Target) -> Outcome<Reopen> {
        if !self.trusted_desktop() || self.connection != self.desktop_connection {
            return Err(denied());
        }
        self.verify_reopen(target)
    }

    pub(super) fn check_editor_grant(&self, target: &Target, grant: &Grant) -> Outcome<()> {
        if let Grant::Reopen(request) = grant {
            if self.verify_reopen(target)? != *request {
                return Err(denied());
            }
            return self.verify_source();
        }
        self.check_native_save(&target.instance, target.generation)
    }

    pub(in crate::session) fn expire_desktop_editors(&mut self) {
        if self.managed.is_none() || self.package_path.is_none() {
            return;
        }
        self.editors.expire_requests(None);
        self.editors.history.clear();
        if let Some(pipe) = &mut self.editors.desktop {
            pipe.expire_bindings(&mut (&mut self.hosts, &mut self.ara));
        }
        if let Some(project) = &self.doc.project {
            for (_, _, _, device) in project.plugin_devices() {
                let id = &device.instance_id;
                if let Some(generation) = self.hosts.running_generation(id)
                    && self.hosts.auto_save_enabled(id, generation)
                {
                    let _ = self.hosts.set_auto_save(id, generation, false);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::plugins::PluginFormat;
    use std::sync::Arc;

    fn target() -> Target {
        Target {
            format: PluginFormat::Vst3,
            revision: 8,
            instance: "fx".into(),
            generation: 3,
            module_id: "module".into(),
            class_id: "demo".into(),
            fingerprint: "a".repeat(64),
        }
    }

    #[test]
    fn editor_reconnect_requires_the_same_live_child_workspace_and_pinned_device() {
        let child = Arc::new(());
        let process = Arc::downgrade(&child);
        let scope = EditorScope::simulated("first");
        let t = target();
        let origin = |connection| EditorOrigin {
            desktop: EditorDesktop {
                pid: 17,
                connection,
            },
            process: process.clone(),
            scope: scope.clone(),
            package: "song.veltopack".into(),
            workspace: "checkout/project.velto".into(),
            track: "keys".into(),
            slot: "a".into(),
            device: PluginDevice {
                instance_id: t.instance.clone(),
                class_id: t.class_id.clone(),
                format: t.format,
                fingerprint: Some(t.fingerprint.clone()),
                bypassed: false,
            },
        };
        let first = origin(1);
        assert!(first.matches(&origin(2), &t));
        assert!(!first.matches(&origin(1), &t));
        let replacement = Arc::new(());
        let mut other = origin(2);
        other.process = Arc::downgrade(&replacement);
        assert!(!first.matches(&other, &t), "PID reuse");
        let changes: [fn(&mut EditorOrigin<()>); 10] = [
            |o: &mut EditorOrigin<()>| o.desktop.pid += 1,
            |o: &mut EditorOrigin<()>| o.scope = EditorScope::simulated("other"),
            |o: &mut EditorOrigin<()>| o.package = "copy.veltopack".into(),
            |o: &mut EditorOrigin<()>| o.workspace = "other/project.velto".into(),
            |o: &mut EditorOrigin<()>| o.track = "bass".into(),
            |o: &mut EditorOrigin<()>| o.slot = "b".into(),
            |o: &mut EditorOrigin<()>| o.device.fingerprint = None,
            |o: &mut EditorOrigin<()>| o.device.class_id = "other".into(),
            |o: &mut EditorOrigin<()>| o.device.instance_id = "second".into(),
            |o: &mut EditorOrigin<()>| o.device.bypassed = true,
        ];
        for change in changes {
            let mut changed = origin(2);
            change(&mut changed);
            assert!(!first.matches(&changed, &t));
        }
        let changed = Target {
            fingerprint: "b".repeat(64),
            ..t.clone()
        };
        assert!(!first.matches(&origin(2), &changed));
        drop(child);
        assert!(!first.matches(&origin(2), &t));
    }

    #[test]
    fn editor_reconnect_expires_pending_and_late_replies_without_rearming_native_access() {
        use super::super::{Editors, Lang, Opening, PluginEditorAction::*, Requester, Ticket};
        let t = target();
        let mut editors = Editors::default();
        let proof = Reopen {
            epoch: 12,
            connection: 5,
        };
        let requester = Requester::Reconnected(proof);
        let ticket = Some(Ticket {
            external: false,
            connection: 5,
            id: 8,
        });
        let begin = |e: &mut Editors| {
            e.request(&t, false, Open, Lang::En, requester, ticket)
                .unwrap();
        };
        begin(&mut editors);
        editors.expire_requests(None);
        editors.expire_requests(Some(12));
        assert!(editors.finish().is_none());
        begin(&mut editors);
        editors.expire_requests(Some(12));
        let (target, grant, _) = editors.finish().unwrap();
        assert_eq!(grant, Grant::Reopen(proof));
        assert!(editors.finish().is_none());
        assert!(editors.deferred(&target));
        assert!(!editors.grants.allows(target.generation, Some(12)));
        assert!(
            editors
                .request(&target, true, EnableAutoSave, Lang::En, requester, None)
                .is_err()
        );
        editors.opening = Some(Opening {
            target,
            grant,
            cancelled: false,
        });
        editors.expire_requests(Some(12));
        assert!(!editors.opening.as_ref().unwrap().cancelled);
        editors.expire_requests(Some(13));
        editors.expire_requests(Some(12));
        assert!(editors.opening.unwrap().cancelled);
        assert!(editors.approved.is_empty());
        assert!(!editors.grants.allows(t.generation, Some(13)));
        assert!(denied().1.contains("Save plug-in state"));
        assert!(denied().1.contains("discard unsaved edits"));
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn cocoa_reopen_requires_local_consent_and_the_original_epoch() {
        use super::super::{Editors, Requester, tests::wait};
        use crate::{api::PluginEditorAction::Open, i18n::Lang};
        let mut t = target();
        t.format = PluginFormat::Clap;
        let proof = Reopen {
            epoch: 12,
            connection: 5,
        };
        let mut editors = Editors::default();
        let begin = |editors: &mut Editors| {
            editors
                .request(
                    &t,
                    false,
                    Open,
                    Lang::En,
                    Requester::Reconnected(proof),
                    None,
                )
                .unwrap();
        };
        begin(&mut editors);
        editors.expire_requests(Some(12));
        assert!(wait(&mut editors).is_none());
        editors.prompt = Some(|_, _, _, _| Some(Grant::Open { shortcuts: false }));
        begin(&mut editors);
        editors.expire_requests(Some(13));
        assert!(wait(&mut editors).is_none());
        begin(&mut editors);
        editors.expire_requests(Some(12));
        assert_eq!(wait(&mut editors), Some((t, Grant::Reopen(proof))));
    }
}
