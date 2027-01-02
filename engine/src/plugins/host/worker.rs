//! Native instances never exist in the engine. Tests replace the entire
//! loader with metadata, including in the spawned test executable.
#[cfg(test)]
use super::{Bindings, Info, PluginFormat};
use super::{CaptureResult, Checkpoint, Device, Gesture, SaveMode};
use crate::plugin_state::{Snapshot, StateRef};

#[cfg(all(test, windows))]
#[path = "worker/surface.rs"]
mod surface;

/// Protected by the worker's existing processing gate. The engine only
/// publishes a request in shared memory and never takes this lock.
#[derive(Default)]
pub(super) struct ProcessingGate {
    handled: u64,
    reactivate: bool,
}

impl ProcessingGate {
    pub(super) fn can_consume(
        &mut self,
        map: &super::shared::Mapping,
        has_vst: bool,
        stop_processors: impl FnOnce(),
    ) -> bool {
        // Acquire the producer's write *before* sampling its reset request.
        // If the queue was empty, a racing first attack must wait for the
        // next poll instead of slipping into an unreset rack.
        let pending = map.pending_input();
        let request = map.stop_request();
        if self.handled != request {
            self.handled = request;
            if !self.reactivate {
                stop_processors();
                self.reactivate = has_vst;
            }
        }
        pending && !self.reactivate && map.healthy()
    }

    // The owner holds the gate until all reactivations have succeeded or
    // the mapping has been faulted. No packet is popped during this handoff.
    pub(super) fn take_reactivation(&mut self) -> bool {
        std::mem::take(&mut self.reactivate)
    }
}

/// Control-thread state only. No plugin bytes or resource paths enter a Block.
pub(super) struct Binding {
    instance: String,
    plugin: String,
    current: Option<StateRef>,
    pending: Option<StateRef>,
    pub(super) initial: Option<Checkpoint>,
    pub(super) enabled: bool,
}

impl Binding {
    // A new device may have no state support. The first inspection still
    // checks sticky native faults. A saved device must prove the exact state.
    pub(super) fn startup_state(
        device: &Device,
        capture: Result<Option<Snapshot>, String>,
    ) -> Result<Option<Snapshot>, String> {
        let Some(saved) = &device.state else {
            return Ok(capture.unwrap_or_default());
        };
        let initial = capture?;
        if !device.state_matches(saved)
            || !initial
                .as_ref()
                .is_some_and(|s| StateRef::capture(&device.plugin_id(), 1, s).as_ref() == Ok(saved))
        {
            return Err("Plugin startup state readback mismatch".into());
        }
        Ok(initial)
    }

    pub(super) fn probe(rack: &mut Rack, devices: &[Device]) -> Result<Vec<Self>, String> {
        let mut bytes = 0;
        devices
            .iter()
            .enumerate()
            .map(|(index, device)| {
                let plugin = device.plugin_id();
                let initial = Self::startup_state(device, rack.capture(index, 0))?;
                let enabled = initial.is_some();
                let initial = initial.filter(|_| device.state.is_none());
                if let Some(s) = &initial {
                    bytes += s.component.len() + s.controller.as_ref().map_or(0, Vec::len);
                    if bytes > 256 * 1024 * 1024 {
                        return Err("Plugin initial snapshots exceed 256 MiB".into());
                    }
                }
                Ok(Self {
                    initial: match initial {
                        Some(s) => Some(Checkpoint {
                            reference: StateRef::capture(&plugin, 1, &s)?,
                            bytes: Some(std::sync::Arc::new(s)),
                        }),
                        None => None,
                    },
                    instance: device.instance.clone(),
                    plugin,
                    current: device.state.clone(),
                    pending: None,
                    enabled,
                })
            })
            .collect()
    }

    fn matches(&self, state: &Snapshot) -> bool {
        match &self.current {
            Some(saved) => StateRef::capture(&self.plugin, 1, state).as_ref() == Ok(saved),
            None => self.initial.as_ref().and_then(|c| c.bytes.as_deref()) == Some(state),
        }
    }

    /// An idle check cannot advance the binding or consume an editor gesture.
    /// Compare both live streams under the processor gate. VST3 mode 2 reads
    /// the live instance only and refuses pending edits. VST2 also needs its
    /// mode 0 raw parameter baseline to detect changes beneath automation.
    pub(super) fn can_release(
        &self,
        rack: &mut Rack,
        index: usize,
        device: &Device,
        expected: &(String, Option<StateRef>),
    ) -> Result<(), &'static str> {
        if !self.enabled || self.instance != expected.0 || self.current != expected.1 {
            return Err("The plugin binding or saved state changed.");
        }
        let mode = if device.format == super::PluginFormat::Vst2 {
            0
        } else {
            2
        };
        let state = rack
            .capture(index, mode)
            .map_err(|_| "Cannot read the live plugin state.")?
            .ok_or("The plugin has a pending edit or no readable snapshot.")?;
        let readback = rack
            .capture(index, 2)
            .map_err(|_| "Cannot verify the plugin state readback.")?
            .ok_or("The plugin state readback is pending or unavailable.")?;
        if readback != state {
            return Err("The plugin state is unstable across two reads.");
        }
        if !self.matches(&state) {
            return Err("The plugin state changed. Save the current sound before closing.");
        }
        Ok(())
    }

    pub(super) fn mapped(
        &self,
        rack: &mut Rack,
        request: super::mapped::Request,
        exclusive: &std::sync::Mutex<ProcessingGate>,
    ) -> Result<super::mapped::Reply, String> {
        let index = request.index;
        if self.instance != request.instance
            || self.current != request.before
            || (request.window.is_none() && !(1..=64).contains(&request.points.len()))
        {
            return Err("Stale or invalid VST3 mapping request".into());
        }
        if let Some(field) = request.window {
            if !field.valid() || !request.points.is_empty() {
                return Err("Invalid editor control lookup".into());
            }
            // UI Automation never enters the processing gate or stages a snapshot.
            let value = rack.window_value(index, &request.version, &field)?;
            if !(field.min..=field.max).contains(&value) {
                return Err("Invalid editor value".into());
            }
            return Ok((vec![(0, value)], None));
        }
        let mut values = Vec::new();
        let mut edits = Vec::new();
        let guard = exclusive.lock().map_err(|_| "Plugin processor failed")?;
        for (id, desired) in request.points {
            if values.iter().any(|&(old, _)| old == id)
                || desired.is_some_and(|n| !self.enabled || !(0.0..=1.0).contains(&n))
            {
                return Err("Invalid or duplicate VST3 parameter".into());
            }
            let value = rack.mapped_value(index, &request.version, id)?;
            values.push((id, value));
            if let Some(n) = desired {
                edits.push((
                    id,
                    if super::same_normalized(n, value) {
                        value
                    } else {
                        n
                    },
                ));
            }
        }
        if edits.is_empty() {
            return Ok((values, None));
        }
        let before = rack.capture(index, 2)?.ok_or("Missing VST3 state")?;
        // Do not pause the live processor for hashing or detached factory work.
        drop(guard);
        if !self.matches(&before) {
            return Err("The live VST3 state differs from the saved revision".into());
        }
        if values == edits {
            return Ok((values, None));
        }
        let state = rack.stage(index, &before, &edits)?;
        let current = {
            let _guard = exclusive.lock().map_err(|_| "Plugin processor failed")?;
            rack.capture(index, 2)?
        };
        if state == before
            || (before.controller.is_some() && state.controller.is_none())
            || current.as_ref() != Some(&before)
        {
            return Err("VST3 parameter staging changed or lost the original state".into());
        }
        Ok((
            values,
            Some(Gesture {
                index,
                instance: self.instance.clone(),
                before: self.current.clone(),
                after: StateRef::capture(&self.plugin, 1, &state)?,
                state: Some(state),
            }),
        ))
    }

    pub(super) fn gesture(
        &mut self,
        rack: &mut Rack,
        index: usize,
        request: Option<SaveMode>,
    ) -> CaptureResult {
        if !self.enabled || self.pending.is_some() {
            return CaptureResult::Pending;
        }
        // Mode 0 also verifies VST3 streams on a detached instance. Read
        // back the live streams under the same processing gate before commit.
        let state = match rack.capture(index, if request.is_some() { 0 } else { 1 }) {
            Ok(Some(state)) => state,
            Ok(None) => return CaptureResult::Pending,
            Err(e) => return CaptureResult::Unreadable(e),
        };
        if request.is_some() {
            match rack.capture(index, 2) {
                Ok(Some(readback)) if readback == state => {}
                Ok(_) => {
                    return CaptureResult::Unreadable("Plugin snapshot readback mismatch".into());
                }
                Err(e) => return CaptureResult::Unreadable(e),
            }
        }
        // Only a manual save may publish an unchanged startup checkpoint.
        // Keep current unset after a no-op so undo can still restore it.
        if request != Some(SaveMode::Manual) && self.matches(&state) {
            return CaptureResult::Unchanged;
        }
        let after = match StateRef::capture(&self.plugin, 1, &state) {
            Ok(reference) => reference,
            Err(e) => return CaptureResult::Unreadable(e),
        };
        let had_controller = self.current.as_ref().map_or_else(
            || {
                self.initial
                    .as_ref()
                    .is_some_and(|c| c.reference.controller.is_some())
            },
            |s| s.controller.is_some(),
        );
        if had_controller && state.controller.is_none() {
            return CaptureResult::Unreadable("VST3 controller state was lost".into());
        }
        // The live editor already changed. Keep using the published preimage
        // until the engine has finished the corresponding project write.
        self.pending = Some(after.clone());
        CaptureResult::Changed(Gesture {
            index,
            instance: self.instance.clone(),
            before: self.current.clone(),
            after,
            state: Some(state),
        })
    }

    pub(super) fn finish_capture(&mut self, edit: &Gesture, commit: bool) -> Result<(), String> {
        if edit.instance != self.instance
            || edit.before != self.current
            || self.pending.as_ref() != Some(&edit.after)
        {
            return Err("Stale plugin capture confirmation".into());
        }
        let pending = self.pending.take();
        if commit {
            self.current = pending;
        }
        Ok(())
    }

    pub(super) fn restore(
        &mut self,
        rack: &mut Rack,
        index: usize,
        instance: &str,
        before: Option<StateRef>,
        after: Option<StateRef>,
        state: Option<Snapshot>,
    ) -> Result<(), String> {
        if !self.enabled
            || self.pending.is_some()
            || self.instance != instance
            || before != self.current
            || after.is_some() != state.is_some()
            || after
                .as_ref()
                .is_some_and(|s| s.plugin != self.plugin || s.version != 1)
            || !rack
                .capture(index, 2)?
                .as_ref()
                .is_some_and(|s| self.matches(s))
        {
            return Err("Stale or unverified plugin state".into());
        }
        let target = state
            .as_ref()
            .or_else(|| self.initial.as_ref().and_then(|c| c.bytes.as_deref()))
            .ok_or("Missing initial plugin state")?;
        rack.restore(index, target)?;
        if rack.capture(index, 2)?.as_ref() != Some(target) {
            return Err("Plugin restore readback mismatch".into());
        }
        self.current = after;
        Ok(())
    }
}

// An approved view can report its full client size before the desktop sends
// any geometry. In that interval it must not take focus or pointer input.
#[derive(Default)]
enum Frame<P> {
    #[default]
    Standalone,
    AwaitingSurface,
    Attached(P),
}

impl<P> Frame<P> {
    fn initial(action: &str) -> Option<Self> {
        match action {
            "open" => Some(Self::Standalone),
            "open_embedded" => Some(Self::AwaitingSurface),
            _ => None,
        }
    }

    fn attached(&self) -> Option<&P> {
        match self {
            Self::Attached(p) => Some(p),
            _ => None,
        }
    }

    fn wait_for_visible(&self, visible: bool) -> bool {
        matches!(self, Self::AwaitingSurface) && !visible
    }

    fn hidden_if(&self, hidden: impl FnOnce(&P) -> bool) -> bool {
        match self {
            Self::Standalone => false,
            Self::AwaitingSurface => true,
            Self::Attached(p) => hidden(p),
        }
    }
}

#[cfg(any(windows, not(test)))]
#[cfg_attr(target_os = "macos", path = "worker/binaries_macos.rs")]
mod binaries;
#[cfg(not(test))]
mod rack;
#[cfg(windows)]
mod texture_policy;
#[cfg(not(test))]
pub(super) use rack::Rack;

#[cfg(test)]
pub(super) struct Rack(Vec<Fixture>);

#[cfg(test)]
enum CaptureFault {
    ReadOnce,
    FailProcessor,
    Latched,
}

#[cfg(test)]
struct Fixture {
    info: Info,
    document: Option<FixtureDocument>,
    placement: Frame<(u32, velto_protocol::editor_surface::EditorSurface)>,
    lose_surface: bool,
    live: Snapshot,
    pending: bool,
    bad_restore: bool,
    editing: bool,
    unstable: bool,
    capture_fault: Option<CaptureFault>,
    stale_controller: bool,
    slow_editor: bool,
    reject_next_open: bool,
}

#[cfg(test)]
struct FixtureDocument {
    _reader: std::sync::Arc<crate::audio::media::ara::Reader>,
    archive: Vec<u8>,
    refuse_once: bool,
}

#[cfg(test)]
impl Rack {
    fn fixture_layout(device: &Device) -> Info {
        let instrument = device.path == "fixture-instrument";
        let (declared_io, (audio_inputs, audio_outputs)) = match device.format {
            PluginFormat::Vst2 => {
                let io = super::DeclaredIo {
                    inputs: if instrument { 0 } else { 7 },
                    outputs: 31,
                };
                (Some(io), io.vst2_buses().unwrap())
            }
            PluginFormat::Vst3 => (None, (if instrument { 0 } else { 3 }, 2)),
            PluginFormat::Auv2 | PluginFormat::Auv3 | PluginFormat::Clap => {
                (None, (u32::from(!instrument), 1))
            }
        };
        Info {
            instrument,
            declared_io,
            audio_inputs,
            audio_outputs,
            ..Default::default()
        }
    }

    pub(super) fn new(
        devices: &[Device],
        states: Vec<Option<Snapshot>>,
        rate: u32,
        offline: bool,
    ) -> Result<Self, String> {
        Self::start(devices, states, rate, offline, None)
    }

    pub(super) fn start(
        devices: &[Device],
        states: Vec<Option<Snapshot>>,
        _: u32,
        offline: bool,
        opened: Option<super::ara::Opened>,
    ) -> Result<Self, String> {
        let mut document = if let Some(opened) = opened {
            let [device] = devices else {
                return Err("Expected one silent ARA fixture.".into());
            };
            if device.path != "fixture-ara" || device.format != PluginFormat::Vst3 {
                return Err("The fixture does not implement ARA roles.".into());
            }
            let p = opened.clip.playback;
            let mut frame = [f32::NAN; 2];
            opened
                .reader
                .read(p.start_frame, 1, &mut frame[..p.channels as usize])?;
            Some(FixtureDocument {
                _reader: opened.reader,
                archive: opened
                    .archive
                    .unwrap_or_else(|| b"silent document".to_vec()),
                refuse_once: false,
            })
        } else {
            None
        };
        if document.is_none()
            && devices
                .iter()
                .any(|d| !matches!(d.path.as_str(), "fixture" | "fixture-instrument"))
        {
            return Err("Only silent fixtures are supported".into());
        }
        Ok(Self(
            states
                .into_iter()
                .zip(devices)
                .map(|(state, device)| Fixture {
                    document: document.take(),
                    placement: Frame::default(),
                    lose_surface: false,
                    info: Info {
                        editor_supported: !offline
                            && match device.format {
                                PluginFormat::Vst2 => device.class_id == "FEED0042",
                                PluginFormat::Clap => device.class_id == "org.example.editor",
                                PluginFormat::Vst3 => true,
                                PluginFormat::Auv2 | PluginFormat::Auv3 => false,
                            },
                        plugin_version: (device.format == PluginFormat::Vst3)
                            .then(|| "1.2.3".into()),
                        latency_frames: 17,
                        parameters: if device.format == PluginFormat::Vst3
                            && state
                                .as_ref()
                                .is_some_and(|s| s.component.starts_with(b"MAP1"))
                        {
                            [42, 43]
                                .map(|id| super::Param {
                                    id,
                                    value: 0.25,
                                    steps: 0,
                                    automatable: true,
                                    declared_automatable: true,
                                    title: format!("Mapped {id}"),
                                })
                                .to_vec()
                        } else {
                            (device.format != PluginFormat::Vst3
                                || state
                                    .as_ref()
                                    .is_some_and(|s| s.component.starts_with(b"LFO")))
                            .then(|| super::Param {
                                id: 42,
                                value: 0.125,
                                steps: 0,
                                automatable: true,
                                declared_automatable: true,
                                title: "Depth".into(),
                            })
                            .into_iter()
                            .collect()
                        },
                        ..Self::fixture_layout(device)
                    },
                    live: state.unwrap_or(Snapshot {
                        component: vec![0, 255, 17],
                        controller: (device.format == PluginFormat::Vst3).then(Vec::new),
                    }),
                    pending: false,
                    bad_restore: false,
                    editing: false,
                    unstable: false,
                    capture_fault: None,
                    stale_controller: false,
                    slow_editor: false,
                    reject_next_open: false,
                })
                .collect(),
        ))
    }
    pub(super) fn has_document(&self) -> bool {
        matches!(self.0.as_slice(), [fixture] if fixture.document.is_some())
    }

    pub(super) fn archive(&mut self) -> Result<Vec<u8>, String> {
        let document = self.0[0].document.as_mut().ok_or("Missing ARA fixture.")?;
        if std::mem::take(&mut document.refuse_once) {
            return Err("Fixture archive unavailable.".into());
        }
        Ok(document.archive.clone())
    }

    pub(super) fn inspect(&mut self) -> Result<Vec<Info>, String> {
        if self
            .0
            .iter()
            .any(|f| matches!(f.capture_fault, Some(CaptureFault::Latched)))
        {
            return Err("Fixture processor failed during capture".into());
        }
        // As in a native handshake, send parameter metadata only at startup.
        let infos = self.0.iter().map(|f| f.info.clone()).collect();
        for fixture in &mut self.0 {
            fixture.info.parameters.clear();
        }
        Ok(infos)
    }
    pub(super) fn fixture_editor(&mut self, index: usize, action: &str) -> Result<bool, String> {
        if let Some(fixture) = self.0.get_mut(index) {
            if action == "reject_next_open" {
                fixture.reject_next_open = true;
                return Ok(true);
            }
            if Frame::<()>::initial(action).is_some()
                && std::mem::take(&mut fixture.reject_next_open)
            {
                return Err("VST3 editor failed during attachment".into());
            }
        }
        Ok(self.editor(index, action))
    }

    pub(super) fn editor(&mut self, index: usize, action: &str) -> bool {
        let Some(f) = self.0.get_mut(index) else {
            return false;
        };
        let status = &mut f.info;
        if let Some(initial) = Frame::initial(action) {
            if !status.editor_supported || status.editor_open {
                return false;
            }
            if std::mem::take(&mut f.slow_editor) {
                std::thread::sleep(std::time::Duration::from_millis(2200));
            }
            f.placement = initial;
            status.editor_open = true;
            status.editor_metrics = Some(velto_protocol::editor_surface::EditorMetrics {
                width: 640,
                height: 480,
                dpi: 96,
                scale: 1.,
                scale_status: velto_protocol::editor_surface::ScaleStatus::Unrequested,
            });
            return true;
        }
        match action {
            "fail_archive" if f.document.is_some() => {
                f.document.as_mut().unwrap().refuse_once = true;
            }
            "slow_editor" => f.slow_editor = true,
            "close" | "destroy" | "dismiss" => {
                f.placement = Frame::default();
                status.editor_open = false;
                status.editor_metrics = None;
                status.editor_focused = false;
            }
            "focus" if status.editor_open && !f.placement.hidden_if(|(_, s)| !s.visible) => {
                status.editor_focused = true;
            }
            "blur" if status.editor_open => status.editor_focused = false,
            "text" if status.editor_focused => status.text_input = true,
            "move" | "silent" if status.editor_open => f.live.component[0] += 1,
            "silent_controller" if status.editor_open => {
                f.live.controller.as_mut().unwrap().push(42);
            }
            "begin" if status.editor_open => f.editing = true,
            "unstable" => f.unstable = true,
            "stable" => f.unstable = false,
            "fail_capture" => f.capture_fault = Some(CaptureFault::ReadOnce),
            "fault_during_capture" => f.capture_fault = Some(CaptureFault::FailProcessor),
            "mapped_silent" if status.editor_open && f.live.component.starts_with(b"MAP1") => {
                f.live.component[4..12].copy_from_slice(&0.625f64.to_le_bytes());
            }
            "move_point" if status.editor_open => {
                // Three (x, y) pairs in percent. Select and drag the middle point.
                let [b'L', b'F', b'O', 0, 0, 50, y, 100, 0, ..] = f.live.component.as_mut_slice()
                else {
                    return false;
                };
                let Some([selection, ..]) = f.live.controller.as_deref_mut() else {
                    return false;
                };
                *y = y.saturating_add(10).min(100);
                *selection = 1;
            }
            "end" if status.editor_open => {
                f.editing = false;
                f.pending = true;
            }
            "bad_restore" => f.bad_restore = true,
            "stale_controller" => f.stale_controller = true,
            _ => return false,
        }
        true
    }
    pub(super) fn place_editor(
        &mut self,
        index: usize,
        desktop_pid: u32,
        surface: Option<velto_protocol::editor_surface::EditorSurface>,
    ) -> Result<(), String> {
        let fixture = self.0.get_mut(index).ok_or("Unknown fixture editor")?;
        if !fixture.info.editor_open
            || !fixture.info.editor_supported
            || desktop_pid == 0
            || surface.is_some_and(|s| !s.ready_for_worker())
        {
            return Err("Invalid fixture editor placement".into());
        }
        fixture.placement = match surface {
            Some(s) if fixture.placement.wait_for_visible(s.visible) => return Ok(()),
            Some(s) => Frame::Attached((desktop_pid, s)),
            None => Frame::Standalone,
        };
        Ok(())
    }
    pub(super) fn fixture_placement(
        &self,
        index: usize,
    ) -> Option<(u32, velto_protocol::editor_surface::EditorSurface)> {
        self.0[index].placement.attached().copied()
    }
    pub(super) fn lose_surface(&mut self, index: usize) {
        self.0[index].lose_surface = true;
    }
    pub(super) fn pump(&mut self, placement_failures: &mut [bool]) {
        for (index, fixture) in self.0.iter_mut().enumerate() {
            if std::mem::take(&mut fixture.lose_surface) && fixture.placement.attached().is_some() {
                fixture.placement = Frame::Standalone;
                placement_failures[index] = true;
            }
        }
    }
    fn window_value(
        &self,
        index: usize,
        version: &str,
        field: &super::mapped::WindowField,
    ) -> Result<f64, String> {
        let info = &self.0[index].info;
        if info.editor_open
            && info.plugin_version.as_deref() == Some(version)
            && field.id == "OutputTrim"
            && field.min == -24.
            && field.max == 24.
        {
            Ok(-6.)
        } else {
            Err("Unknown fixture control or range".into())
        }
    }
    fn mapped_value(&self, index: usize, version: &str, id: u32) -> Result<f64, String> {
        let fixture = &self.0[index];
        if fixture.info.plugin_version.as_deref() != Some(version) || !(42..=43).contains(&id) {
            return Err("Unknown fixture parameter".into());
        }
        if fixture.stale_controller {
            return Ok(0.25);
        }
        let offset = 4 + 8 * (id - 42) as usize;
        let bytes = fixture
            .live
            .component
            .get(offset..offset + 8)
            .ok_or("Missing fixture value")?;
        Ok(f64::from_le_bytes(bytes.try_into().unwrap()))
    }
    fn stage(&self, _: usize, before: &Snapshot, edits: &[(u32, f64)]) -> Result<Snapshot, String> {
        let mut state = before.clone();
        for &(id, value) in edits {
            let offset = 4 + 8 * (id - 42) as usize;
            state.component[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        }
        Ok(state)
    }
    fn capture(&mut self, index: usize, mode: u32) -> Result<Option<Snapshot>, String> {
        let f = &mut self.0[index];
        if mode != 1 && (f.editing || f.pending) {
            return Ok(None);
        }
        if mode == 2 && f.unstable {
            f.live.component[0] ^= 1;
        }
        if mode == 1 && !std::mem::take(&mut f.pending) {
            return Ok(None);
        }
        if let Some(fault) = f.capture_fault.take() {
            if !matches!(fault, CaptureFault::ReadOnce) {
                f.capture_fault = Some(CaptureFault::Latched);
            }
            return Err("Fixture could not read the plugin state".into());
        }
        Ok(Some(f.live.clone()))
    }
    fn restore(&mut self, index: usize, state: &Snapshot) -> Result<(), String> {
        let f = &mut self.0[index];
        f.live = state.clone();
        if f.bad_restore {
            f.live.controller = None;
        }
        Ok(())
    }
    pub(super) fn bindings(&self, _: Option<&Bindings>) {}
}
