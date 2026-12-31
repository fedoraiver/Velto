//! Worker-only bindings. No SDK object crosses the pipe. The processing
//! thread borrows handles until it joins, then the owner detaches the views.
use super::{
    Bindings, Device, Info, Key, Param, bridge,
    shared::{Block, Bus, Packet},
};
use crate::plugin_state::Snapshot;
use bridge::status::{self, Query, Runtime, Source, Status};
use std::{
    ffi::{CString, c_char, c_void},
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr::null_mut,
};
use windows_sys::Win32::System::LibraryLoader::*;

mod ara;

#[repr(C)]
struct Parameter {
    value: f64,
    id: u32,
    steps: u32,
    automatable: u32,
    title: [u16; 128],
}

#[repr(C)]
struct State {
    data: *const u8,
    size: u32,
}
impl State {
    fn of(data: Option<&Vec<u8>>) -> Self {
        Self {
            data: data.map_or(std::ptr::null(), |d| d.as_ptr()),
            size: data.map_or(0, |d| d.len() as u32),
        }
    }
}

type Handle = *mut c_void;
type Sink = unsafe extern "C" fn(Handle, State, State) -> i32;
#[repr(C)]
struct Api {
    version: u32,
    size: u32,
    block_size: u32,
    status_size: u32,
    create: unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        u32,
        u32,
        u32,
        *const u32,
        u32,
        *const u32,
        u32,
        State,
        State,
        *mut Handle,
    ) -> i32,
    parameter: unsafe extern "C" fn(Handle, i32, *mut Parameter) -> i32,
    inspect: unsafe extern "C" fn(Handle, Query, *mut Status) -> i32,
    editor: unsafe extern "C" fn(Handle, u32) -> i32,
    process: unsafe extern "C" fn(Handle, *mut Block, *mut Bus, u32) -> i32,
    release: unsafe extern "C" fn(Handle),
    pump: unsafe extern "C" fn(),
    capture: unsafe extern "C" fn(Handle, u32, Handle, Sink) -> i32,
    restore: unsafe extern "C" fn(Handle, State, State) -> i32,
    bindings: unsafe extern "C" fn(Handle, u64, *const [u32; 8], u32),
    ready: unsafe extern "C" fn(Handle) -> i32,
}

unsafe extern "C" fn copy_state(context: Handle, component: State, controller: State) -> i32 {
    if component.data.is_null()
        || component.size > 64 * 1024 * 1024
        || controller.size > 64 * 1024 * 1024
        || (controller.data.is_null() && controller.size != 0)
    {
        return -1;
    }
    // SAFETY: the bridge lends both spans to this synchronous sink. capture
    // owns the destination for the duration of the call, including empty spans.
    unsafe {
        let copy = |s: State| std::slice::from_raw_parts(s.data, s.size as usize).to_vec();
        *context.cast::<Option<Snapshot>>() = Some(Snapshot {
            component: copy(component),
            controller: (!controller.data.is_null()).then(|| copy(controller)),
        });
    }
    0
}
const _: () = assert!(size_of::<Api>() == 104 && size_of::<Parameter>() == 280);

#[repr(C)]
struct MappedParameter {
    id: u32,
    index: u32,
    value: f64,
}
type Version = unsafe extern "C" fn(Handle, *mut u8, u32) -> i32;
type Stage =
    unsafe extern "C" fn(Handle, State, State, *const MappedParameter, u32, Handle, Sink) -> i32;

type ReadRange = unsafe extern "C" fn(Handle, *const u16, f64, f64, *mut f64) -> i32;
type EditorScale = unsafe extern "C" fn(Handle, u32, f32) -> i32;
type EditorWindow = unsafe extern "C" fn(Handle, u32, u32) -> windows_sys::Win32::Foundation::HWND;
pub(super) struct Bridge(
    &'static Api,
    Option<(Version, Stage)>,
    Option<ReadRange>,
    EditorWindow,
    EditorScale,
    Option<ara::Exports>,
);

impl Bridge {
    pub(super) fn load() -> Result<Self, String> {
        let path: Vec<_> = bridge::path()
            .map_err(bridge::Problem::message)?
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        // SAFETY: resolve only the packaged, trusted bridge in this worker.
        // Its module stays mapped until this single-purpose process exits.
        unsafe {
            let dll = LoadLibraryExW(
                path.as_ptr(),
                null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if dll.is_null() {
                return Err(format!(
                    "Cannot load velto_vst3.dll or its dependencies (Windows error {}).",
                    std::io::Error::last_os_error()
                        .raw_os_error()
                        .unwrap_or_default()
                ));
            }
            let incompatible = bridge::Problem::Incompatible.message();
            let _marker = GetProcAddress(dll, bridge::MARKER.as_ptr()).ok_or(incompatible)?;
            let symbol = GetProcAddress(dll, bridge::API.as_ptr()).ok_or(incompatible)?;
            let window = GetProcAddress(dll, bridge::EDITOR_WINDOW.as_ptr()).ok_or(incompatible)?;
            let window = std::mem::transmute::<_, EditorWindow>(window);
            let scale = GetProcAddress(dll, bridge::EDITOR_SCALE.as_ptr()).ok_or(incompatible)?;
            let scale = std::mem::transmute::<_, EditorScale>(scale);
            let get: unsafe extern "C" fn() -> *const Api = std::mem::transmute(symbol);
            let ptr = get();
            if ptr.is_null()
                || (*ptr).version != bridge::ABI
                || (*ptr).size as usize != size_of::<Api>()
                || (*ptr).block_size as usize != size_of::<Block>()
                || (*ptr).status_size as usize != size_of::<Status>()
            {
                return Err(format!(
                    "Incompatible VST3 bridge. Expected ABI {} and a {}-byte block. Install the matching velto_vst3.dll.",
                    bridge::ABI,
                    size_of::<Block>()
                ));
            }
            let mapping = GetProcAddress(dll, c"velto_vst3_version_v1".as_ptr().cast())
                .zip(GetProcAddress(dll, c"velto_vst3_stage_v1".as_ptr().cast()))
                .map(|(v, s)| {
                    (
                        std::mem::transmute::<_, Version>(v),
                        std::mem::transmute::<_, Stage>(s),
                    )
                });
            let range = GetProcAddress(dll, c"velto_vst3_read_range_v1".as_ptr().cast())
                .map(|f| std::mem::transmute::<_, ReadRange>(f));
            let ara = ara::Exports::resolve(dll);
            Ok(Self(&*ptr, mapping, range, window, scale, ara))
        }
    }
    pub(super) fn pump(&self) {
        // SAFETY: called only from the worker's main thread.
        unsafe { (self.0.pump)() }
    }
    pub(super) fn create(
        &self,
        binary: &Path,
        device: &Device,
        rate: u32,
        stage: usize,
        offline: bool,
        state: Option<&Snapshot>,
    ) -> Result<Instance, String> {
        let file = CString::new(binary.to_str().ok_or("Non-Unicode VST3 path")?)
            .map_err(|e| e.to_string())?;
        let class = CString::new(device.class_id.as_str()).map_err(|e| e.to_string())?;
        let mut ptr = null_mut();
        // SAFETY: spans, strings and output location remain live through create.
        let code = unsafe {
            (self.0.create)(
                file.as_ptr(),
                class.as_ptr(),
                rate,
                stage as u32,
                offline.into(),
                device.buses.inputs.as_ptr(),
                device.buses.inputs.len() as u32,
                device.buses.outputs.as_ptr(),
                device.buses.outputs.len() as u32,
                State::of(state.map(|s| &s.component)),
                State::of(state.and_then(|s| s.controller.as_ref())),
                &mut ptr,
            )
        };
        self.finish_create(device, offline, code, ptr, None)
    }

    fn finish_create(
        &self,
        device: &Device,
        offline: bool,
        code: i32,
        ptr: Handle,
        document: Option<ara::Document>,
    ) -> Result<Instance, String> {
        if code != 0 || ptr.is_null() {
            if document.is_some() {
                return Err(ara::error("create", code));
            }
            if code == -1 {
                return Err(status::fault("create", 5, 0));
            }
            let step = match code {
                1 => "module load",
                2 => "processor creation",
                3 => "sample format",
                4 => "state restore or readback",
                5 => "component handler",
                6 => "stereo bus negotiation (check input and output indices and layouts)",
                7 => "activation",
                11 => "audio bus declaration check (invalid bus counts or metadata)",
                12 | 13 => {
                    let (direction, ids) = if code == 12 {
                        ("input", &device.buses.inputs)
                    } else {
                        ("output", &device.buses.outputs)
                    };
                    return Err(format!(
                        "VST3 auxiliary {direction} routing is unavailable for '{}'. Check the selected ports up to {} against the current declaration.",
                        device.instance,
                        ids.last().copied().unwrap_or(0),
                    ));
                }
                14 => {
                    return Err(format!(
                        "VST3 audio bus storage is unavailable for '{}'. Choose a smaller layout or freeze other instruments to free resources.",
                        device.instance
                    ));
                }
                _ => "bridge call",
            };
            return Err(format!("VST3 {step} failed for {}", device.instance));
        }
        let mut instance = Instance {
            ptr,
            document,
            offline,
            api: self.0,
            runtime: Runtime::default(),
            range: self.2,
            window: self.3,
            scale: self.4,
            mapping: self.1.and_then(|(version, stage)| {
                let mut bytes = [0; 32];
                // SAFETY: the optional export writes at most the supplied capacity.
                let len = unsafe { version(ptr, bytes.as_mut_ptr(), bytes.len() as u32) };
                let version = std::str::from_utf8(bytes.get(..len as usize)?).ok()?;
                Some((version.to_owned(), stage))
            }),
        };
        instance.runtime.initialize(&mut Native(ptr, self.0))?;
        Ok(instance)
    }
}

struct Native(Handle, &'static Api);

impl Source for Native {
    fn query(&mut self, query: Query) -> (i32, Status) {
        let mut status = Status::default();
        // SAFETY: all queries run on the controller owner under the worker
        // gate, or before any processor has been published.
        let code = unsafe { (self.1.inspect)(self.0, query, &mut status) };
        (code, status)
    }

    fn parameters(&mut self) -> Result<Vec<Param>, i32> {
        // SAFETY: the caller owns the controller and excludes processing.
        let count = unsafe { (self.1.parameter)(self.0, -1, null_mut()) };
        if !(0..=4096).contains(&count) {
            return Err(if count == -2 { 5 } else { 12 });
        }
        let mut parameters = Vec::with_capacity(count as usize);
        for index in 0..count {
            let mut p = Parameter {
                value: 0.,
                id: 0,
                steps: 0,
                automatable: 0,
                title: [0; 128],
            };
            // SAFETY: the output location lives for the duration of this call.
            let code = unsafe { (self.1.parameter)(self.0, index, &mut p) };
            if code != 0 || p.automatable > 1 {
                return Err(if code == -2 { 5 } else { 12 });
            }
            let len = p
                .title
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(p.title.len());
            parameters.push(Param {
                id: p.id,
                value: p.value,
                steps: p.steps,
                automatable: p.automatable != 0,
                declared_automatable: p.automatable != 0,
                title: String::from_utf16_lossy(&p.title[..len]),
            });
        }
        Ok(parameters)
    }
}

pub(super) struct Instance {
    ptr: Handle,
    document: Option<ara::Document>,
    offline: bool,
    api: &'static Api,
    runtime: Runtime,
    mapping: Option<(String, Stage)>,
    range: Option<ReadRange>,
    window: EditorWindow,
    scale: EditorScale,
}
impl Instance {
    pub(super) fn editor_window(
        &self,
        width: u32,
        height: u32,
    ) -> windows_sys::Win32::Foundation::HWND {
        // SAFETY: this synchronous query/resize runs on the frame owner. No
        // native handle enters the public protocol or crosses the worker pipe.
        unsafe { (self.window)(self.ptr, width, height) }
    }

    pub(super) fn scale_editor(
        &self,
        dpi: u32,
        zoom: f32,
    ) -> velto_protocol::editor_surface::ScaleStatus {
        use velto_protocol::editor_surface::ScaleStatus;
        // SAFETY: the owning worker calls this synchronously on its UI thread.
        match unsafe { (self.scale)(self.ptr, dpi, zoom) } {
            0 => ScaleStatus::Applied,
            1 => ScaleStatus::Unsupported,
            _ => ScaleStatus::Error,
        }
    }

    pub(super) fn window_value(
        &self,
        version: &str,
        field: &super::mapped::WindowField,
    ) -> Result<f64, String> {
        let read = self
            .range
            .ok_or("The bridge has no accessibility support")?;
        if self.mapping.as_ref().is_none_or(|m| m.0 != version) {
            return Err("Unexpected editor version".into());
        }
        let name: Vec<u16> = field.id.encode_utf16().chain([0]).collect();
        let mut value = f64::NAN;
        // SAFETY: the worker lends a terminated selector and a writable result
        // until the optional bridge export joins its single COM reader.
        if unsafe { read(self.ptr, name.as_ptr(), field.min, field.max, &mut value) } != 0 {
            return Err("Unavailable or ambiguous editor range".into());
        }
        Ok(value)
    }
    pub(super) fn mapped_value(&self, version: &str, id: u32) -> Result<f64, String> {
        let index = *self
            .runtime
            .indices
            .get(&id)
            .ok_or("Unknown VST3 ParamID")?;
        let mut p = Parameter {
            value: 0.,
            id: 0,
            steps: 0,
            automatable: 0,
            title: [0; 128],
        };
        // SAFETY: called on the controller owner with a borrowed output parameter.
        if self.mapping.as_ref().is_none_or(|m| m.0 != version)
            || unsafe { (self.api.parameter)(self.ptr, index, &mut p) } != 0
            || p.id != id
            || p.steps != 0
            || p.automatable != 1
            || !(0.0..=1.0).contains(&p.value)
        {
            return Err("VST3 parameter identity or capabilities changed".into());
        }
        Ok(p.value)
    }

    pub(super) fn stage(&self, state: &Snapshot, edits: &[(u32, f64)]) -> Result<Snapshot, String> {
        let (_, stage) = self.mapping.as_ref().ok_or("VST3 mapping unavailable")?;
        let points = edits
            .iter()
            .map(|&(id, value)| {
                let index = *self
                    .runtime
                    .indices
                    .get(&id)
                    .ok_or("Unknown VST3 ParamID")? as u32;
                Ok::<_, String>(MappedParameter { id, index, value })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut result: Option<Snapshot> = None;
        // SAFETY: the bridge borrows the two streams, points and output only
        // during this synchronous call on the worker's controller thread.
        let code = unsafe {
            stage(
                self.ptr,
                State::of(Some(&state.component)),
                State::of(state.controller.as_ref()),
                points.as_ptr(),
                points.len() as u32,
                (&raw mut result).cast(),
                copy_state,
            )
        };
        result
            .filter(|_| code == 0)
            .ok_or_else(|| "VST3 parameter staging or detached readback failed".into())
    }

    pub(super) fn capture(&self, mode: u32) -> Result<Option<Snapshot>, String> {
        let mut state: Option<Snapshot> = None;
        // SAFETY: the owning worker thread keeps the handle and output live.
        let result =
            unsafe { (self.api.capture)(self.ptr, mode, (&raw mut state).cast(), copy_state) };
        match result {
            0 if state.is_some() => Ok(state),
            1 if mode == 0 || mode == 1 => Ok(None),
            _ => Err(self.state_error("capture", "State capture or detached readback failed")),
        }
    }
    pub(super) fn restore(&self, state: &Snapshot) -> Result<(), String> {
        // SAFETY: the control owner excludes processing and lends both spans.
        if unsafe {
            (self.api.restore)(
                self.ptr,
                State::of(Some(&state.component)),
                State::of(state.controller.as_ref()),
            )
        } != 0
        {
            return Err(self.state_error("restore", "State restoration or readback failed"));
        }
        Ok(())
    }
    fn state_error(&self, stage: &str, detail: &str) -> String {
        self.runtime
            .state_error(&mut Native(self.ptr, self.api), stage, detail)
    }

    pub(super) fn service(&mut self) {
        self.runtime.service(&mut Native(self.ptr, self.api));
    }

    pub(super) fn inspect(&mut self) -> Result<Info, String> {
        let (s, parameters) = self.runtime.inspect(&mut Native(self.ptr, self.api))?;
        Ok(Info {
            plugin_version: self.mapping.as_ref().map(|m| m.0.clone()),
            declared_io: None,
            initial: None,
            audio_inputs: s.audio_inputs,
            audio_outputs: s.audio_outputs,
            latency_frames: s.latency as usize,
            tail_frames: s.tail,
            parameters,
            instrument: s.instrument != 0,
            editor_supported: !self.offline,
            editor_open: s.open != 0,
            editor_metrics: None,
            editor_focused: s.focused != 0,
            text_input: s.text != 0,
            keys: s.keys[..s.count as usize]
                .iter()
                .map(|k| Key {
                    epoch: (u64::from(k.epoch_high) << 32) | u64::from(k.epoch_low),
                    index: k.index as usize,
                })
                .collect(),
            history: false,
        })
    }
    pub(super) fn bindings(&self, map: Option<&Bindings>) {
        let (id, bindings) = map.map_or((0, &[][..]), |m| (m.epoch, m.sequences.as_slice()));
        // SAFETY: the UI-thread call copies these fixed-size sequences before returning.
        unsafe { (self.api.bindings)(self.ptr, id, bindings.as_ptr(), bindings.len() as u32) }
    }
    pub(super) fn editor(&self, action: &str) -> Result<(), String> {
        if self.offline {
            return Err("Offline VST3 instances cannot open or control editors.".into());
        }
        let op = match action {
            "open" => 1,
            "close" => 2,
            "focus" => 3,
            _ => return Err("Unknown VST3 editor action.".into()),
        };
        // SAFETY: editor changes are serialized on the worker main thread.
        status::editor_result(action, unsafe { (self.api.editor)(self.ptr, op) })
    }
    pub(super) fn processor(&self) -> Processor {
        Processor(self.ptr, self.api)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if let Some(document) = &self.document {
            document.cancel();
        }
        // SAFETY: all processing has joined before any instance is destroyed.
        // The document still owns the callback context until release returns.
        unsafe { (self.api.release)(self.ptr) }
    }
}

pub(super) struct Processor(Handle, &'static Api);
// SAFETY: constructed once per instance, used only on a single scoped thread.
// The owner does not release the component until the thread has joined.
unsafe impl Send for Processor {}
impl Processor {
    pub(super) fn ready(&mut self) -> bool {
        // SAFETY: this runs on the same gated processing thread as process
        // and stop. A pending change leaves the next packet in the ring.
        unsafe { (self.1.ready)(self.0) == 0 }
    }

    pub(super) fn stop(&mut self) {
        // SAFETY: the null-block sentinel ends processing on its owning
        // thread. Main-thread release follows the join.
        unsafe {
            (self.1.process)(self.0, null_mut(), null_mut(), 0);
        }
    }

    pub(super) fn process(&mut self, packet: &mut Packet) -> bool {
        let Ok(count) = u32::try_from(packet.aux.len()) else {
            return false;
        };
        // SAFETY: the block and the compact planes are disjoint and stay
        // borrowed until the bridge returns. The bridge checks the exact count.
        unsafe { (self.1.process)(self.0, &mut packet.block, packet.aux.as_mut_ptr(), count) == 0 }
    }
}
