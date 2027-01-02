//! A desktop preflight never holds the worker. At last-client exit each
//! verified group may stop independently, with ownership retained until exit.
use super::{Binding, Call, DEADLINE, Device, Duration, Instant, LOAD, Ordering, StateRef};
use crate::plugins::host::{Group, HostError, Hosts, idle::IdleReferences, worker::Rack};
use std::process::{Child, ExitStatus};

#[cfg(test)]
mod tests;

pub(super) fn unchanged(
    rack: &mut Rack,
    devices: &[Device],
    bindings: &[Binding],
    expected: &[(String, Option<StateRef>)],
) -> Result<(), String> {
    if devices.is_empty() || devices.len() != expected.len() || devices.len() != bindings.len() {
        return Err("Plugin group [stage=readback] Incomplete plugin chain.".into());
    }
    for (i, device) in devices.iter().enumerate() {
        bindings[i]
            .can_release(rack, i, device, &expected[i])
            .map_err(|reason| format!("{} [stage=readback] {reason}", device.instance))?;
    }
    Ok(())
}

impl Group {
    fn idle_error(&self, index: usize, stage: &str, reason: &str) -> String {
        let instance = self
            .chain
            .devices
            .get(index)
            .map_or("Plugin group", |d| d.instance.as_str());
        format!("{instance} [stage={stage}] {reason}")
    }

    fn idle_candidate(&self) -> Result<(), String> {
        let w = &self.worker;
        if let Some(i) = w.opening {
            return Err(self.idle_error(i, "editor", "The plugin editor is opening."));
        }
        if !self.ready()
            || w.offline
            || w.fault_requested
            || w.stopping
            || self.chain.devices.len() != w.infos.len()
        {
            return Err(self.idle_error(0, "prepare", "Plugin worker is starting or unavailable."));
        }
        if let Some(gesture) = &w.gesture {
            return Err(self.idle_error(gesture.index, "gesture", "A plugin edit is pending."));
        }
        if w.map.pending_input() {
            return Err(self.idle_error(0, "prepare", "Plugin input is still pending."));
        }
        for (i, device) in self.chain.devices.iter().enumerate() {
            let info = &w.infos[i];
            let save = &w.auto_save[i];
            if !info.history {
                return Err(self.idle_error(i, "snapshot", "Plugin state is unavailable."));
            }
            if info.editor_open && !w.approved_views[i] {
                return Err(self.idle_error(i, "approval", "The open editor is unverified."));
            }
            if w.bindings.is_some() && !info.keys.is_empty() {
                return Err(self.idle_error(i, "editor", "An editor shortcut is pending."));
            }
            if save.blocks_release() || (save.enabled && !self.can_auto_save(i)) {
                return Err(self.idle_error(
                    i,
                    "auto-save",
                    "Editor auto-save is pending or failed.",
                ));
            }
            let reference = device.state.as_ref().or_else(|| {
                info.initial
                    .as_ref()
                    .filter(|c| c.bytes.is_some())
                    .map(|c| &c.reference)
            });
            if !reference.is_some_and(|r| device.state_matches(r)) {
                return Err(self.idle_error(i, "checkpoint", "Missing or invalid plugin state."));
            }
        }
        Ok(())
    }

    fn receive_idle(&mut self, end: Instant, stage: &str) -> Result<(), String> {
        let remaining = end.saturating_duration_since(Instant::now());
        let mut reply =
            self.worker.rx.recv_timeout(remaining).map_err(|_| {
                self.idle_error(0, stage, "Plugin reply timed out or the pipe closed.")
            })?;
        let reason = reply.1.as_mut().ok().and_then(|r| r.release_error.take());
        let accepted = self
            .worker
            .accept_control(reply)
            .map_err(|_| self.idle_error(0, stage, "The plugin reply could not be verified."))?;
        if !accepted {
            return Err(
                reason.unwrap_or_else(|| self.idle_error(0, stage, "Plugin request refused."))
            );
        }
        Ok(())
    }

    fn prepare_release(&mut self, drain: Instant, hold: bool) -> Result<(), String> {
        self.idle_candidate()?;
        self.worker.end_startup();
        // A heartbeat can be in flight on every scheduled attempt. Accept
        // its status but leave gestures and focus loss for Session to handle.
        if self.worker.deadline.is_some() {
            let late = self.worker.preparing_release;
            self.receive_idle(drain, "drain")?;
            if late {
                self.resume();
                return Err(self.idle_error(0, "drain", "A previous release reply arrived late."));
            }
            self.idle_candidate()?;
        }
        let expected = self
            .chain
            .devices
            .iter()
            .map(|d| (d.instance.clone(), d.state.clone()))
            .collect();
        // The caller has a shorter, shared budget. A late reply still
        // belongs to this worker and must be accepted by ordinary polling.
        self.worker
            .send(Call::PrepareRelease { expected, hold }, LOAD)
            .map_err(|_| self.idle_error(0, "prepare", "Cannot send the plugin state check."))
    }

    fn resume(&mut self) {
        let w = &mut self.worker;
        let _ = w.send(Call::Idle(w.bindings.clone()), DEADLINE);
    }

    fn finish_release(&mut self, end: Instant, stop: bool) -> Result<(), String> {
        self.receive_idle(end, "readback")?;
        // A positive reply can also report a newly closed or blurred editor.
        // Release the processing gate on every refusal after a positive vote.
        if let Err(reason) = self.idle_candidate() {
            if stop {
                self.resume();
            }
            return Err(reason);
        }
        if stop {
            let w = &mut self.worker;
            if w.tx.try_send((w.token.clone(), Call::Stop)).is_err() {
                self.resume();
                return Err(self.idle_error(0, "stop", "Cannot send Stop to the plugin worker."));
            }
            w.stopping = true;
            w.map.active.store(false, Ordering::Release);
        }
        Ok(())
    }
}

impl Hosts {
    pub(in super::super) fn probe_idle(
        &mut self,
        release: Option<&IdleReferences<'_>>,
    ) -> Result<(), String> {
        let stop = release.is_some();
        let end = Instant::now() + DEADLINE;
        let drain = if stop {
            Instant::now() + Duration::from_millis(30)
        } else {
            end
        };
        let mut pending = Vec::new();
        let mut result = Ok(());
        for (i, group) in self.groups.iter_mut().enumerate() {
            let ready = release
                .map_or(Ok(()), |r| r.verify(&group.chain))
                .and_then(|()| group.prepare_release(drain, stop));
            match ready {
                Ok(()) => pending.push(i),
                Err(reason) => result = result.and(Err(reason)),
            }
        }
        // Dispatch all requests before waiting. A single deadline bounds
        // the control thread wait independently of the number of workers.
        for i in pending {
            let reply = self.groups[i].finish_release(end, stop);
            result = result.and(reply);
        }
        if stop {
            self.releasing
                .extend(self.groups.extract_if(.., |g| g.worker.stopping));
        }
        result
    }

    pub(in super::super) fn reap_idle(&mut self) -> bool {
        self.reap_exits(Child::try_wait)
    }

    fn reap_exits(
        &mut self,
        mut check: impl FnMut(&mut Child) -> std::io::Result<Option<ExitStatus>>,
    ) -> bool {
        let before = self.releasing.len();
        self.releasing.retain_mut(|group| {
            let Ok(Some(status)) = check(group.worker.child.as_mut().unwrap()) else {
                return true;
            };
            if !status.success() {
                let reason =
                    group.idle_error(0, "exit", &format!("Plugin shutdown failed: {status}"));
                if let Some(fallback) = group.fallback(Some(&reason)) {
                    self.failed.push(fallback);
                }
                self.error = Some(HostError::Other(reason));
            }
            false
        });
        self.releasing.len() != before
    }
}
