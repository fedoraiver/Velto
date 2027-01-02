//! One ordered rack per process. A mixed chain shares the same mapping,
// generation, approval, control thread and failure boundary.
#[cfg(windows)]
#[path = "capture.rs"]
mod capture;
#[cfg_attr(windows, path = "placement.rs")]
#[cfg_attr(target_os = "macos", path = "cocoa_placement.rs")]
mod placement;
#[cfg(windows)]
#[path = "relay.rs"]
mod relay;
#[cfg(windows)]
#[path = "surface.rs"]
mod surface;

use super::binaries::{Binaries, Binary};
use crate::{
    plugin_state::Snapshot,
    plugins::{
        clap::Module,
        host::{Bindings, Device, Info, PluginFormat, clap, native, shared::Packet, vst2},
    },
};
use std::{collections::HashMap, path::PathBuf};
use velto_protocol::editor_timeline::{Stage, Trace};

#[cfg(target_os = "macos")]
use super::super::audio_unit;
enum Instance {
    #[cfg(target_os = "macos")]
    AudioUnit(audio_unit::Instance),
    Vst2(vst2::Instance),
    Vst3(native::Instance),
    Clap(clap::Instance),
}

impl Instance {
    fn editor(&mut self, action: &str) -> Result<(), String> {
        let (format, accepted) = match self {
            #[cfg(target_os = "macos")]
            Self::AudioUnit(_) => return Err("Audio Unit native editors are unavailable.".into()),
            Self::Vst2(i) => ("VST2", i.editor(action)),
            #[cfg(windows)]
            Self::Vst3(i) => return i.editor(action),
            #[cfg(target_os = "macos")]
            Self::Vst3(_) => return Err("The VST3 bridge has no verified Cocoa editor.".into()),
            Self::Clap(i) => ("CLAP", i.editor(action)),
        };
        accepted
            .then_some(())
            .ok_or_else(|| format!("{format} editor declined the {action} request."))
    }
}

pub(in super::super) enum Processor {
    #[cfg(target_os = "macos")]
    AudioUnit(audio_unit::Processor),
    Vst2(vst2::Processor),
    Vst3(native::Processor),
    Clap(clap::Processor),
}
impl Processor {
    pub(in super::super) fn ready(&mut self) -> bool {
        match self {
            #[cfg(target_os = "macos")]
            Self::AudioUnit(p) => p.ready(),
            Self::Vst3(p) => p.ready(),
            _ => true,
        }
    }

    pub(in super::super) fn process(&mut self, packet: &mut Packet) -> bool {
        let start = std::time::Instant::now();
        let ok = match self {
            Self::Vst2(p) => p.process(packet),
            Self::Vst3(p) => p.process(packet),
            Self::Clap(p) => p.process(packet),
            #[cfg(target_os = "macos")]
            Self::AudioUnit(p) => p.process(packet),
        };
        packet.timings.push(start.elapsed());
        ok
    }

    pub(in super::super) fn stop(&mut self) {
        match self {
            Self::Vst2(p) => p.stop(),
            Self::Vst3(p) => p.stop(),
            Self::Clap(p) => p.stop(),
            #[cfg(target_os = "macos")]
            Self::AudioUnit(p) => p.stop(),
        }
    }

    pub(in super::super) fn stop_sounds(&mut self) {
        match self {
            Self::Vst2(p) => p.stop_sounds(),
            // ABI 9 stops processing on the worker. A failed stop latches
            // a bridge fault checked before the owner can reactivate it.
            Self::Vst3(p) => p.stop(),
            Self::Clap(p) => p.stop_sounds(),
            #[cfg(target_os = "macos")]
            Self::AudioUnit(p) => p.stop_sounds(),
        }
    }
}

pub(in super::super) struct Rack {
    // Drop instances before unloading their DLLs and releasing file locks.
    instances: Vec<Instance>,
    ids: Vec<String>,
    placements: Vec<placement::Placement>,
    pending_mounts: HashMap<usize, Trace>,
    modules: HashMap<PathBuf, Module>,
    bridge: Option<native::Bridge>,
    binaries: Vec<Binary>,
}

impl Drop for Rack {
    fn drop(&mut self) {
        // Stop and pipe loss can bypass the explicit editor close command.
        // Cancel only through still-owned frames, before instances drop.
        if !std::thread::panicking() {
            for (placement, instance) in self.placements.iter_mut().zip(&self.instances) {
                placement.before_close(instance);
            }
        }
    }
}

impl Rack {
    // This part only reads and pins files. Loading a DLL, initializing COM
    // objects and restoring state all stay on the original control thread.
    pub(in super::super) fn verify(devices: &[Device]) -> Result<Binaries<'_>, String> {
        Binaries::verify(devices)
    }

    pub(in super::super) fn start(
        devices: &[Device],
        states: Vec<Option<Snapshot>>,
        rate: u32,
        offline: bool,
        binaries: Binaries<'_>,
        document: Option<super::super::ara::Opened>,
    ) -> Result<Self, String> {
        #[cfg(windows)]
        let (binaries, _parents) = binaries.bind(devices)?;
        #[cfg(target_os = "macos")]
        let binaries = binaries.bind(devices)?;
        if states.len() != devices.len() {
            return Err("Plugin startup state count mismatch".into());
        }
        let bridge = devices
            .iter()
            .any(|d| d.format == PluginFormat::Vst3)
            .then(native::Bridge::load)
            .transpose()?;
        let mut rack = Self {
            instances: vec![],
            ids: devices.iter().map(|d| d.instance.clone()).collect(),
            placements: devices
                .iter()
                .map(|_| placement::Placement::default())
                .collect(),
            modules: HashMap::new(),
            pending_mounts: HashMap::new(),
            bridge,
            binaries,
        };
        if let Some(opened) = document {
            let ([device], [binary], [state]) =
                (devices, rack.binaries.as_slice(), states.as_slice())
            else {
                return Err("An ARA worker must own exactly one VST3 companion.".into());
            };
            binary.before_load(device)?;
            #[cfg(target_os = "macos")]
            let file = binary.vst3_bundle()?;
            #[cfg(windows)]
            let file = &binary.path;
            let instance = rack
                .bridge
                .as_ref()
                .ok_or("ARA requires VST3.")?
                .create_ara(file, device, rate, offline, state.as_ref(), opened)
                .map_err(|e| format!("{}: {e}", device.instance))?;
            #[cfg(windows)]
            binary.loaded_vst3()?;
            #[cfg(target_os = "macos")]
            binary.file.check(std::path::Path::new(&device.path))?;
            rack.instances.push(Instance::Vst3(instance));
            return Ok(rack);
        }
        for ((device, binary), state) in devices.iter().zip(&rack.binaries).zip(states) {
            let stage = rack.instances.len();
            binary.before_load(device)?;
            let file = &binary.path;
            let trace = Trace::current().slot(stage);
            // Several ABIs combine initialization, state and activation in
            // one call. Only report a separate restore when observed inside.
            let create = trace.span(if state.is_some() {
                Stage::CreateWithState
            } else {
                Stage::CreateInstance
            });
            let instance = match device.format {
                #[cfg(target_os = "macos")]
                PluginFormat::Auv2 | PluginFormat::Auv3 => Instance::AudioUnit(
                    trace
                        .scope(|| {
                            audio_unit::Instance::create(
                                device,
                                rate,
                                stage,
                                offline,
                                state.as_ref(),
                            )
                        })
                        .map_err(|e| format!("{}: {e}", device.instance))?,
                ),
                #[cfg(windows)]
                PluginFormat::Auv2 | PluginFormat::Auv3 => {
                    return Err("Audio Units require the macOS arm64 host.".into());
                }
                PluginFormat::Vst2 => Instance::Vst2(
                    trace
                        .scope(|| {
                            vst2::Instance::create(
                                file,
                                &binary.file,
                                device,
                                rate,
                                stage,
                                offline,
                                state.as_ref(),
                                |library| binary.verify_library(library),
                            )
                        })
                        .map_err(|e| format!("{}: {e}", device.instance))?,
                ),
                PluginFormat::Vst3 => {
                    #[cfg(target_os = "macos")]
                    let file = binary.vst3_bundle()?;
                    let instance = rack
                        .bridge
                        .as_ref()
                        .unwrap()
                        .create(file, device, rate, stage, offline, state.as_ref())
                        .map_err(|e| format!("{}: {e}", device.instance))?;
                    #[cfg(windows)]
                    binary.loaded_vst3()?;
                    Instance::Vst3(instance)
                }
                PluginFormat::Clap => {
                    use std::collections::hash_map::Entry;
                    let module = match rack.modules.entry(file.clone()) {
                        Entry::Occupied(entry) => entry.into_mut(),
                        Entry::Vacant(entry) => {
                            let module = Module::open(
                                std::path::Path::new(&device.path),
                                entry.key(),
                                |library| binary.verify_library(library),
                            )?;
                            entry.insert(module)
                        }
                    };
                    Instance::Clap(
                        trace
                            .scope(|| {
                                clap::Instance::create(
                                    module,
                                    &device.class_id,
                                    rate,
                                    stage,
                                    offline,
                                    state.as_ref(),
                                    device.buses.clone(),
                                )
                            })
                            .map_err(|e| format!("{}: {e}", device.instance))?,
                    )
                }
            };
            #[cfg(target_os = "macos")]
            binary.before_load(device)?;
            create.finish(true);
            rack.instances.push(instance);
        }
        Ok(rack)
    }

    // Only called on the control thread while the processor gate is held.
    pub(in super::super) fn service(
        &mut self,
        gate: &mut super::ProcessingGate,
        map: &super::super::shared::Mapping,
    ) {
        let reactivate = gate.take_reactivation();
        for (index, instance) in self.instances.iter_mut().enumerate() {
            let ok = match instance {
                Instance::Vst2(v) if reactivate => v.reactivate(),
                Instance::Vst3(v) if reactivate => v.reactivate(),
                Instance::Vst3(v) => {
                    v.service();
                    true
                }
                _ => true,
            };
            if !ok {
                map.processor_failed(index);
                return;
            }
        }
    }

    pub(in super::super) fn inspect(&mut self) -> Result<Vec<Info>, String> {
        self.instances
            .iter_mut()
            .enumerate()
            .map(|(index, instance)| {
                let info = match instance {
                    Instance::Vst2(v) => v.inspect(),
                    Instance::Vst3(v) => {
                        v.inspect().map_err(|e| format!("{}: {e}", self.ids[index]))
                    }
                    Instance::Clap(v) => v.inspect(),
                    #[cfg(target_os = "macos")]
                    Instance::AudioUnit(v) => v.inspect(),
                }?;
                let info = {
                    let mut info = info;
                    if info.editor_open {
                        info.editor_metrics = self.placements[index].metrics(instance);
                    }
                    info
                };
                #[cfg(target_os = "macos")]
                if (matches!(instance, Instance::Vst3(_)) && info.reports_editor())
                    || (info.editor_open && info.editor_metrics.is_none())
                {
                    return Err("Unexpected editor state in the macOS insert worker.".into());
                }
                Ok(info)
            })
            .collect()
    }

    pub(in super::super) fn processors(&mut self) -> Vec<Processor> {
        self.instances
            .iter_mut()
            .map(|i| match i {
                Instance::Vst2(v) => Processor::Vst2(v.processor()),
                Instance::Vst3(v) => Processor::Vst3(v.processor()),
                Instance::Clap(v) => Processor::Clap(v.processor()),
                #[cfg(target_os = "macos")]
                Instance::AudioUnit(v) => Processor::AudioUnit(v.processor()),
            })
            .collect()
    }

    pub(in super::super) fn editor(&mut self, index: usize, action: &str) -> Result<bool, String> {
        let instance = self
            .instances
            .get_mut(index)
            .ok_or("Unknown plugin instance.")?;
        let placement = &mut self.placements[index];
        if let Some(initial) = placement::Placement::initial(action) {
            if placement::frame(instance).is_some() {
                return Err("The plugin editor is already open.".into());
            }
            let trace = Trace::current();
            let open = trace.span(Stage::VendorOpen);
            instance.editor("open")?;
            open.finish(true);
            // All formats construct an invisible frame. Only the worker
            // decides when the measured client can be shown.
            let check = trace.span(Stage::FrameCheck);
            let presented = initial.present(instance);
            check.finish(presented);
            if !presented {
                let reason = if placement::frame(instance).is_none() {
                    "The worker could not verify the new editor frame."
                } else {
                    "The worker could not show the separate editor window."
                };
                return match instance.editor("close") {
                    Ok(()) => Err(reason.into()),
                    Err(error) => Err(format!("{reason} {error}")),
                };
            }
            *placement = initial;
            if trace.enabled() && action == "open_embedded" {
                self.pending_mounts.insert(index, trace);
            }
            return Ok(true);
        }
        if matches!(action, "close" | "destroy") {
            self.pending_mounts.remove(&index);
            if action == "destroy" {
                placement.before_close(instance);
                return instance.editor("close").map(|()| true);
            }
            return placement.close(instance).map(|()| true);
        } else if action == "focus" {
            if placement.hidden() {
                return Err("The hidden plugin editor cannot receive focus.".into());
            }
            // Keyboard focus stays in the texture widget, never the cloaked frame.
            if placement.attached().is_some() {
                return Ok(true);
            }
        } else {
            return Err("Unknown plugin editor action.".into());
        }
        instance.editor(action)?;
        Ok(true)
    }

    pub(in super::super) fn place_editor(
        &mut self,
        index: usize,
        desktop_pid: u32,
        surface: Option<velto_protocol::editor_surface::EditorSurface>,
    ) -> Result<(), String> {
        let instance = self
            .instances
            .get_mut(index)
            .ok_or("Unknown plugin instance")?;
        // Record only the first visible stream of this exact open. Moving or
        // resizing an attached editor must not inflate the launch samples.
        let mount = if !self.pending_mounts.is_empty()
            && surface
                .as_ref()
                .is_some_and(|s| s.visible && s.stream.is_some())
        {
            self.pending_mounts
                .remove(&index)
                .map(|t| t.span(Stage::Mount))
        } else {
            None
        };
        let result = self.placements[index]
            .place(instance, desktop_pid, surface)
            .map_err(str::to_owned);
        if let Some(mount) = mount {
            mount.finish(result.is_ok() && self.placements[index].attached().is_some());
        }
        result
    }

    #[cfg(windows)]
    pub(in super::super) fn instrument_frame(&self) -> Option<*mut std::ffi::c_void> {
        if self.placements.first()?.hidden() {
            return None;
        }
        placement::frame(self.instances.first()?)
    }

    pub(in super::super) fn pump(&mut self, placement_failures: &mut [bool]) {
        #[cfg(target_os = "macos")]
        {
            crate::plugins::macos::cf::pump();
            super::super::cocoa::pump();
        }
        #[cfg(windows)]
        if let Some(bridge) = &self.bridge {
            bridge.pump();
        } else {
            clap::pump_messages();
        }
        for (index, (instance, placement)) in self
            .instances
            .iter_mut()
            .zip(&mut self.placements)
            .enumerate()
        {
            match instance {
                Instance::Vst2(i) => i.pump(),
                Instance::Clap(i) => i.pump(),
                Instance::Vst3(_) => {}
                #[cfg(target_os = "macos")]
                Instance::AudioUnit(_) => {}
            }
            // Owner moves, minimize and native close can occur between IPC calls.
            // A lost surface only revokes placement, never the running processor.
            if placement.refresh(instance).is_err() {
                placement_failures[index] = true;
            }
        }
    }

    pub(super) fn capture(&self, index: usize, mode: u32) -> Result<Option<Snapshot>, String> {
        match &self.instances[index] {
            Instance::Vst2(v) => v.capture(mode),
            Instance::Vst3(v) => v
                .capture(mode)
                .map_err(|e| format!("{}: {e}", self.ids[index])),
            Instance::Clap(v) => v.capture(mode),
            #[cfg(target_os = "macos")]
            Instance::AudioUnit(v) => v.capture(mode),
        }
    }

    pub(in super::super) fn has_document(&self) -> bool {
        matches!(self.instances.as_slice(), [Instance::Vst3(v)] if v.has_document())
    }

    pub(in super::super) fn archive(&self) -> Result<Vec<u8>, String> {
        let [Instance::Vst3(instance)] = self.instances.as_slice() else {
            return Err("Expected a single ARA companion.".into());
        };
        instance.archive()
    }

    pub(super) fn restore(&mut self, index: usize, state: &Snapshot) -> Result<(), String> {
        match &mut self.instances[index] {
            Instance::Vst2(v) => v.restore(state),
            Instance::Vst3(v) => v
                .restore(state)
                .map_err(|e| format!("{}: {e}", self.ids[index])),
            Instance::Clap(v) => v.restore(state),
            #[cfg(target_os = "macos")]
            Instance::AudioUnit(v) => v.restore(state),
        }
    }

    pub(super) fn window_value(
        &self,
        index: usize,
        version: &str,
        field: &super::super::mapped::WindowField,
    ) -> Result<f64, String> {
        match &self.instances[index] {
            Instance::Vst3(v) => v.window_value(version, field),
            _ => Err("Expected a VST3 editor".into()),
        }
    }

    pub(super) fn mapped_value(&self, index: usize, version: &str, id: u32) -> Result<f64, String> {
        match &self.instances[index] {
            Instance::Vst3(v) => v.mapped_value(version, id),
            _ => Err("Expected a VST3 instance".into()),
        }
    }

    pub(super) fn stage(
        &self,
        index: usize,
        state: &Snapshot,
        edits: &[(u32, f64)],
    ) -> Result<Snapshot, String> {
        match &self.instances[index] {
            Instance::Vst3(v) => v.stage(state, edits),
            _ => Err("Expected a VST3 instance".into()),
        }
    }

    pub(in super::super) fn bindings(&self, map: Option<&Bindings>) {
        for (index, instance) in self.instances.iter().enumerate() {
            if let Instance::Vst3(v) = instance {
                v.bindings(map.filter(|m| m.index == index));
            }
        }
    }
}
