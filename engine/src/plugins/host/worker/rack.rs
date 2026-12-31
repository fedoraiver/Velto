//! One ordered rack per process. A mixed chain shares the same mapping,
// generation, approval, control thread and failure boundary.
#[cfg(windows)]
#[path = "capture.rs"]
mod capture;
#[cfg(windows)]
#[path = "placement.rs"]
mod placement;
#[cfg(windows)]
#[path = "relay.rs"]
mod relay;
#[cfg(windows)]
#[path = "surface.rs"]
mod surface;

use crate::{
    plugin_state::Snapshot,
    plugins::{
        clap::Module,
        discovery,
        host::{Bindings, Device, Info, PluginFormat, clap, native, shared::Packet, vst2},
    },
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

enum Instance {
    Vst2(vst2::Instance),
    Vst3(native::Instance),
    Clap(clap::Instance),
}

#[cfg(windows)]
impl Instance {
    fn editor(&mut self, action: &str) -> Result<(), String> {
        let (format, accepted) = match self {
            Self::Vst2(i) => ("VST2", i.editor(action)),
            Self::Vst3(i) => return i.editor(action),
            Self::Clap(i) => ("CLAP", i.editor(action)),
        };
        accepted
            .then_some(())
            .ok_or_else(|| format!("{format} editor declined the {action} request."))
    }
}

pub(in super::super) enum Processor {
    Vst2(vst2::Processor),
    Vst3(native::Processor),
    Clap(clap::Processor),
}
impl Processor {
    pub(in super::super) fn ready(&mut self) -> bool {
        match self {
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
        };
        packet.timings.push(start.elapsed());
        ok
    }

    pub(in super::super) fn stop(&mut self) {
        match self {
            Self::Vst2(p) => p.stop(),
            Self::Vst3(p) => p.stop(),
            Self::Clap(p) => p.stop(),
        }
    }
}

pub(in super::super) struct Rack {
    // Drop instances before unloading their DLLs and releasing file locks.
    instances: Vec<Instance>,
    ids: Vec<String>,
    #[cfg(windows)]
    placements: Vec<placement::Placement>,
    modules: HashMap<PathBuf, Module>,
    bridge: Option<native::Bridge>,
    _locks: Vec<discovery::Pin>,
}

pub(in super::super) struct Binaries {
    paths: Vec<PathBuf>,
    locks: Vec<discovery::Pin>,
}

#[cfg(windows)]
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
    pub(in super::super) fn verify(devices: &[Device]) -> Result<Binaries, String> {
        let mut locks = vec![];
        let mut paths = vec![];
        for device in devices {
            let path = Path::new(&device.path);
            if discovery::module_format(path)? != device.format
                || discovery::module_id(&device.path) != device.module_id
            {
                return Err("Invalid module path or format".into());
            }
            let (binary, lock, hash) = discovery::open_binary(path).map_err(|e| e.to_string())?;
            if hash != device.fingerprint {
                return Err("Plugin binary changed after approval".into());
            }
            locks.push(lock);
            paths.push(binary);
        }
        Ok(Binaries { paths, locks })
    }

    pub(in super::super) fn start(
        devices: &[Device],
        states: Vec<Option<Snapshot>>,
        rate: u32,
        offline: bool,
        binaries: Binaries,
        #[cfg(windows)] document: Option<super::super::ara::Opened>,
    ) -> Result<Self, String> {
        let Binaries { paths, locks } = binaries;
        let bridge = devices
            .iter()
            .any(|d| d.format == PluginFormat::Vst3)
            .then(native::Bridge::load)
            .transpose()?;
        let mut rack = Self {
            instances: vec![],
            ids: devices.iter().map(|d| d.instance.clone()).collect(),
            #[cfg(windows)]
            placements: devices
                .iter()
                .map(|_| placement::Placement::default())
                .collect(),
            modules: HashMap::new(),
            bridge,
            _locks: locks,
        };
        #[cfg(windows)]
        if let Some(opened) = document {
            let ([device], [file], [state]) = (devices, paths.as_slice(), states.as_slice()) else {
                return Err("An ARA worker must own exactly one VST3 companion.".into());
            };
            let instance = rack
                .bridge
                .as_ref()
                .ok_or("ARA requires VST3.")?
                .create_ara(file, device, rate, offline, state.as_ref(), opened)
                .map_err(|e| format!("{}: {e}", device.instance))?;
            rack.instances.push(Instance::Vst3(instance));
            return Ok(rack);
        }
        for ((device, file), state) in devices.iter().zip(paths).zip(states) {
            let stage = rack.instances.len();
            #[cfg(target_os = "macos")]
            rack._locks[stage].check(Path::new(&device.path))?;
            let instance = match device.format {
                PluginFormat::Vst2 => Instance::Vst2(
                    vst2::Instance::create(
                        &file,
                        &rack._locks[stage],
                        device,
                        rate,
                        stage,
                        offline,
                        state.as_ref(),
                    )
                    .map_err(|e| format!("{}: {e}", device.instance))?,
                ),
                PluginFormat::Vst3 => {
                    #[cfg(target_os = "macos")]
                    let file = rack.verified_bundle(stage, device, &file)?;
                    Instance::Vst3(
                        rack.bridge
                            .as_ref()
                            .unwrap()
                            .create(&file, device, rate, stage, offline, state.as_ref())
                            .map_err(|e| format!("{}: {e}", device.instance))?,
                    )
                }
                PluginFormat::Clap => {
                    use std::collections::hash_map::Entry;
                    let module = match rack.modules.entry(file) {
                        Entry::Occupied(entry) => entry.into_mut(),
                        Entry::Vacant(entry) => {
                            let module = Module::open(Path::new(&device.path), entry.key())?;
                            entry.insert(module)
                        }
                    };
                    Instance::Clap(
                        clap::Instance::create(
                            module,
                            &device.class_id,
                            rate,
                            stage,
                            offline,
                            state.as_ref(),
                            device.buses.clone(),
                        )
                        .map_err(|e| format!("{}: {e}", device.instance))?,
                    )
                }
            };
            #[cfg(target_os = "macos")]
            rack._locks[stage].check(Path::new(&device.path))?;
            rack.instances.push(instance);
        }
        Ok(rack)
    }

    #[cfg(target_os = "macos")]
    fn verified_bundle<'a>(
        &self,
        stage: usize,
        device: &'a Device,
        binary: &Path,
    ) -> Result<&'a Path, String> {
        let bundle = Path::new(&device.path);
        crate::plugins::macos::cf::bundle(bundle, binary).map_err(|e| e.to_string())?;
        self._locks[stage].check(bundle)?;
        Ok(bundle)
    }

    // Only called on the control thread while the processor gate is held.
    pub(in super::super) fn service(&mut self) {
        for instance in &mut self.instances {
            if let Instance::Vst3(v) = instance {
                v.service();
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
                }?;
                #[cfg(windows)]
                let info = {
                    let mut info = info;
                    if info.editor_open {
                        info.editor_metrics = self.placements[index].metrics(instance);
                    }
                    info
                };
                #[cfg(target_os = "macos")]
                if info.reports_editor() {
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
            })
            .collect()
    }

    #[cfg(windows)]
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
            instance.editor("open")?;
            // All formats construct an invisible frame. Only the worker
            // decides when the measured client can be shown.
            if !initial.present(instance) {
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
            return Ok(true);
        }
        if action == "close" {
            // Release captured input while the instance still owns the frame.
            placement.before_close(instance);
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

    #[cfg(windows)]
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
        self.placements[index]
            .place(instance, desktop_pid, surface)
            .map_err(str::to_owned)
    }

    #[cfg(windows)]
    pub(in super::super) fn instrument_frame(&self) -> Option<*mut std::ffi::c_void> {
        if self.placements.first()?.hidden() {
            return None;
        }
        placement::frame(self.instances.first()?)
    }

    #[cfg(windows)]
    pub(in super::super) fn pump(&mut self, placement_failures: &mut [bool]) {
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
            }
            // Owner moves, minimize and native close can occur between IPC calls.
            // A lost surface only revokes placement, never the running processor.
            if placement.refresh(instance).is_err() {
                placement_failures[index] = true;
            }
        }
    }

    #[cfg(target_os = "macos")]
    pub(in super::super) fn editor(&mut self, _: usize, _: &str) -> Result<bool, String> {
        Err("Native plug-in editors are unavailable on macOS.".into())
    }

    #[cfg(target_os = "macos")]
    pub(in super::super) fn place_editor(
        &mut self,
        _: usize,
        _: u32,
        _: Option<velto_protocol::editor_surface::EditorSurface>,
    ) -> Result<(), String> {
        Err("Native plug-in editors are unavailable on macOS.".into())
    }

    #[cfg(target_os = "macos")]
    pub(in super::super) fn pump(&mut self, _: &mut [bool]) {
        // Even without a view, a CLAP plug-in can request a main-thread callback.
        crate::plugins::macos::cf::pump();
        for instance in &mut self.instances {
            if let Instance::Clap(plugin) = instance {
                plugin.pump();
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
        }
    }

    pub(in super::super) fn has_document(&self) -> bool {
        #[cfg(windows)]
        {
            matches!(self.instances.as_slice(), [Instance::Vst3(v)] if v.has_document())
        }
        #[cfg(target_os = "macos")]
        {
            false
        }
    }

    #[cfg(target_os = "macos")]
    pub(in super::super) fn archive(&self) -> Result<Vec<u8>, String> {
        Err("ARA hosting is unavailable on this platform.".into())
    }

    #[cfg(windows)]
    pub(in super::super) fn archive(&self) -> Result<Vec<u8>, String> {
        let [Instance::Vst3(instance)] = self.instances.as_slice() else {
            return Err("Expected a single ARA companion.".into());
        };
        instance.archive()
    }

    pub(super) fn restore(&self, index: usize, state: &Snapshot) -> Result<(), String> {
        match &self.instances[index] {
            Instance::Vst2(v) => v.restore(state),
            Instance::Vst3(v) => v
                .restore(state)
                .map_err(|e| format!("{}: {e}", self.ids[index])),
            Instance::Clap(v) => v.restore(state),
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
