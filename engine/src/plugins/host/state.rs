//! A live worker follows the project's existing state references. It owns no
//! project history. Losing a worker must never lose a saved reference.
use super::{Chain, Group, Hosts, Index, PluginFormat, Project, Snapshot, StateRef};
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SaveMode {
    Manual,
    FocusLoss,
    Close,
}

impl SaveMode {
    pub(super) fn allows(self, view: &super::Info) -> bool {
        match self {
            Self::Manual => true,
            Self::FocusLoss => view.editor_open && !view.editor_focused,
            Self::Close => view.editor_open,
        }
    }
}

pub(super) enum CaptureResult {
    Pending,
    Unchanged,
    Changed(super::Gesture),
    Unreadable(String),
}

/// Engine-only consent and observed window transitions. No worker response
/// can enable saving, and a new worker or a reopened view starts disabled.
#[derive(Default)]
pub(super) struct AutoSave {
    pub(super) enabled: bool,
    pub(super) error: Option<String>,
    blur: bool,
}

impl AutoSave {
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    pub(super) fn blocks_release(&self) -> bool {
        self.blur || self.error.is_some()
    }

    pub(super) fn observe(&mut self, previous: &super::Info, current: &super::Info) {
        if !self.enabled {
            return;
        }
        if !current.editor_open {
            self.enabled = false;
            self.blur = false;
            self.error = Some("Editor closed before a final check. Use Save plug-in state to check for unsaved edits.".into());
        } else if current.editor_focused {
            self.blur = false;
        } else if previous.editor_focused {
            self.blur = true;
        }
    }
}

impl Group {
    pub(super) fn can_auto_save(&self, index: usize) -> bool {
        self.chain.devices[index].format == PluginFormat::Vst3
            && self.worker.approved_views[index]
            && self.worker.infos[index].editor_open
            && self.worker.infos[index].history
    }
}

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

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
impl super::ipc::Worker {
    fn finish_capture(&mut self, _: super::Gesture, _: bool) -> Result<(), String> {
        Err(super::UNAVAILABLE.into())
    }
}

impl Hosts {
    pub(super) fn editor_slot(&self, instance: &str, generation: u64) -> Option<(usize, usize)> {
        let group = self
            .groups
            .iter()
            .position(|g| g.generation == generation && g.ready())?;
        let index = self.groups[group]
            .chain
            .devices
            .iter()
            .position(|d| d.instance == instance)?;
        Some((group, index))
    }

    pub(crate) fn can_auto_save(&self, instance: &str, generation: u64) -> bool {
        self.editor_slot(instance, generation)
            .is_some_and(|(g, i)| self.groups[g].can_auto_save(i))
    }

    pub(crate) fn auto_save_enabled(&self, instance: &str, generation: u64) -> bool {
        self.editor_slot(instance, generation)
            .is_some_and(|(g, i)| self.groups[g].worker.auto_save[i].enabled)
    }

    pub(crate) fn set_auto_save(
        &mut self,
        instance: &str,
        generation: u64,
        enabled: bool,
    ) -> Result<(), String> {
        let (group, index) = self
            .editor_slot(instance, generation)
            .ok_or("Stale plugin editor")?;
        let g = &mut self.groups[group];
        if enabled && !g.can_auto_save(index) {
            return Err(
                "Automatic saving requires an approved open VST3 editor with verified state".into(),
            );
        }
        g.worker.auto_save[index] = AutoSave {
            enabled,
            ..Default::default()
        };
        Ok(())
    }

    pub(crate) fn take_editor_blur(&mut self) -> Option<(String, u64)> {
        for group in self.groups.iter_mut().filter(|g| g.ready()) {
            for (index, save) in group.worker.auto_save.iter_mut().enumerate() {
                if std::mem::take(&mut save.blur) {
                    return Some((
                        group.chain.devices[index].instance.clone(),
                        group.generation,
                    ));
                }
            }
        }
        None
    }

    pub(crate) fn report_auto_save(
        &mut self,
        instance: &str,
        generation: u64,
        error: Option<String>,
    ) {
        if let Some((group, index)) = self.editor_slot(instance, generation) {
            self.groups[group].worker.auto_save[index].error = error;
        }
    }

    /// Reserve one verified transition for the session's synchronous write.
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
        let capture = Self::reserve(
            &mut self.pending_capture,
            g,
            gesture,
            project,
            current,
            PluginFormat::Vst3,
        );
        Some((g.generation, capture))
    }

    fn reserve(
        pending: &mut Option<(u64, super::Gesture)>,
        g: &Group,
        mut gesture: super::Gesture,
        project: &Project,
        current: &Index,
        format: PluginFormat,
    ) -> Result<Capture, String> {
        if pending.is_some() || !g.ready() || !g.chain.current(project, current) {
            return Err("Stale plugin gesture".into());
        }
        let d = g
            .chain
            .devices
            .get(gesture.index)
            .ok_or("Unknown plugin slot")?;
        let state = gesture.state.take().ok_or("Missing plugin snapshot")?;
        if d.instance != gesture.instance
            || d.state != gesture.before
            || d.format != format
            || !d.state_matches(&gesture.after)
            || StateRef::capture(&gesture.after.plugin, 1, &state)? != gesture.after
            || (d
                .state
                .as_ref()
                .or_else(|| {
                    g.worker.infos[gesture.index]
                        .initial
                        .as_ref()
                        .map(|c| &c.reference)
                })
                .is_some_and(|s| s.controller.is_some())
                && state.controller.is_none())
        {
            return Err("Plugin gesture identity, version or readback mismatch".into());
        }
        let capture = Capture {
            instance: gesture.instance.clone(),
            reference: gesture.after.clone(),
            state,
        };
        *pending = Some((g.generation, gesture));
        Ok(capture)
    }

    /// The project is durable. A lost acknowledgement must recover from the
    /// published reference, even if the worker still has its old binding.
    pub(crate) fn confirm_capture(&mut self, published: &Index) {
        self.finish_capture(published, true);
    }

    pub(crate) fn cancel_capture(&mut self, original: &Index) {
        self.finish_capture(original, false);
    }

    fn finish_capture(&mut self, current: &Index, commit: bool) {
        let Some((generation, edit)) = self.pending_capture.take() else {
            return;
        };
        let Some(g) = self.groups.iter_mut().find(|g| g.generation == generation) else {
            return;
        };
        let index = edit.index;
        let device = &mut g.chain.devices[index];
        let expected = if commit {
            Some(&edit.after)
        } else {
            edit.before.as_ref()
        };
        let result = if device.instance != edit.instance
            || device.state != edit.before
            || current.get(&device.instance) != expected
        {
            Err("Plugin capture no longer matches the project".into())
        } else {
            g.worker.finish_capture(edit, commit)
        };
        match result {
            Ok(()) if commit => device.state = current.get(&device.instance).cloned(),
            Ok(()) => {}
            Err(reason) => self.retire_state(generation, current, reason),
        }
    }

    pub(crate) fn capture_state(
        &mut self,
        project: &Project,
        current: &Index,
        instance: &str,
        generation: u64,
        mode: SaveMode,
    ) -> Result<Option<Capture>, String> {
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
        // Draining an outstanding status reply can revoke consent or reveal
        // that the view regained focus. Check again before reading any bytes.
        if mode != SaveMode::Manual
            && (!g.can_auto_save(index)
                || !g.worker.auto_save[index].enabled
                || !mode.allows(&g.worker.infos[index]))
        {
            return Err("The approved editor changed before automatic saving".into());
        }
        let capture = match g.worker.capture(index, mode) {
            Ok(CaptureResult::Changed(gesture))
                if mode != SaveMode::Manual
                    && gesture.before.is_none()
                    && g.worker.infos[index]
                        .initial
                        .as_ref()
                        .is_some_and(|c| c.reference == gesture.after) =>
            {
                Err("Automatic capture reported an unchanged initial state as an edit".into())
            }
            Ok(CaptureResult::Changed(gesture)) => Self::reserve(
                &mut self.pending_capture,
                g,
                gesture,
                project,
                current,
                format,
            )
            .map(Some),
            Ok(CaptureResult::Unchanged) => Ok(None),
            Ok(CaptureResult::Unreadable(error)) => return Err(error),
            Ok(CaptureResult::Pending) if !mode.allows(&g.worker.infos[index]) => {
                return Err("Editor closed or regained focus before automatic saving".into());
            }
            Ok(CaptureResult::Pending) => {
                return Err("Finish the pending editor change before saving".into());
            }
            Err(error) => Err(error),
        };
        if let Err(e) = &capture {
            self.retire_state(generation, current, e.clone());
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
            if let Some((generation, edit)) = &self.pending_capture
                && *generation == g.generation
            {
                // The live instance supplied these bytes. Restoring them
                // would overwrite edits made while the project was saving.
                let mut target = g.chain.clone();
                let device = &mut target.devices[edit.index];
                if !g.ready() || device.instance != edit.instance || device.state != edit.before {
                    return Err("The captured plugin changed before publication".into());
                }
                device.state = Some(edit.after.clone());
                if !target.current(project, next) {
                    return Err("The project does not match the captured plugin state".into());
                }
                target.check_size()?;
                continue;
            }
            if !g.ready() || g.chain.current(project, next) {
                continue;
            }
            let mut target = g.chain.clone();
            target.follow(next);
            if !target.current(project, next) {
                continue;
            }
            if g.worker.opening.is_some() {
                return Err("Wait for the pending plugin editor before restoring state".into());
            }
            touched.push(g.generation);
            target.check_size()?;
            for (index, (old, new)) in g.chain.devices.iter().zip(&target.devices).enumerate() {
                if old.state != new.state {
                    if let Err(reason) = g.worker.restore(index, old, new.state.as_ref()) {
                        g.worker.fail_control(&reason);
                        return Err(reason);
                    }
                }
            }
            g.chain = target;
        }
        Ok(())
    }

    pub(crate) fn retire_state(&mut self, generation: u64, original: &Index, error: String) {
        if let Some(g) = self.groups.iter_mut().find(|g| g.generation == generation) {
            g.worker.fail_control(&error);
        }
        self.retire_states(&[generation], original, error);
    }

    pub(crate) fn retire_states(&mut self, touched: &[u64], original: &Index, error: String) {
        // A file error or a later preflight refusal can roll back a single
        // healthy group. Only an identified worker owns a failure.
        let failed = self
            .groups
            .iter()
            .filter(|g| touched.contains(&g.generation))
            .find_map(|g| g.worker.control_error.as_deref().map(|reason| (g, reason)));
        let detail = if let Some((g, reason)) = failed {
            super::Diagnostic::parse(&g.chain, g.generation, reason)
        } else {
            super::Diagnostic::for_state_change(
                self.groups.iter().map(|g| (g.generation, &g.chain)),
                touched,
                &error,
            )
        };
        self.groups.retain_mut(|g| {
            if !touched.contains(&g.generation) {
                return true;
            }
            g.worker.map.fail();
            g.chain.follow(original);
            let owns_failure = detail.as_ref().is_some_and(|d| d.belongs_to(&g.chain));
            if let Some(fallback) = g.fallback(owns_failure.then_some(error.as_str())) {
                self.failed.push(fallback);
            }
            self.missed = self
                .missed
                .saturating_add(g.worker.map.misses.load(Ordering::Relaxed));
            false
        });
        if let Some(detail) = detail {
            detail.remember(&mut self.diagnostics);
        } else {
            self.error = Some(super::HostError::Other(error));
        }
    }
}

#[cfg(all(
    test,
    any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )
))]
impl Hosts {
    pub(crate) fn silent_chain(
        &mut self,
        project: &Project,
        index: &Index,
        path: &std::path::Path,
    ) {
        let track = &project.tracks[0];
        let buses = super::Buses::resolve(project).unwrap();
        let devices: Vec<_> = track
            .inserts
            .iter()
            .enumerate()
            .filter_map(|(position, slot)| {
                let device = slot.device.as_ref()?;
                Some(super::Device {
                    format: device.format,
                    buses: buses
                        .get(device.instance_id.as_str())
                        .cloned()
                        .unwrap_or_default(),
                    instance: device.instance_id.clone(),
                    class_id: device.class_id.clone(),
                    module_id: "fixture".into(),
                    fingerprint: device.fingerprint.clone().unwrap(),
                    path: if project
                        .instrument_parts
                        .iter()
                        .any(|p| p.instance == device.instance_id)
                    {
                        "fixture-instrument"
                    } else {
                        "fixture"
                    }
                    .into(),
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

    pub(crate) fn revoke_silent_view(&mut self, index: usize) {
        self.groups[0].worker.approved_views[index] = false;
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
