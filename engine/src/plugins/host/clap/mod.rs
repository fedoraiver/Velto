//! CLAP main-thread lifecycle in the same isolated worker as VST3.
//! The rack owns the DLL until every instance and processing handle is gone.
mod abi;
mod buffers;
mod gui;
#[cfg(windows)]
pub(super) use gui::pump_messages;
mod ports;
mod process;
#[cfg(windows)]
mod reuse;
mod state;

use super::{Buses, Info, Param, shared::FRAMES};
use crate::{
    plugin_state::Snapshot,
    plugins::clap::{Module, instance_role},
};
use abi::*;
use buffers::Buffers;
use ports::{AudioInputs, NoteTarget};
pub(super) use process::Processor;
use std::{
    ffi::{CStr, c_char, c_void},
    ptr::null,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use velto_protocol::plugins::PluginRole;
#[cfg(windows)]
use {reuse::Editor, std::time::Instant};

#[derive(Default)]
struct Requests {
    restart: Arc<AtomicBool>,
    ports_fixed: AtomicBool,
    callback: AtomicBool,
    view: gui::Requests,
}
unsafe extern "C" fn dialects(_: *const Host) -> u32 {
    ports::DIALECTS
}
unsafe extern "C" fn rescan_notes(host: *const Host, flags: u32) {
    // Initialization and state restore precede our full port scan. Once it
    // starts, only name changes leave the selected event address intact.
    // SAFETY: the boxed request flags live through plugin.destroy.
    let requests = unsafe { &*(*host).host_data.cast::<Requests>() };
    if flags & !(ffi::CLAP_NOTE_PORTS_RESCAN_NAMES as u32) != 0
        && requests.ports_fixed.load(Ordering::Acquire)
    {
        requests.restart.store(true, Ordering::Release);
    }
}
static NOTE_PORTS: HostNotePorts = HostNotePorts {
    supported_dialects: Some(dialects),
    rescan: Some(rescan_notes),
};
unsafe extern "C" fn extension(_: *const Host, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return null();
    }
    // SAFETY: CLAP supplies a terminated extension ID.
    let id = unsafe { CStr::from_ptr(id) };
    if id == ffi::CLAP_EXT_GUI {
        return gui::host();
    }
    if id == ffi::CLAP_EXT_NOTE_PORTS {
        (&raw const NOTE_PORTS).cast()
    } else {
        null()
    }
}
unsafe extern "C" fn restart(host: *const Host) {
    // SAFETY: the boxed host and request flags live through plugin.destroy.
    let requests = unsafe { &*(*host).host_data.cast::<Requests>() };
    requests.restart.store(true, Ordering::Release);
}
unsafe extern "C" fn callback(host: *const Host) {
    // SAFETY: host_data is the stable allocation owned by the instance.
    unsafe {
        (*(*host).host_data.cast::<Requests>())
            .callback
            .store(true, Ordering::Release);
    }
}
unsafe extern "C" fn request_process(_: *const Host) {
    // Every submitted fragment runs, including after CLAP_PROCESS_SLEEP.
    // A plugin cannot start the transport or open a device.
}

struct Range {
    id: u32,
    min: f64,
    max: f64,
    stepped: bool,
    automatable: bool,
}

pub(super) struct Instance {
    handle: Handle,
    _host: Box<Host>,
    requests: Box<Requests>,
    gui: Option<gui::Api>,
    #[cfg(windows)]
    frame: Editor<gui::Frame>,
    #[cfg(target_os = "macos")]
    frame: Option<gui::Frame>,
    active: bool,
    stage: usize,
    audio_inputs: u32,
    audio_outputs: u32,
    notes: Option<NoteTarget>,
    buffers: Option<Buffers>,
    params: Vec<Param>,
    ranges: Vec<Range>,
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.frame = Default::default();
        // SAFETY: main thread, after joining the only processor thread.
        unsafe {
            let plugin = &*self.handle;
            if self.active {
                (plugin.deactivate.unwrap())(self.handle);
            }
            if let Some(destroy) = plugin.destroy {
                destroy(self.handle);
            }
        }
    }
}

impl Instance {
    // SAFETY: T must be the interface corresponding to the static extension ID.
    unsafe fn extension<T>(&self, id: &CStr) -> Option<&T> {
        unsafe {
            ((*self.handle).get_extension.unwrap())(self.handle, id.as_ptr())
                .cast::<T>()
                .as_ref()
        }
    }

    pub(super) fn create(
        module: &Module,
        id: &str,
        rate: u32,
        stage: usize,
        offline: bool,
        state: Option<&Snapshot>,
        buses: Buses,
    ) -> Result<Self, String> {
        // Re-read the pinned factory's declaration. A placement hint alone
        // cannot decide whether this processor may receive track notes.
        let factory_role = module
            .scan()?
            .classes
            .into_iter()
            .find(|class| class.cid == id)
            .ok_or("Missing selected CLAP descriptor")?
            .role;
        let requests = Box::<Requests>::default();
        let host = Box::new(Host {
            clap_version: ffi::VERSION,
            host_data: (&raw const *requests).cast_mut().cast(),
            name: c"Velto".as_ptr(),
            vendor: c"Velto".as_ptr(),
            url: c"https://github.com/fedoraiver/Velto".as_ptr(),
            version: concat!(env!("CARGO_PKG_VERSION"), "\0").as_ptr().cast(),
            get_extension: Some(extension),
            request_restart: Some(restart),
            request_process: Some(request_process),
            request_callback: Some(callback),
        });
        // SAFETY: the owning rack retains the module and this instance retains
        // both allocations past destroy. Creation and activation are main-thread.
        unsafe {
            let handle: Handle = module.create(id, (&raw const *host).cast())?.cast();
            let plugin = &*handle;
            let mut instance = Self {
                handle,
                _host: host,
                requests,
                gui: None,
                frame: Default::default(),
                active: false,
                stage,
                audio_inputs: 0,
                audio_outputs: 0,
                notes: None,
                buffers: None,
                params: vec![],
                ranges: vec![],
            };
            if plugin.destroy.is_none()
                || plugin.activate.is_none()
                || plugin.deactivate.is_none()
                || plugin.start_processing.is_none()
                || plugin.stop_processing.is_none()
                || plugin.process.is_none()
                || plugin.get_extension.is_none()
                || plugin.on_main_thread.is_none()
                || plugin.reset.is_none()
            {
                return Err("Invalid CLAP instance or mismatched descriptor".into());
            }
            let role = instance_role(plugin.desc.cast(), id)
                .ok_or("Invalid CLAP instance or mismatched descriptor")?;
            let init = velto_protocol::editor_timeline::span(
                velto_protocol::editor_timeline::Stage::VendorInit,
            );
            if !(plugin.init.ok_or("Missing CLAP init")?)(handle) {
                return Err("CLAP plugin initialization failed".into());
            }
            init.finish(true);
            if let Some(render) = instance.extension::<Render>(ffi::CLAP_EXT_RENDER) {
                let mode = if offline {
                    ffi::CLAP_RENDER_OFFLINE
                } else {
                    ffi::CLAP_RENDER_REALTIME
                };
                if (offline
                    && render
                        .has_hard_realtime_requirement
                        .is_none_or(|hard| hard(handle)))
                    || !render.set.is_some_and(|set| set(handle, mode as i32))
                {
                    return Err("CLAP plugin rejected the requested rendering mode".into());
                }
            } else if offline {
                return Err("Offline CLAP processing requires explicit clap.render support".into());
            }
            if let Some(snapshot) = state {
                let restore = velto_protocol::editor_timeline::span(
                    velto_protocol::editor_timeline::Stage::PresetRestore,
                );
                instance.restore(snapshot)?;
                restore.finish(true);
            }
            instance.check_ports(buses, factory_role, role)?;
            if !offline {
                instance.gui = instance
                    .extension::<gui::Api>(ffi::CLAP_EXT_GUI)
                    .copied()
                    .filter(|api| api.supported(handle));
            }
            instance.parameters()?;
            if !(plugin.activate.unwrap())(handle, f64::from(rate), 1, FRAMES as u32) {
                return Err("CLAP activation failed".into());
            }
            instance.active = true;
            Ok(instance)
        }
    }

    fn check_ports(
        &mut self,
        buses: Buses,
        factory_role: PluginRole,
        role: PluginRole,
    ) -> Result<(), String> {
        self.requests.ports_fixed.store(true, Ordering::Release);
        // SAFETY: only on the main thread while inactive. The plugin writes
        // fixed-size port records, all borrowed strings stay inside this call.
        unsafe {
            let audio = self
                .extension::<AudioPorts>(ffi::CLAP_EXT_AUDIO_PORTS)
                .ok_or("Missing CLAP audio ports")?;
            let count = audio.count.ok_or("Missing CLAP audio port count")?;
            let get = audio
                .get
                .ok_or("Missing CLAP audio port descriptor callback")?;
            let inputs =
                AudioInputs::classify(count(self.handle, true), factory_role, role, self.stage)?;
            let outputs = count(self.handle, false);
            let instrument = inputs.is_instrument();
            let notes = if let Some(api) = self.extension::<NotePorts>(ffi::CLAP_EXT_NOTE_PORTS) {
                let count = api.count.ok_or("Missing CLAP note port count")?;
                let get = api
                    .get
                    .ok_or("Missing CLAP note port descriptor callback")?;
                NoteTarget::select(
                    instrument,
                    count(self.handle, true),
                    count(self.handle, false),
                    |index| {
                        let mut port: NotePort = std::mem::zeroed();
                        if !get(self.handle, index, true, &mut port) {
                            return Err(format!("Cannot read CLAP note input {index}"));
                        }
                        Ok(port)
                    },
                )?
            } else if instrument {
                return Err("CLAP instrument has no note input".into());
            } else {
                None
            };
            let buffers = Buffers::new(inputs, outputs, buses, |input, index| {
                let mut port: AudioPort = std::mem::zeroed();
                if !get(self.handle, index, input, &mut port) {
                    let side = ports::direction(input);
                    return Err(format!("Cannot read CLAP {side} port {index}"));
                }
                let kind = if port.port_type.is_null() {
                    c""
                } else {
                    CStr::from_ptr(port.port_type)
                };
                port.validate(input, index, kind)
            })?;
            self.audio_inputs = inputs.routed();
            self.audio_outputs = outputs;
            self.notes = notes;
            self.buffers = Some(buffers);
            Ok(())
        }
    }

    fn parameters(&mut self) -> Result<(), String> {
        let mut params = vec![];
        let mut ranges = vec![];
        // SAFETY: main-thread extension calls copy each descriptor and startup
        // value before activation. The processor never retains a plugin cookie.
        unsafe {
            let Some(api) = self.extension::<Params>(ffi::CLAP_EXT_PARAMS) else {
                return Ok(());
            };
            let count = (api.count.ok_or("Missing CLAP parameter count")?)(self.handle);
            if count > 4096 {
                return Err("CLAP parameter count exceeds 4096".into());
            }
            for i in 0..count {
                let mut p: ParamInfo = std::mem::zeroed();
                let mut value = 0.;
                if !api.get_info.is_some_and(|get| get(self.handle, i, &mut p))
                    || p.id == ffi::CLAP_INVALID_ID
                    || !api
                        .get_value
                        .is_some_and(|get| get(self.handle, p.id, &mut value))
                    || !(p.max_value - p.min_value).is_finite()
                    || p.min_value >= p.max_value
                    || !(p.min_value..=p.max_value).contains(&p.default_value)
                    || !(p.min_value..=p.max_value).contains(&value)
                {
                    return Err(format!("Invalid CLAP parameter at index {i}"));
                }
                let (min, max) = (p.min_value, p.max_value);
                let stepped = p.flags & ffi::CLAP_PARAM_IS_STEPPED as u32 != 0;
                if stepped
                    && (min.fract() != 0. || max.fract() != 0. || max - min > u32::MAX as f64)
                {
                    return Err("Unsupported stepped CLAP range".into());
                }
                // C char may be signed. Keep the read bounded to this inline array.
                let bytes = p.name.map(|b| b as u8);
                let title = std::str::from_utf8(bytes.split(|&b| b == 0).next().unwrap())
                    .map_err(|_| "Invalid CLAP parameter name")?
                    .to_owned();
                let declared_automatable = p.flags & ffi::CLAP_PARAM_IS_AUTOMATABLE as u32 != 0;
                let automatable = declared_automatable
                    && p.flags & (ffi::CLAP_PARAM_IS_HIDDEN | ffi::CLAP_PARAM_IS_READONLY) as u32
                        == 0;
                params.push(Param {
                    id: p.id,
                    title,
                    declared_automatable,
                    value: (value - min) / (max - min),
                    steps: if stepped { (max - min) as u32 } else { 0 },
                    automatable,
                });
                ranges.push(Range {
                    id: p.id,
                    min,
                    max,
                    stepped,
                    automatable,
                });
            }
        }
        ranges.sort_unstable_by_key(|r| r.id);
        if ranges.windows(2).any(|r| r[0].id == r[1].id) {
            return Err("Duplicate CLAP parameter IDs".into());
        }
        self.params = params;
        self.ranges = ranges;
        Ok(())
    }
}

#[cfg(windows)]
impl Instance {
    pub(super) fn editor_window(&self) -> *mut std::ffi::c_void {
        self.frame
            .as_ref()
            .map_or(std::ptr::null_mut(), gui::Frame::window)
    }

    pub(super) fn scale_editor(
        &mut self,
        dpi: u32,
        zoom: f32,
    ) -> velto_protocol::editor_surface::ScaleStatus {
        self.frame.as_mut().map_or(
            velto_protocol::editor_surface::ScaleStatus::Error,
            |frame| frame.scale_editor(dpi, zoom),
        )
    }

    pub(super) fn fit_editor(&mut self, width: u32, height: u32) -> bool {
        self.frame
            .as_mut()
            .is_some_and(|frame| frame.fit(width, height))
    }
}

impl Instance {
    #[cfg(target_os = "macos")]
    pub(super) fn window(&self) -> Option<&super::cocoa::Window> {
        Some(&self.frame.as_ref()?.window)
    }

    #[cfg(windows)]
    pub(super) fn hide_editor(&mut self) {
        self.frame.close(Instant::now(), gui::Frame::hide);
    }

    pub(super) fn editor(&mut self, action: &str) -> bool {
        match action {
            #[cfg(target_os = "macos")]
            "open" => {
                if self.frame.is_some() {
                    return false;
                }
                self.frame = self
                    .gui
                    .and_then(|api| gui::Frame::open(api, self.handle, &self.requests.view));
                self.frame.is_some()
            }
            #[cfg(windows)]
            "open" => self.frame.open(Instant::now(), gui::Frame::resume, || {
                gui::Frame::open(self.gui?, self.handle, &self.requests.view)
            }),
            "close" => {
                let open = self.frame.as_ref().is_some();
                self.frame = Default::default();
                open
            }
            "focus" => self.frame.as_ref().is_some_and(gui::Frame::focus),
            _ => false,
        }
    }
}

impl Instance {
    pub(super) fn pump(&mut self) {
        if self.frame.as_mut().is_some_and(|f| !f.refresh()) {
            self.frame = Default::default();
        }
        #[cfg(windows)]
        if matches!(self.frame, Editor::Hidden(..)) {
            self.frame.expire(Instant::now(), gui::Frame::parked);
        }
        if self.requests.callback.swap(false, Ordering::AcqRel) {
            // SAFETY: deferred to the worker's owning main thread.
            unsafe {
                ((*self.handle).on_main_thread.unwrap())(self.handle);
            }
        }
    }

    pub(super) fn inspect(&mut self) -> Result<Info, String> {
        if self.requests.restart.load(Ordering::Acquire) {
            return Err("CLAP configuration changed. Request a new launch.".into());
        }
        // SAFETY: active, on the main thread. The worker rejects changes
        // to latency or tail after the initial handshake.
        unsafe {
            let latency_frames = match self.extension::<Latency>(ffi::CLAP_EXT_LATENCY) {
                Some(api) => {
                    (api.get.ok_or("Missing CLAP latency callback")?)(self.handle) as usize
                }
                None => 0,
            };
            let tail = match self.extension::<Tail>(ffi::CLAP_EXT_TAIL) {
                Some(api) => (api.get.ok_or("Missing CLAP tail callback")?)(self.handle),
                None => 0,
            };
            let focused = self.frame.as_ref().is_some_and(gui::Frame::focused);
            Ok(Info {
                editor_supported: self.gui.is_some(),
                editor_open: self.frame.as_ref().is_some(),
                editor_focused: focused,
                // No CLAP frame key forwarding. The plug-in owns its text input.
                text_input: focused,
                audio_inputs: self.audio_inputs,
                audio_outputs: self.audio_outputs,
                instrument: self.notes.is_some(),
                latency_frames,
                tail_frames: if tail >= i32::MAX as u32 {
                    u32::MAX
                } else {
                    tail
                },
                parameters: std::mem::take(&mut self.params),
                ..Default::default()
            })
        }
    }

    pub(super) fn processor(&mut self) -> Processor {
        Processor::new(
            self.handle,
            self.stage,
            self.notes,
            self.buffers
                .take()
                .expect("one processor per CLAP instance"),
            std::mem::take(&mut self.ranges),
            self.requests.restart.clone(),
        )
    }
}
