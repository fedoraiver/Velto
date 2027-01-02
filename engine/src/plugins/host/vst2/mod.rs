//! Native VST2 in the probe and approved worker only. The caller verifies
//! and locks the binary. Each open owns a native loader reference through close.
// Test workers use the scanner and ABI layout checks only.
#[cfg_attr(test, allow(dead_code))]
mod abi;
mod automation;
mod callback;
#[cfg(not(test))]
#[cfg_attr(target_os = "macos", path = "cocoa.rs")]
mod gui;
mod layout;
mod midi;
mod pins;
#[cfg(not(test))]
mod process;
#[cfg(not(test))]
mod state;
mod time;

use super::{Buses, shared};
#[cfg(not(test))]
use super::{Device, Info, Param};
#[cfg(not(test))]
use crate::plugin_state::Snapshot;
use crate::plugins::{
    diagnostics::{Progress, layout_error},
    discovery::Pin,
    library::Library,
    probe,
};
use abi::*;
use callback::Host;
#[cfg(not(test))]
pub(super) use process::Processor;
use std::{
    path::Path,
    ptr::null_mut,
    sync::{Arc, atomic::Ordering},
};
use velto_protocol::plugins::{DeclaredIo, PluginClass, PluginFormat, PluginRole, ScanStage};

struct Component {
    handle: Handle,
    _library: Library,
    host: Arc<Host>,
    report_unload: bool,
}

impl Drop for Component {
    fn drop(&mut self) {
        self.handle.command(Op::Close, 0, 0);
        // The loader reference drops after this method, while the host is still alive.
        if self.report_unload {
            probe::stage(ScanStage::Unloading);
        }
    }
}

impl Component {
    fn open(
        binary: &Path,
        _pin: &Pin,
        rate: u32,
        buses: Buses,
        offline: bool,
        initializing: impl FnOnce(&Library) -> Result<(), String>,
    ) -> Result<Self, String> {
        let host = Arc::new(Host {
            rate,
            buses,
            offline,
            ..Default::default()
        });
        #[cfg(target_os = "macos")]
        let entry = _pin
            .vst2_entry
            .ok_or("Missing verified macOS VST2 entry point")?;
        let library = Library::open(binary)?;
        #[cfg(windows)]
        let symbol = library
            .get(c"VSTPluginMain")
            .or_else(|| library.get(c"main"));
        #[cfg(target_os = "macos")]
        let symbol = library.get(entry);
        let symbol = symbol.ok_or("Missing VST2 entry point")?;
        // SAFETY: only the probe and approved rack can open a verified image.
        // The component keeps its library loaded through effClose.
        unsafe {
            initializing(&library)?;
            let raw = host.create(std::mem::transmute::<_, Entry>(symbol));
            if raw.is_null() || !raw.is_aligned() || (*raw).magic != i32::from_be_bytes(*b"VstP") {
                return Err("Invalid VST2 effect".into());
            }
            let handle = Handle {
                raw,
                dispatch: (*raw).dispatch.ok_or("Missing VST2 dispatcher")?,
            };
            (*raw).host = Arc::as_ptr(&host);
            let component = Self {
                handle,
                _library: library,
                host,
                report_unload: false,
            };
            handle.command(Op::Open, 0, 0);
            handle.send(Op::SampleRate, 0, 0, null_mut(), rate as f32);
            handle.command(Op::BlockSize, 0, shared::FRAMES as isize);
            if (*raw).id == 0 || handle.command(Op::Category, 0, 0) == 10 {
                return Err(
                    "VST2 requires a nonzero uniqueID and a single non-shell effect".into(),
                );
            }
            Ok(component)
        }
    }

    fn text(&self, op: Op, index: i32) -> String {
        let mut bytes = [0_u8; 256];
        // SAFETY: name requests write a short terminated byte string. Limit
        // even unterminated replies to the storage supplied here.
        unsafe {
            self.handle
                .send(op, index, 0, bytes.as_mut_ptr().cast(), 0.)
        };
        let text = bytes.split(|&b| b == 0).next().unwrap();
        String::from_utf8_lossy(text).trim().to_owned()
    }

    fn id(&self) -> String {
        // SAFETY: the open component retains its effect.
        format!("{:08X}", unsafe { (*self.handle.raw).id })
    }

    fn role(
        &self,
        declare: impl FnOnce(DeclaredIo, PluginRole),
    ) -> Result<(PluginRole, callback::Configuration), String> {
        let raw = self.handle.raw;
        // SAFETY: the control thread owns the effect throughout setup and
        // excludes processing during state I/O. CanDo borrows a terminated name.
        let layout = unsafe { callback::Configuration::read(raw) };
        let role = layout.role(
            || self.handle.command(Op::Category, 0, 0),
            || {
                let reply = unsafe {
                    self.handle.send(
                        Op::CanDo,
                        0,
                        0,
                        c"receiveVstMidiEvent".as_ptr().cast_mut().cast(),
                        0.,
                    )
                };
                (reply, self.host.midi.load(Ordering::Acquire))
            },
            declare,
        )?;
        if unsafe { callback::Configuration::read(raw) } != layout {
            return Err("VST2 configuration changed during capability checks".into());
        }
        Ok((role, layout))
    }

    #[cfg(not(test))]
    fn check_configuration(&self) -> Result<(), String> {
        // SAFETY: setup and state I/O run with processing excluded.
        if unsafe { self.host.configured(self.handle.raw) } {
            Ok(())
        } else {
            Err("VST2 configuration changed. Request a new launch.".into())
        }
    }
}

pub(in super::super) fn scan(
    path: &Path,
    binary: &Path,
    pin: &Pin,
) -> Result<Vec<PluginClass>, String> {
    let mut plugin = Component::open(binary, pin, 48_000, Buses::default(), true, |_| {
        probe::stage(ScanStage::Initializing);
        Ok(())
    })?;
    probe::stage(ScanStage::Enumerating);
    let mut name = plugin.text(Op::Name, 0);
    if name.is_empty() {
        name = plugin.text(Op::Product, 0);
    }
    if name.is_empty() {
        name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
    }
    let mut class = PluginClass {
        plugin_id: String::new(),
        cid: plugin.id(),
        name,
        vendor: plugin.text(Op::Vendor, 0),
        role: PluginRole::Unknown,
    };
    if !crate::plugins::valid(PluginFormat::Vst2, &class) {
        return Err("Invalid VST2 class metadata".into());
    }
    // Record the validated identity and raw declaration before eligibility
    // checks. A rejected layout can be displayed but never becomes a success.
    class.role = plugin
        .role(|io, role| {
            let mut identity = class.clone();
            identity.role = role;
            probe::progress(Progress::Declaration(io, identity));
        })?
        .0;
    if class.cid != plugin.id() {
        return Err("VST2 uniqueID changed during scan".into());
    }
    // Only a fully enumerated probe reports teardown. Preserve the original
    // failure stage on early returns and never write progress from a worker.
    plugin.report_unload = true;
    probe::stage(ScanStage::Closing);
    drop(plugin);
    probe::stage(ScanStage::Finalizing);
    Ok(vec![class])
}

#[cfg(not(test))]
pub(super) struct Instance {
    plugin: Component,
    // The rack takes the prepared storage once, before starting its worker thread.
    pins: std::cell::Cell<Option<pins::Pins>>,
    stage: usize,
    info: Info,
    automatable: Vec<bool>,
    history: automation::ParameterHistory,
    frame: Option<gui::Frame>,
    active: bool,
}

#[cfg(not(test))]
impl Drop for Instance {
    fn drop(&mut self) {
        // The rack joins the sole processor before dropping its instances.
        self.frame.take();
        if self.active {
            self.plugin.handle.command(Op::Mains, 0, 0);
        }
    }
}

#[cfg(not(test))]
impl Instance {
    pub(super) fn create(
        path: &Path,
        pin: &Pin,
        device: &Device,
        rate: u32,
        stage: usize,
        offline: bool,
        state: Option<&Snapshot>,
        verify: impl FnOnce(&Library) -> Result<(), String>,
    ) -> Result<Self, String> {
        if device.format != PluginFormat::Vst2 || stage >= shared::STAGES || rate == 0 {
            return Err("Invalid VST2 setup".into());
        }
        let init = velto_protocol::editor_timeline::span(
            velto_protocol::editor_timeline::Stage::VendorInit,
        );
        let plugin = Component::open(path, pin, rate, device.buses.clone(), offline, verify)?;
        init.finish(true);
        if !plugin.id().eq_ignore_ascii_case(&device.class_id) {
            return Err("VST2 uniqueID differs from the approved class".into());
        }
        let (role, approved) = plugin.role(|_, _| {})?;
        let instrument = role == PluginRole::Instrument;
        if instrument && stage != 0 {
            return Err("A VST2 instrument must be the first processor".into());
        }
        let io = approved.io();
        let (audio_inputs, audio_outputs) = io.vst2_buses().ok_or("Invalid VST2 channel counts")?;
        device
            .buses
            .check(&device.instance, audio_inputs, audio_outputs)?;
        plugin
            .host
            .approved
            .set(approved)
            .map_err(|_| "VST2 configuration already set")?;
        // Fail before restoring state, connecting pins or activating the effect.
        let pins = pins::Pins::new(io)?;
        plugin.check_configuration()?;
        let mut instance = Self {
            plugin,
            pins: std::cell::Cell::new(Some(pins)),
            stage,
            info: Info {
                instrument,
                declared_io: Some(io),
                audio_inputs,
                audio_outputs,
                editor_supported: !offline && approved.flags & EDITOR != 0,
                ..Info::default()
            },
            automatable: vec![],
            history: automation::ParameterHistory::default(),
            frame: None,
            active: false,
        };
        let handle = instance.plugin.handle;
        let raw = handle.raw;
        if let Some(snapshot) = state {
            let restore = velto_protocol::editor_timeline::span(
                velto_protocol::editor_timeline::Stage::PresetRestore,
            );
            instance.restore(snapshot)?;
            restore.finish(true);
        }
        let host = &instance.plugin.host;
        for (output, channels) in [(false, io.inputs), (true, io.outputs)] {
            for channel in 0..channels {
                let op = if output {
                    Op::ConnectOutput
                } else {
                    Op::ConnectInput
                };
                let enabled = host.connected(io, output, channel);
                handle.command(op, channel, isize::from(enabled));
                instance.plugin.check_configuration()?;
            }
        }
        for index in 0..approved.params {
            let declared = handle.command(Op::Automatable, index, 0) > 0;
            let automatable = declared && unsafe { (*raw).set.is_some() };
            let mut title = instance.plugin.text(Op::ParameterName, index);
            if title.is_empty() {
                title = format!("Parameter {index}");
            }
            instance.info.parameters.push(Param {
                id: index as u32,
                title,
                value: f64::from(instance.plugin.value(index)?),
                declared_automatable: declared,
                automatable,
                steps: 0,
            });
            instance.automatable.push(automatable);
        }
        instance.plugin.check_configuration()?;
        handle.command(Op::Mains, 0, 1);
        instance.active = true;
        // SAFETY: activation can update delay. A later layout change retires
        // this worker instead of resizing storage on the processor thread.
        let latency = unsafe { (*raw).latency };
        instance.info.latency_frames =
            usize::try_from(latency).map_err(|_| "Invalid VST2 latency")?;
        host.latency
            .set(latency)
            .map_err(|_| "VST2 latency already set")?;
        instance.plugin.check_configuration()?;
        instance.info.tail_frames = match handle.command(Op::Tail, 0, 0) {
            0 | 1 => 0,
            frames => u32::try_from(frames).unwrap_or(u32::MAX),
        };
        instance.check_role()?;
        Ok(instance)
    }

    fn check_role(&self) -> Result<(), String> {
        self.plugin.check_configuration()?;
        let error = match self.plugin.role(|_, _| {}) {
            Ok((role, _)) if (role == PluginRole::Instrument) == self.info.instrument => {
                return self.plugin.check_configuration();
            }
            Ok(_) => "VST2 instrument role changed. Request a new launch.".into(),
            Err(error) => error,
        };
        self.plugin.host.changed.store(true, Ordering::Release);
        Err(error)
    }

    pub(super) fn inspect(&mut self) -> Result<Info, String> {
        if self.plugin.host.changed.load(Ordering::Acquire) {
            return Err("VST2 configuration changed. Request a new launch.".into());
        }
        {
            self.info.editor_open = self.frame.is_some();
            self.info.editor_focused = self.frame.as_ref().is_some_and(gui::Frame::focused);
            self.info.text_input = self.info.editor_focused;
        }
        let parameters = std::mem::take(&mut self.info.parameters);
        Ok(Info {
            parameters,
            ..self.info.clone()
        })
    }

    pub(super) fn processor(&self) -> Processor {
        Processor::new(self)
    }

    // Mains changes can allocate or call the editor. Keep both on the
    // instance owner, after effStopProcess and before the next start.
    pub(super) fn reactivate(&mut self) -> bool {
        if !self.active || self.plugin.check_configuration().is_err() {
            return false;
        }
        self.plugin.handle.command(Op::Mains, 0, 0);
        self.active = false;
        if self.plugin.host.changed.load(Ordering::Acquire) {
            return false;
        }
        self.plugin.handle.command(Op::Mains, 0, 1);
        self.active = true;
        self.plugin.check_configuration().is_ok()
    }
}

#[cfg(all(windows, not(test)))]
impl Instance {
    pub(super) fn editor_window(&self) -> *mut std::ffi::c_void {
        self.frame.as_ref().map_or(null_mut(), |frame| frame.hwnd)
    }

    pub(super) fn restore_editor_size(&mut self) -> bool {
        self.frame.as_mut().is_some_and(gui::Frame::restore_size)
    }
}

#[cfg(not(test))]
impl Instance {
    #[cfg(target_os = "macos")]
    pub(super) fn window(&self) -> Option<&super::cocoa::Window> {
        Some(&self.frame.as_ref()?.window)
    }

    pub(super) fn editor(&mut self, action: &str) -> bool {
        match action {
            "open" if self.frame.is_none() && self.info.editor_supported => {
                self.frame = gui::Frame::open(&self.plugin);
                self.frame.is_some()
            }
            "open" | "focus" => self.frame.as_ref().is_some_and(gui::Frame::focus),
            "close" => self.frame.take().is_some(),
            _ => false,
        }
    }

    pub(super) fn pump(&mut self) {
        if self.frame.as_mut().is_some_and(|frame| !frame.refresh()) {
            self.frame.take();
        }
    }
}
