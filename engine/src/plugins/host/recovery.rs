//! A failed generation retains identities, timing and verified checkpoints.
//! A new process needs its own launch authorization and handshake.
use super::{Chain, Fallback, Hosts, Index, Info, Manager, Project};

impl Fallback {
    pub(super) fn with_error(mut self, error: &str) -> Self {
        // A control frame can be much larger than a diagnostic. Bound the
        // retained copy for each failed group, including malformed replies.
        self.error = Some(error.chars().take(2048).collect());
        self
    }

    pub(super) fn has_checkpoint(&self) -> bool {
        self.chain.devices.len() == self.initial.len()
            && self
                .chain
                .devices
                .iter()
                .zip(&self.initial)
                .all(|(d, initial)| {
                    d.state
                        .as_ref()
                        .or(initial
                            .as_ref()
                            .filter(|c| c.bytes.is_some())
                            .map(|c| &c.reference))
                        .is_some_and(|s| d.state_matches(s))
                })
    }

    pub(super) fn verify(&self, chain: &Chain, infos: &[Info]) -> Result<(), String> {
        if &self.chain != chain
            || !self.has_checkpoint()
            || infos.len() != self.initial.len()
            || infos
                .first()
                .is_none_or(|i| i.instrument != self.instrument)
            || infos
                .iter()
                .map(Info::layout)
                .ne(self.layouts.iter().copied())
            || infos.iter().zip(&self.initial).any(|(info, initial)| {
                !info.history
                    || info.initial.as_ref().map(|c| &c.reference)
                        != initial.as_ref().map(|c| &c.reference)
            })
        {
            return Err("Plugin restart layout or checkpoint readback mismatch".into());
        }
        Ok(())
    }
}

impl Hosts {
    pub(super) fn requested_chain(
        &self,
        p: &Project,
        states: &Index,
        manager: &Manager,
        id: &str,
        isolated: bool,
        restart: Option<u64>,
    ) -> Result<Chain, String> {
        let failed = self.failed.iter().find(|f| f.chain.contains(id));
        let Some(generation) = restart else {
            if failed.is_some() {
                return Err("Restart the failed generation or stop it before a new start".into());
            }
            return self.resolve(p, states, manager, id, isolated);
        };
        let f = failed
            .filter(|f| f.generation == generation && !isolated)
            .ok_or("Unknown or stale failed plugin generation")?;
        if !f.chain.current(p, states) || !f.has_checkpoint() {
            return Err("No current verified plugin checkpoint for this group".into());
        }
        // Re-resolve exactly the original membership even if a neighbouring
        // worker was stopped or another slot was appended after the fault.
        for device in &f.chain.devices {
            let resolved = self.resolve(p, states, manager, &device.instance, true)?;
            if resolved.track != f.chain.track
                || resolved.devices.as_slice() != std::slice::from_ref(device)
            {
                return Err("Plugin module, fingerprint, placement or checkpoint changed".into());
            }
        }
        f.chain.check_size()?;
        Ok(f.chain.clone())
    }

    pub(super) fn admit(&mut self, p: &Project, generation: u64) {
        let Some(i) = self.groups.iter().position(|g| g.generation == generation) else {
            return;
        };
        let group = &self.groups[i];
        let previous = self
            .failed
            .iter()
            .position(|f| f.chain == group.chain)
            .map(|n| self.failed.remove(n));
        let result = previous
            .as_ref()
            .map_or(Ok(()), |f| f.verify(&group.chain, &group.worker.infos))
            .and_then(|()| self.plan(p).map(|_| ()));
        if let Err(e) = result {
            self.groups.remove(i);
            if let Some(failed) = previous {
                self.failed.push(failed);
            }
            self.error = Some(super::HostError::Startup(e));
        }
    }
}
