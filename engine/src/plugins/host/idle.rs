//! The desktop can request a read-only check. Only the last-client path
//! may release workers, and it must obtain fresh evidence for every group.
use super::{Chain, Hosts, Index, Project, Store};
use std::collections::BTreeSet;

/// Read each reference once per attempt. A broken resource prevents engine
/// exit but does not keep a different, independently verified worker alive.
pub(super) struct IdleReferences<'a> {
    project: &'a Project,
    index: &'a Index,
    unreadable: BTreeSet<&'a str>,
}

impl<'a> IdleReferences<'a> {
    fn new(project: &'a Project, index: &'a Index, store: &Store) -> Self {
        let unreadable = index
            .iter()
            .filter(|(_, reference)| reference.load(store).is_err())
            .map(|(instance, _)| instance.as_str())
            .collect();
        Self {
            project,
            index,
            unreadable,
        }
    }

    pub(super) fn verify(&self, chain: &Chain) -> Result<(), String> {
        let track = self.project.tracks.iter().find(|t| t.id == chain.track);
        for device in &chain.devices {
            if !track
                .and_then(|t| t.inserts.get(device.position))
                .is_some_and(|slot| device.matches_slot(slot, self.index))
                || device
                    .state
                    .as_ref()
                    .is_some_and(|s| !device.state_matches(s))
                || self.unreadable.contains(device.instance.as_str())
            {
                return Err(format!(
                    "{} [stage=reference] Plugin placement or saved state could not be verified.",
                    device.instance
                ));
            }
        }
        Ok(())
    }
}

impl Hosts {
    pub(crate) fn needs_idle_check(&self) -> bool {
        self.has_live_groups() || !self.failed.is_empty() || self.idle_release_busy()
    }

    /// A worker already sent Stop owns no usable devices. Its exit is still
    /// required, but it cannot prevent the other groups from making progress.
    pub(crate) fn idle_release_busy(&self) -> bool {
        self.launch_pending() || self.offline.is_some()
    }

    pub(crate) fn verify_idle_references(
        &self,
        project: &Project,
        index: &Index,
        store: &Store,
    ) -> Result<(), String> {
        if !self.needs_idle_check() {
            return Ok(());
        }
        let references = IdleReferences::new(project, index, store);
        if let Some(instance) = references.unreadable.first() {
            return Err(format!(
                "{instance} [stage=reference] Cannot read the saved plugin state."
            ));
        }
        for group in &self.groups {
            references.verify(&group.chain)?;
        }
        for failed in &self.failed {
            references.verify(&failed.chain)?;
        }
        Ok(())
    }

    /// A current saved reference can replace an identical checkpoint. A
    /// different startup snapshot can still be needed for undo after restart.
    fn check_recovery(&self) -> Result<(), String> {
        for failed in &self.failed {
            let devices = &failed.chain.devices;
            if devices.is_empty() || devices.len() != failed.initial.len() {
                return Err(format!(
                    "Plugin group {} [stage=recovery] Incomplete recovery record.",
                    failed.generation
                ));
            }
            for (device, initial) in devices.iter().zip(&failed.initial) {
                if initial
                    .as_ref()
                    .is_some_and(|c| Some(&c.reference) != device.state.as_ref())
                {
                    return Err(format!(
                        "{} [stage=recovery] The startup checkpoint is only in memory.",
                        device.instance
                    ));
                }
                if !device
                    .state
                    .as_ref()
                    .is_some_and(|s| device.state_matches(s))
                {
                    return Err(format!(
                        "{} [stage=recovery] The failed plugin has no verified saved checkpoint.",
                        device.instance
                    ));
                }
            }
        }
        Ok(())
    }

    /// Stopped workers have no state left to save. Their exit receipts are
    /// still required, independently of the checks on other live groups.
    pub(crate) fn pending_exit_reason(&self) -> Option<String> {
        if let Some(exit) = self.retiring.pending().first() {
            return Some(format!(
                "{} [stage=exit] Waiting for the plugin worker to exit.",
                exit.instances[0]
            ));
        }
        self.releasing.first().map(|group| {
            format!(
                "{} [stage=exit] Stop sent. Waiting for the plugin worker to exit.",
                group.chain.devices[0].instance
            )
        })
    }

    #[cfg(test)]
    pub(crate) fn simulate_pending_exit(&self, instance: &str) -> std::sync::mpsc::Sender<()> {
        let (receipt, done) = std::sync::mpsc::channel();
        self.retiring.pending().push(super::PendingExit {
            generation: 1,
            instances: vec![instance.into()],
            done,
        });
        receipt
    }

    /// Session verifies the trusted caller, workspace and resources first.
    /// This check neither grants permission nor commits a save or a shutdown.
    pub(crate) fn check_idle_state(&mut self) -> Result<(), String> {
        if let Some(approval) = &self.approval {
            return Err(format!(
                "{} [stage=approval] Waiting for plugin launch approval.",
                approval.instance
            ));
        }
        if self.offline.is_some() {
            return Err("Plugin hosting [stage=offline] An offline operation is active.".into());
        }
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        self.probe_idle(None)?;
        #[cfg(not(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        )))]
        if !self.groups.is_empty() {
            return Err(super::UNAVAILABLE.into());
        }
        self.check_recovery()
    }

    /// Called only after Session has excluded users and active work. Keep
    /// recovery records intact for a reconnect until the engine actually exits.
    pub(crate) fn release_idle(&mut self, project: &Project, index: &Index, store: &Store) -> bool {
        if !self.needs_idle_check() {
            return true;
        }
        if self.idle_release_busy() || self.has_editor_surfaces() {
            return false;
        }
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        self.reap_idle();
        if self.groups.is_empty() && (!self.releasing.is_empty() || self.check_recovery().is_err())
        {
            return false;
        }
        let references = IdleReferences::new(project, index, store);
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        if !self.groups.is_empty() {
            let _ = self.probe_idle(Some(&references));
            // A new Stop always needs a later exit observation. Groups
            // which refused a check are still in the live set.
            return false;
        }
        !self.has_live_groups()
            && references.unreadable.is_empty()
            && self
                .failed
                .iter()
                .all(|f| references.verify(&f.chain).is_ok())
    }
}
