//! A live worker follows the project's existing state references. It owns no
//! project history. Losing a worker must never lose a saved reference.
use super::{Chain, Hosts, Index, Project, Snapshot, StateRef};
use std::sync::atomic::Ordering;

impl Chain {
    pub(super) fn follow(&mut self, states: &Index) {
        for d in &mut self.devices {
            d.state = states.get(&d.instance).cloned();
        }
    }

    pub(super) fn check_size(&self) -> Result<(), String> {
        let bytes: usize = self
            .devices
            .iter()
            .filter_map(|d| d.state.as_ref())
            .map(|s| s.component.len() + s.controller.as_ref().map_or(0, |k| k.len()))
            .sum();
        if bytes > 256 * 1024 * 1024 {
            return Err("Plugin chain snapshots exceed 256 MiB".into());
        }
        Ok(())
    }
}

pub(crate) struct Capture {
    pub instance: String,
    pub reference: StateRef,
    pub state: Snapshot,
}

impl Hosts {
    /// Reserve the worker's already verified transition for this save only.
    /// The session retires it against the old index if publication fails.
    pub(crate) fn take_gesture(
        &mut self,
        project: &Project,
        current: &Index,
    ) -> Option<(u64, Result<Capture, String>)> {
        let g = self
            .groups
            .iter_mut()
            .find(|g| g.worker.gesture.is_some())?;
        let gesture = g.worker.gesture.take()?;
        let capture = Self::reserve(g, gesture, project, current, super::PluginFormat::Vst3);
        Some((g.generation, capture))
    }

    fn reserve(
        g: &mut super::Group,
        gesture: super::Gesture,
        project: &Project,
        current: &Index,
        format: super::PluginFormat,
    ) -> Result<Capture, String> {
        if !g.ready() || !g.chain.current(project, current) {
            return Err("Stale plugin gesture".into());
        }
        let d = g
            .chain
            .devices
            .get_mut(gesture.index)
            .ok_or("Unknown plugin slot")?;
        let state = gesture.state.ok_or("Missing plugin snapshot")?;
        if d.instance != gesture.instance
            || d.state != gesture.before
            || d.format != format
            || !d.state_matches(&gesture.after)
            || StateRef::capture(&gesture.after.plugin, 1, &state)? != gesture.after
            || (d.state.as_ref().is_some_and(|s| s.controller.is_some())
                && state.controller.is_none())
        {
            return Err("Plugin gesture identity, version or readback mismatch".into());
        }
        d.state = Some(gesture.after.clone());
        g.chain.check_size()?;
        Ok(Capture {
            instance: gesture.instance,
            reference: gesture.after,
            state,
        })
    }

    pub(crate) fn capture_state(
        &mut self,
        project: &Project,
        current: &Index,
        instance: &str,
        generation: u64,
    ) -> Result<Capture, String> {
        let g = self
            .groups
            .iter_mut()
            .find(|g| g.generation == generation && g.ready() && g.chain.current(project, current))
            .ok_or("Unknown or stale host generation")?;
        let index = g
            .chain
            .devices
            .iter()
            .position(|d| d.instance == instance)
            .ok_or("Explicit capture requires a running plugin instance")?;
        let format = g.chain.devices[index].format;
        if !g.worker.infos[index].history {
            return Err("Plugin state is unavailable".into());
        }
        if !g.worker.ready_to_capture()? {
            return Err("Wait for the pending editor change".into());
        }
        let capture = match g.worker.capture(index) {
            Ok(Some(gesture)) => Self::reserve(g, gesture, project, current, format),
            Ok(None) => return Err("Finish the pending editor change before saving".into()),
            Err(error) => Err(error),
        };
        if let Err(e) = &capture {
            self.retire_states(&[generation], current, e.clone());
        }
        capture
    }

    /// Called after staging resources and before replacing the project.
    /// A changed placement still revokes the grant through normal reconciliation.
    pub(crate) fn restore_states(
        &mut self,
        project: &Project,
        next: &Index,
        touched: &mut Vec<u64>,
    ) -> Result<(), String> {
        for g in &mut self.groups {
            if !g.ready() || g.chain.current(project, next) {
                continue;
            }
            let mut target = g.chain.clone();
            target.follow(next);
            if !target.current(project, next) {
                continue;
            }
            touched.push(g.generation);
            target.check_size()?;
            for (index, (old, new)) in g.chain.devices.iter().zip(&target.devices).enumerate() {
                if old.state != new.state {
                    g.worker.restore(index, old, new.state.as_ref())?;
                }
            }
            g.chain = target;
        }
        Ok(())
    }

    pub(crate) fn retire_states(&mut self, touched: &[u64], original: &Index, error: String) {
        self.error = Some(error);
        self.groups.retain_mut(|g| {
            if !touched.contains(&g.generation) {
                return true;
            }
            g.worker.map.fail();
            g.chain.follow(original);
            if let Some(fallback) = g.fallback() {
                self.failed.push(fallback);
            }
            self.missed = self
                .missed
                .saturating_add(g.worker.map.misses.load(Ordering::Relaxed));
            false
        });
    }
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
impl Hosts {
    pub(crate) fn silent_chain(
        &mut self,
        project: &Project,
        index: &Index,
        path: &std::path::Path,
    ) {
        let track = &project.tracks[0];
        let devices: Vec<_> = track
            .inserts
            .iter()
            .enumerate()
            .filter_map(|(position, slot)| {
                let device = slot.device.as_ref()?;
                Some(super::Device {
                    format: device.format,
                    buses: Default::default(),
                    instance: device.instance_id.clone(),
                    class_id: device.class_id.clone(),
                    module_id: "fixture".into(),
                    fingerprint: device.fingerprint.clone().unwrap(),
                    path: "fixture".into(),
                    slot: slot.id.clone(),
                    position,
                    state: index.get(&device.instance_id).cloned(),
                })
            })
            .collect();
        let worker =
            super::ipc::Worker::start(7, 48000, &devices, super::Store::beside(path)).unwrap();
        self.groups.push(super::Group {
            generation: 7,
            rate: 48000,
            worker,
            chain: Chain {
                track: track.id.clone(),
                devices,
            },
        });
        let until = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while self.busy() {
            assert!(std::time::Instant::now() < until);
            self.poll(project);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(self.error, None);
    }

    pub(crate) fn silent_input(&mut self, index: usize, action: &str) {
        assert!(self.groups[0].worker.editor(index, action).unwrap());
    }

    pub(crate) fn corrupt_gesture(&mut self, fault: &str) {
        let g = self.groups[0].worker.gesture.as_mut().unwrap();
        match fault {
            "instance" => g.instance = "second".into(),
            "version" => g.after.version += 1,
            "before" => g.before = None,
            "bytes" => g.state.as_mut().unwrap().controller = None,
            _ => unreachable!(),
        }
    }
}
