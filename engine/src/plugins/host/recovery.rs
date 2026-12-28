//! A failed generation retains identities, timing and verified checkpoints.
//! A new process earns admission after a separate prompt and handshake.
use super::{Chain, Fallback, Group, Hosts, Index, Manager, Project};

impl Fallback {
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
                        .is_some_and(|s| {
                            s.plugin == format!("vst3_{}", d.class_id) && s.version == 1
                        })
                })
    }

    fn verify(&self, group: &Group) -> Result<(), String> {
        if self.chain != group.chain
            || !self.has_checkpoint()
            || group.worker.infos.len() != self.initial.len()
            || group
                .worker
                .infos
                .iter()
                .zip(&self.layouts)
                .any(|(i, layout)| (i.audio_inputs, i.audio_outputs) != *layout)
            || group
                .worker
                .infos
                .iter()
                .zip(&self.initial)
                .any(|(info, initial)| {
                    !info.history
                        || info.initial.as_ref().map(|c| &c.reference)
                            != initial.as_ref().map(|c| &c.reference)
                })
        {
            return Err("VST3 restart layout or checkpoint readback mismatch".into());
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
            .ok_or("Unknown or stale failed VST3 generation")?;
        if !f.chain.current(p, states) || !f.has_checkpoint() {
            return Err("No current verified VST3 checkpoint for this group".into());
        }
        // Re-resolve exactly the original membership even if a neighbouring
        // worker was stopped or another slot was appended after the fault.
        for device in &f.chain.devices {
            let resolved = self.resolve(p, states, manager, &device.instance, true)?;
            if resolved.track != f.chain.track
                || resolved.devices.as_slice() != std::slice::from_ref(device)
            {
                return Err("VST3 module, fingerprint, placement or checkpoint changed".into());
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
            .map_or(Ok(()), |f| f.verify(group))
            .and_then(|()| self.plan(p).map(|_| ()));
        if let Err(e) = result {
            self.groups.remove(i);
            if let Some(failed) = previous {
                self.failed.push(failed);
            }
            self.error = Some(e);
        }
    }
}
