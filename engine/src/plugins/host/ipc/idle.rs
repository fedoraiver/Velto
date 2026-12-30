//! Only the last-user exit path can ask every live group to stop together.
//! A refusal leaves the same workers available for an authorized save.
use super::{Binding, Call, DEADLINE, Device, Duration, Instant, LOAD, Ordering, StateRef, thread};
use crate::plugins::host::{Group, HostError, Hosts, worker::Rack};

#[cfg(test)]
mod tests;

pub(super) fn unchanged(
    rack: &mut Rack,
    devices: &[Device],
    bindings: &[Binding],
    expected: &[(String, Option<StateRef>)],
) -> bool {
    !devices.is_empty()
        && devices.len() == expected.len()
        && devices.len() == bindings.len()
        && bindings
            .iter()
            .enumerate()
            .all(|(i, binding)| binding.can_release(rack, i, &devices[i], &expected[i]))
}

impl Group {
    fn idle_candidate(&self) -> bool {
        let w = &self.worker;
        self.ready()
            && !w.offline
            && !w.fault_requested
            && w.opening.is_none()
            && w.can_open()
            && !w.map.pending_input()
            && self.chain.devices.len() == w.infos.len()
            && self.chain.devices.iter().enumerate().all(|(i, device)| {
                let info = &w.infos[i];
                let save = &w.auto_save[i];
                info.history
                    && (!info.editor_open || w.approved_views[i])
                    && (w.bindings.is_none() || info.keys.is_empty())
                    && !save.blocks_release()
                    && (!save.enabled || self.can_auto_save(i))
                    && device.state.as_ref().map_or_else(
                        || {
                            info.initial.as_ref().is_some_and(|c| {
                                c.bytes.is_some() && device.state_matches(&c.reference)
                            })
                        },
                        |s| device.state_matches(s),
                    )
            })
    }

    fn prepare_release(&mut self) -> bool {
        let expected = self
            .chain
            .devices
            .iter()
            .map(|d| (d.instance.clone(), d.state.clone()))
            .collect();
        // Limit the caller's wait separately. A slow readback must still be
        // accepted by normal polling after this release attempt has ended.
        self.worker
            .send(Call::PrepareRelease(expected), LOAD)
            .is_ok()
    }

    fn accept_until(&mut self, end: Instant) -> bool {
        let w = &mut self.worker;
        let remaining = end.saturating_duration_since(Instant::now());
        let Ok(reply) = w.rx.recv_timeout(remaining) else {
            return false;
        };
        w.accept(reply) == Ok(true)
    }

    fn resume(&mut self) {
        // This is the ordinary heartbeat, including its usual gesture and
        // permission checks. A late reply resumes on the next poll instead.
        let w = &mut self.worker;
        let _ = w.send(Call::Idle(w.bindings.clone()), DEADLINE);
    }
}

impl Hosts {
    fn begin_idle_release(&mut self) -> bool {
        if self.has_editor_surfaces()
            || self
                .groups
                .iter()
                .any(|g| !g.ready() || g.worker.opening.is_some())
        {
            return false;
        }
        // A heartbeat can be in flight on every scheduled attempt. Drain
        // it without consuming the resulting gesture or focus-loss event.
        let drain = Instant::now() + Duration::from_millis(30);
        for group in &mut self.groups {
            if group.worker.deadline.is_some() && !group.accept_until(drain) {
                return false;
            }
        }
        if !self.groups.iter().all(Group::idle_candidate) {
            return false;
        }

        // Send all probes before waiting. Even a negative vote must drain
        // the other replies and release every processing gate we acquired.
        let end = Instant::now() + DEADLINE;
        let mut sent = 0;
        for group in &mut self.groups {
            if !group.prepare_release() {
                break;
            }
            sent += 1;
        }
        let mut prepared = Vec::with_capacity(sent);
        for (i, group) in self.groups[..sent].iter_mut().enumerate() {
            if group.accept_until(end) {
                prepared.push(i);
            }
        }
        // The status accompanying a vote can reveal a new focus loss or
        // close. Only the session may consume it and publish a state edit.
        if prepared.len() != self.groups.len() || !self.groups.iter().all(Group::idle_candidate) {
            for i in prepared {
                self.groups[i].resume();
            }
            return false;
        }

        while let Some(mut group) = self.groups.pop() {
            let worker = &mut group.worker;
            if worker
                .tx
                .try_send((worker.token.clone(), Call::Stop))
                .is_err()
            {
                self.groups.push(group);
                for remaining in &mut self.groups {
                    remaining.resume();
                }
                return false;
            }
            worker.stopping = true;
            worker.map.active.store(false, Ordering::Release);
            self.releasing.push(group);
        }
        true
    }

    pub(in crate::plugins::host) fn release_workers(&mut self) -> bool {
        if !self.begin_idle_release() {
            return false;
        }
        // Give fast exits a single shared grace period. Slow destructors
        // continue under engine ownership without falling through to kill.
        let end = Instant::now() + Duration::from_millis(150);
        loop {
            self.reap_idle();
            if self.releasing.is_empty() {
                return !self.has_recovery_state();
            }
            if Instant::now() >= end {
                return false;
            }
            thread::sleep(Duration::from_millis(3));
        }
    }

    pub(in crate::plugins::host) fn reap_idle(&mut self) -> bool {
        let before = self.releasing.len();
        self.releasing.retain_mut(|group| {
            let Ok(Some(status)) = group.worker.child.try_wait() else {
                return true;
            };
            if !status.success() {
                self.error = Some(HostError::Other(format!(
                    "Plugin shutdown failed: {status}"
                )));
                if let Some(fallback) = group.fallback() {
                    self.failed.push(fallback);
                }
            }
            false
        });
        self.releasing.len() != before
    }
}
