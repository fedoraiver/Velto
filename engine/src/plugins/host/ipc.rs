//! Private, length-delimited control pipe. One outstanding call per endpoint.
//! The bounded reply deadline covers writes as well as reads.
use super::{
    AutoSave, Bindings, CaptureResult, Checkpoint, Device, Gesture, Info, PluginFormat, SaveMode,
    placement::{Slot, Update},
    shared::{Layout, Mapping},
    worker::Binding,
};
use crate::plugin_state::{Snapshot, StateRef, resources::Store};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::{self, Read, Write},
    process::Child,
    sync::{Arc, atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};
use velto_protocol::editor_timeline::{Stage, Trace};

const VERSION: u32 = 23;
const LIMIT: usize = 1024 * 1024;
// A full VST3 table can contain 8192 titles of 128 UTF-16 units, each
// requiring up to six JSON bytes. This budget covers the entire group.
fn reply_limit(devices: &[Device]) -> usize {
    if devices
        .iter()
        .any(|d| d.format == PluginFormat::Vst3 || d.format.is_audio_unit())
    {
        8 * LIMIT
    } else {
        LIMIT
    }
}

// Module initialization and construction of the native view can each start
// an entire sampler. Keep the normal control deadline for a responsive rack.
const LOAD: Duration = crate::model::plugins::PLUGIN_LOAD_TIMEOUT;
const DEADLINE: Duration = Duration::from_secs(2);
const PING: Duration = Duration::from_millis(100);
const STARTUP_HEARTBEATS: Duration = Duration::from_secs(3);
const STARTUP_LIMIT: Duration = Duration::from_secs(8);

mod ara;
mod idle;
#[cfg(windows)]
pub(super) mod prewarm;

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Debug)]
#[serde(deny_unknown_fields)]
struct Token {
    version: u32,
    scope: String,
    generation: u64,
    seq: u64,
}

#[derive(Serialize, Deserialize)]
enum Call {
    Start {
        mode: ara::Mode,
        initial: Vec<Option<Checkpoint>>,
        mapping_bytes: u32,
        rate: u32,
        offline: bool,
        devices: Vec<Device>,
    },
    Archive {
        checkpoint: bool,
    },
    Idle(Option<Bindings>),
    PrepareRelease {
        expected: Vec<(String, Option<StateRef>)>,
        hold: bool,
    },
    Mapped(super::mapped::Request),
    Capture(usize),
    CheckEditor {
        index: usize,
        on_blur: bool,
    },
    FinishCapture {
        edit: Gesture,
        commit: bool,
    },
    Editor {
        index: usize,
        action: String,
    },
    PlaceEditors(Vec<Update>),
    Restore {
        index: usize,
        instance: String,
        before: Option<StateRef>,
        after: Option<StateRef>,
    },
    Stop,
    #[cfg(test)]
    Stall,
    #[cfg(test)]
    Exit,
    #[cfg(test)]
    Stale,
}

#[derive(Serialize, Deserialize)]
struct Response {
    #[serde(skip_serializing_if = "Option::is_none")]
    ara: Option<ara::Reply>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capture_error: Option<(usize, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    editor_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    release_error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    placement_failures: Vec<usize>,
    mapped: Option<Result<Vec<(u32, f64)>, String>>,
    infos: Vec<Info>,
    accepted: bool,
    gesture: Option<Gesture>,
}
type Reply = Result<Response, String>;
type Wire = (Token, Reply);

fn processing_error(devices: &[Device], index: usize) -> String {
    match devices.get(index) {
        Some(d) if d.format == PluginFormat::Vst3 => format!(
            "{}: VST3 [stage=process reason=processing_failed flags=0x00000000] Processing failed before status could be read. Check the instance before restarting.",
            d.instance
        ),
        Some(d) => format!("{}: Plugin processing failed", d.instance),
        None => "Invalid plugin processor index".into(),
    }
}

fn processing_report(devices: &[Device], index: usize, detail: String) -> String {
    // The mapping latched the first failing processor. A pending call or
    // whole-rack inspection can instead report a different slot first.
    if let Some(device) = devices.get(index)
        && detail
            .split_once(": ")
            .is_some_and(|(id, _)| id == device.instance)
    {
        return detail;
    }
    let mut error = processing_error(devices, index);
    error.push_str(" Additional worker report: ");
    // Leave room for the primary message in the 1024-byte VST3 diagnostic.
    error.extend(detail.chars().take(200).filter(|c| !c.is_control()));
    error
}

fn valid_placements(updates: &[Update], count: usize) -> bool {
    !updates.is_empty()
        && updates.len() <= count
        && updates.windows(2).all(|pair| pair[0].index < pair[1].index)
        && updates.iter().all(|update| {
            update.index < count
                && update.desktop_pid != 0
                && update
                    .surface
                    .is_none_or(|surface| surface.ready_for_worker())
        })
}

fn apply_placements(
    rack: &mut super::worker::Rack,
    updates: Vec<Update>,
    failures: &mut [bool],
    offline: bool,
) -> io::Result<()> {
    if offline || !valid_placements(&updates, failures.len()) {
        return Err(io::Error::other("Invalid plugin editor placement"));
    }
    // Only the window thread touches native views. Position changes never
    // take the processor gate or stage state. A refusal affects one view.
    for update in updates {
        // A fresh placement supersedes an earlier pump failure only for
        // this instance. Other editors still need their fallback reported.
        failures[update.index] = rack
            .place_editor(update.index, update.desktop_pid, update.surface)
            .is_err();
    }
    Ok(())
}

fn take_placement_failures(failures: &mut [bool]) -> Vec<usize> {
    failures
        .iter_mut()
        .enumerate()
        .filter_map(|(index, failed)| std::mem::take(failed).then_some(index))
        .collect()
}

fn transport_layout(devices: &[Device]) -> Result<Layout, String> {
    let (first, rest) = devices.split_first().ok_or("Empty plugin chain")?;
    let layout = |d: &Device| {
        d.buses
            .layout(devices.len())
            .map_err(|e| format!("Plugin '{}': {e}", d.instance))
    };
    // Only single-stage workers can have auxiliary planes. Check the rest
    // too so that a later stage cannot silently lose its routes.
    let first = layout(first)?;
    for device in rest {
        layout(device)?;
    }
    Ok(first)
}

fn check_transport(version: u32, mapping_bytes: u32, devices: &[Device]) -> Result<Layout, String> {
    let layout = transport_layout(devices)?;
    if version != VERSION || mapping_bytes != layout.bytes() {
        return Err(format!(
            "Incompatible plugin worker protocol or mapping. Expected version {VERSION} and {} bytes, received version {version} and {mapping_bytes} bytes.",
            layout.bytes()
        ));
    }
    Ok(layout)
}

impl Info {
    pub(super) fn reports_editor(&self) -> bool {
        self.editor_supported
            || self.editor_open
            || self.editor_focused
            || self.text_input
            || self.editor_metrics.is_some()
            || !self.keys.is_empty()
    }

    fn platform_editor_allowed(&self, format: PluginFormat, approved: bool) -> bool {
        if format.is_audio_unit() {
            return !self.reports_editor();
        }
        #[cfg(all(target_os = "macos", not(test)))]
        {
            self.valid_cocoa_editor(format, approved)
        }
        #[cfg(any(windows, test))]
        {
            let _ = (format, approved);
            true
        }
    }

    #[cfg(target_os = "macos")]
    fn valid_cocoa_editor(&self, format: PluginFormat, approved: bool) -> bool {
        if format.is_audio_unit() || (format == PluginFormat::Vst3 && !super::macos_editor_ready())
        {
            return !self.reports_editor();
        }
        self.keys.is_empty()
            && self.editor_focused == self.text_input
            && if self.editor_open {
                approved
                    && self.editor_supported
                    && self.editor_metrics.is_some_and(|m| m.is_valid())
            } else {
                !self.editor_focused && self.editor_metrics.is_none()
            }
    }

    fn valid_editor_metrics(&self, approved: bool) -> bool {
        self.editor_metrics
            .is_none_or(|m| approved && self.editor_supported && self.editor_open && m.is_valid())
    }

    fn check_layout(&self, device: &Device) -> Result<(), String> {
        if device.format.is_audio_unit()
            && (self.audio_inputs > 256
                || self.audio_outputs > 256
                || (self.instrument && device.position != 0))
        {
            return Err("Invalid Audio Unit bus count or instrument placement".into());
        }
        if device.format == PluginFormat::Vst2 {
            if self.instrument && device.position != 0 {
                return Err("A VST2 instrument must occupy the first insert".into());
            }
            let io = self.declared_io.ok_or_else(|| {
                format!("Missing VST2 channel declaration for '{}'", device.instance)
            })?;
            let declared = io.vst2_buses().ok_or_else(|| {
                format!(
                    "Invalid VST2 channel declaration for '{}': {} inputs and {} outputs.",
                    device.instance, io.inputs, io.outputs
                )
            })?;
            if declared != (self.audio_inputs, self.audio_outputs) {
                return Err(format!(
                    "Invalid VST2 layout for '{}'. Declared {} input and {} output channels, reported {} input and {} output buses.",
                    device.instance, io.inputs, io.outputs, self.audio_inputs, self.audio_outputs
                ));
            }
        } else if self.declared_io.is_some() || self.instrument != (self.audio_inputs == 0) {
            return Err(format!(
                "Invalid plugin input layout or channel declaration for '{}'",
                device.instance
            ));
        }
        // The VST3 API reports signed bus counts. Reject a negative count
        // reinterpreted as unsigned before using the worker's declaration.
        if device.format == PluginFormat::Vst3
            && (self.audio_inputs > i32::MAX as u32 || self.audio_outputs > i32::MAX as u32)
        {
            return Err(format!(
                "Invalid VST3 bus declaration for '{}': {} inputs and {} outputs.",
                device.instance, self.audio_inputs, self.audio_outputs
            ));
        }
        device
            .buses
            .check(&device.instance, self.audio_inputs, self.audio_outputs)
    }

    fn check_parameters(&mut self, format: PluginFormat) -> Result<(), String> {
        let limit = match format {
            PluginFormat::Vst3 => super::bridge::status::MAX_PARAMETERS,
            PluginFormat::Auv2 | PluginFormat::Auv3 | PluginFormat::Clap | PluginFormat::Vst2 => {
                4096
            }
        };
        if self.parameters.len() > limit {
            return Err(format!("Plugin parameter count exceeds {limit}"));
        }
        self.parameters.sort_unstable_by_key(|p| p.id);
        if self.parameters.windows(2).any(|p| p[0].id == p[1].id)
            || self.parameters.iter().any(|p| {
                p.id == u32::MAX
                    || (p.automatable && !p.declared_automatable)
                    || !(0.0..=1.0).contains(&p.value)
                    || (format == PluginFormat::Vst3 && p.title.len() > 512)
                    || (format.is_audio_unit()
                        && (p.title.len() > 256 || p.title.chars().any(char::is_control)))
            })
        {
            return Err("Invalid plugin parameter metadata".into());
        }
        Ok(())
    }

    // A metadata notification can refresh display names, never stable IDs,
    // automation permissions, granularity or the initial parameter values.
    fn check_titles(&self, format: PluginFormat, next: &mut Self) -> Result<(), String> {
        if next.parameters.is_empty() {
            return Ok(());
        }
        if format != PluginFormat::Vst3 || next.parameters.len() != self.parameters.len() {
            return Err("Unexpected plugin parameter refresh".into());
        }
        next.parameters.sort_unstable_by_key(|p| p.id);
        if !self
            .parameters
            .iter()
            .zip(&next.parameters)
            .all(|(old, new)| {
                old.id == new.id
                    && old.steps == new.steps
                    && old.declared_automatable == new.declared_automatable
                    && old.automatable == new.automatable
                    && (0.0..=1.0).contains(&new.value)
                    && new.title.len() <= 512
            })
        {
            return Err(
                "VST3 parameter mapping changed. Check the instance before restarting.".into(),
            );
        }
        for (old, new) in self.parameters.iter().zip(&mut next.parameters) {
            new.value = old.value;
        }
        Ok(())
    }

    fn accepts_update(&self, next: &Self) -> bool {
        self.plugin_version == next.plugin_version
            && self.editor_supported == next.editor_supported
            && self.latency_frames == next.latency_frames
            && self.layout() == next.layout()
            && self.history == next.history
            && self.instrument == next.instrument
            && self.tail_frames == next.tail_frames
            && next.initial.is_none()
    }
}

fn write_frame(w: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    write_bounded_frame(w, value, LIMIT)
}

fn write_bounded_frame(w: &mut impl Write, value: &impl Serialize, limit: usize) -> io::Result<()> {
    // Stop encoding oversized groups before allocating the entire payload.
    // Nothing reaches the pipe until the complete frame fits.
    struct Frame {
        data: Vec<u8>,
        limit: usize,
    }
    impl Write for Frame {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.limit - self.data.len() {
                return Err(io::Error::other("Plugin control message too large"));
            }
            self.data.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut frame = Frame {
        data: Vec::new(),
        limit,
    };
    serde_json::to_writer(&mut frame, value)?;
    let data = frame.data;
    w.write_all(&(data.len() as u32).to_le_bytes())?;
    w.write_all(&data)?;
    w.flush()
}

fn read_frame<T: DeserializeOwned>(r: &mut impl Read) -> io::Result<T> {
    read_bounded_frame(r, LIMIT)
}

fn read_bounded_frame<T: DeserializeOwned>(r: &mut impl Read, limit: usize) -> io::Result<T> {
    let mut size = [0; 4];
    r.read_exact(&mut size)?;
    let size = u32::from_le_bytes(size) as usize;
    if !(1..=limit).contains(&size) {
        return Err(io::Error::other("Invalid plugin frame length"));
    }
    let mut bytes = vec![0; size];
    r.read_exact(&mut bytes)?;
    // Decoder messages can quote private frame contents.
    serde_json::from_slice(&bytes).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Invalid plugin control data ({:?}) at line {}, column {}",
                error.classify(),
                error.line(),
                error.column()
            ),
        )
    })
}

fn read_snapshot(r: &mut impl Read, reference: &StateRef) -> io::Result<Snapshot> {
    receive_snapshot(r, reference, Trace::default())
}

fn receive_snapshot(r: &mut impl Read, reference: &StateRef, trace: Trace) -> io::Result<Snapshot> {
    let receive = trace.span(Stage::StateReceive);
    let mut component = vec![0; reference.component.len()];
    r.read_exact(&mut component)?;
    let mut controller = reference.controller.as_ref().map(|key| vec![0; key.len()]);
    if let Some(data) = &mut controller {
        r.read_exact(data)?
    }
    let state = Snapshot {
        component,
        controller,
    };
    receive.finish(true);
    let verify = trace.span(Stage::StateVerify);
    if StateRef::capture(&reference.plugin, reference.version, &state).as_ref() != Ok(reference) {
        return Err(io::Error::other("Plugin snapshot changed"));
    }
    verify.finish(true);
    Ok(state)
}

fn write_snapshot(w: &mut impl Write, state: &Snapshot) -> io::Result<()> {
    w.write_all(&state.component)?;
    if let Some(controller) = &state.controller {
        w.write_all(controller)?;
    }
    w.flush()
}

fn read_initial<'a>(
    r: &mut impl Read,
    checkpoints: impl Iterator<Item = &'a mut Checkpoint>,
) -> io::Result<()> {
    let mut total = 0;
    for c in checkpoints {
        total +=
            c.reference.component.len() + c.reference.controller.as_ref().map_or(0, |r| r.len());
        if total > 256 * 1024 * 1024 {
            return Err(io::Error::other("Plugin initial snapshots exceed 256 MiB"));
        }
        c.bytes = Some(Arc::new(read_snapshot(r, &c.reference)?));
    }
    Ok(())
}

fn write_initial<'a>(
    w: &mut impl Write,
    checkpoints: impl Iterator<Item = &'a Checkpoint>,
) -> io::Result<()> {
    for c in checkpoints {
        write_snapshot(
            w,
            c.bytes
                .as_deref()
                .ok_or_else(|| io::Error::other("Missing plugin initial snapshot"))?,
        )?;
    }
    Ok(())
}

fn transfer(
    mut w: impl Write,
    mut r: impl Read,
    store: Store,
    incoming: mpsc::Receiver<(Token, Call)>,
    outgoing: &mpsc::Sender<Wire>,
    pending: &mut Token,
) -> io::Result<()> {
    #[cfg(all(test, windows))]
    {
        let mut marker = [0; 4];
        r.read_exact(&mut marker)?;
        if marker != *b"VTH1" {
            return Err(io::Error::other("Invalid fixture marker"));
        }
    }
    #[cfg(all(test, target_os = "macos"))]
    {
        // The test harness writes a banner before invoking the child fixture.
        let mut marker = [0; 4];
        for _ in 0..1024 {
            marker.rotate_left(1);
            r.read_exact(&mut marker[3..])?;
            if marker == *b"VTH1" {
                break;
            }
        }
        if marker != *b"VTH1" {
            return Err(io::Error::other("Missing fixture banner"));
        }
    }
    let mut document = false;
    let mut response_limit = LIMIT;
    for (token, call) in incoming {
        *pending = token;
        write_frame(&mut w, &(&*pending, &call))?;
        if let Call::Start {
            devices,
            initial,
            mode,
            ..
        } = &call
        {
            document = matches!(mode, ara::Mode::Ara(_));
            response_limit = reply_limit(devices);
            for (index, device) in devices.iter().enumerate() {
                if let Some(reference) = &device.state {
                    let trace = Trace::current().slot(index);
                    let load = trace.span(Stage::StateLoad);
                    let state = reference.load(&store)?;
                    load.finish(true);
                    let bytes =
                        state.component.len() + state.controller.as_ref().map_or(0, Vec::len);
                    trace.value(Stage::StateBytes, bytes as u64);
                    write_snapshot(&mut w, &state)?;
                }
            }
            write_initial(&mut w, initial.iter().flatten())?;
            mode.write_archive(&mut w)?;
        } else if let Call::Restore {
            after: Some(reference),
            ..
        } = &call
        {
            write_snapshot(&mut w, &reference.load(&store)?)?;
        }
        if matches!(call, Call::Stop) {
            // There is no wire reply. The silent child still writes the Rust
            // harness summary after serve() returns. Closing its reader now
            // would turn a successful shutdown into a broken-pipe panic.
            #[cfg(all(test, target_os = "macos"))]
            {
                drop(w);
                io::copy(&mut r, &mut io::sink())?;
            }
            break;
        }
        let mut response: Wire = read_bounded_frame(&mut r, response_limit)?;
        if response.0 != *pending {
            return Err(io::Error::other("Unexpected plugin response token"));
        }
        if let Ok(reply) = &mut response.1 {
            ara::read_reply(&mut r, &call, reply)?;
            if document
                && reply.gesture.is_some()
                && !matches!(call, Call::Archive { checkpoint: true })
            {
                return Err(io::Error::other("Unpaired ARA companion state."));
            }
            if let Some((index, reason)) = &reply.capture_error {
                let valid = match &call {
                    Call::Capture(i) | Call::CheckEditor { index: i, .. } => {
                        index == i && !reply.accepted
                    }
                    Call::Idle(_) | Call::Editor { .. } => true,
                    _ => false,
                };
                if !valid
                    || reply.gesture.is_some()
                    || reason.is_empty()
                    || reason.len() > 1024
                    || reason.chars().any(char::is_control)
                {
                    return Err(io::Error::other("Invalid plugin capture diagnostic"));
                }
            }
            let checking = matches!(call, Call::PrepareRelease { .. });
            if reply.release_error.is_some() != (checking && !reply.accepted)
                || checking && reply.gesture.is_some()
            {
                return Err(io::Error::other("Unexpected plugin release reply"));
            }
        }
        if matches!(call, Call::Start { offline: false, .. })
            && let Ok(reply) = &mut response.1
        {
            read_initial(
                &mut r,
                reply.infos.iter_mut().filter_map(|i| i.initial.as_mut()),
            )?;
        }
        if let Ok(Response {
            gesture: Some(g), ..
        }) = &mut response.1
        {
            g.state = Some(read_snapshot(&mut r, &g.after)?);
        }
        if outgoing.send(response).is_err() {
            break;
        }
    }
    Ok(())
}

pub(super) struct Worker {
    child: Option<Child>,
    retiring: super::Retiring,
    #[cfg(test)]
    defer_exit: Option<mpsc::Sender<mpsc::Sender<()>>>,
    tx: mpsc::SyncSender<(Token, Call)>,
    rx: mpsc::Receiver<Wire>,
    token: Token,
    pub(super) map: Arc<Mapping>,
    pub(super) infos: Vec<Info>,
    pub(super) gesture: Option<Gesture>,
    pub(super) approved_views: Vec<bool>,
    pub(super) placements: Vec<Slot>,
    pub(super) auto_save: Vec<AutoSave>,
    pub(super) bindings: Option<Bindings>,
    devices: Vec<Device>,
    offline: bool,
    deadline: Option<Instant>,
    // Armed once by live rack admission. Only periodic heartbeats leave it
    // armed. The ordinary deadline still bounds every synchronous drain.
    startup: Option<Instant>,
    fault_requested: bool,
    pub(super) control_error: Option<String>,
    preparing_release: bool,
    stopping: bool,
    pub(super) opening: Option<usize>,
    editor_call: Option<usize>,
    pub(super) editor_error: Option<(usize, String)>,
    next: Instant,
}

impl Worker {
    pub(super) fn track_exits(mut self, retiring: &super::Retiring) -> Self {
        self.retiring = retiring.clone();
        self
    }

    fn child(&self) -> &Child {
        self.child.as_ref().unwrap()
    }

    #[cfg(test)]
    pub(super) fn start(
        generation: u64,
        rate: u32,
        devices: &[Device],
        store: Store,
    ) -> Result<Self, String> {
        Self::launch(generation, rate, devices, store, false, vec![])
    }

    pub(super) fn launch(
        generation: u64,
        rate: u32,
        devices: &[Device],
        store: Store,
        offline: bool,
        initial: Vec<Option<Checkpoint>>,
    ) -> Result<Self, String> {
        let (worker, bytes) = Self::spawn(
            generation,
            devices,
            store,
            offline,
            #[cfg(target_os = "macos")]
            None,
        )?;
        worker.start_rack(rate, bytes, initial)
    }

    #[cfg(windows)]
    pub(super) fn launch_live(
        generation: u64,
        rate: u32,
        devices: &[Device],
        store: Store,
        initial: Vec<Option<Checkpoint>>,
        warm: Option<prewarm::Pending>,
        mut revalidate: impl FnMut() -> Result<(), String>,
        permit: crate::plugins::trust::Permit,
    ) -> Result<Self, String> {
        let trace = if cfg!(test) {
            Trace::default()
        } else {
            Trace::engine(generation)
        };
        let create = trace.span(Stage::HostCreate);
        let (worker, bytes) = trace.scope(|| {
            Self::spawn_checked(generation, devices, store, false, || {
                prewarm::acquire(warm, || {
                    revalidate()?;
                    permit.validate()
                })
            })
        })?;
        create.finish(true);
        trace.value(Stage::MappingBytes, u64::from(bytes));
        revalidate()?;
        let _lease = permit.commit()?;
        worker.start_rack(rate, bytes, initial)
    }

    fn start_rack(
        mut self,
        rate: u32,
        mapping_bytes: u32,
        initial: Vec<Option<Checkpoint>>,
    ) -> Result<Self, String> {
        self.send(
            Call::Start {
                mode: ara::Mode::Rack,
                initial,
                mapping_bytes,
                rate,
                offline: self.offline,
                devices: self.devices.clone(),
            },
            LOAD,
        )?;
        Ok(self)
    }

    fn spawn(
        generation: u64,
        devices: &[Device],
        store: Store,
        offline: bool,
        #[cfg(target_os = "macos")] source: Option<crate::audio::media::ara::Inheritance>,
    ) -> Result<(Self, u32), String> {
        Self::spawn_checked(
            generation,
            devices,
            store,
            offline,
            #[cfg(windows)]
            prewarm::Empty::cold,
            #[cfg(target_os = "macos")]
            source,
        )
    }

    fn spawn_checked(
        generation: u64,
        devices: &[Device],
        store: Store,
        offline: bool,
        #[cfg(windows)] create: impl FnOnce() -> Result<prewarm::Empty, String>,
        #[cfg(target_os = "macos")] source: Option<crate::audio::media::ara::Inheritance>,
    ) -> Result<(Self, u32), String> {
        let layout = transport_layout(devices)?;
        #[cfg(windows)]
        let empty = create()?;
        let scope = format!("{:032x}", rand::random::<u128>());
        let map = Mapping::open(&scope, true, layout)?;
        let token = Token {
            version: VERSION,
            scope,
            generation,
            seq: 0,
        };
        let trace = Trace::current();
        #[cfg(windows)]
        let (child, input, output) = empty.into_parts();
        #[cfg(target_os = "macos")]
        let (child, input, output) = {
            use std::process::{Command, Stdio};
            let mut cmd = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
            #[cfg(not(test))]
            cmd.arg("--plugin-host");
            #[cfg(test)]
            cmd.args([
                "--exact",
                "plugins::host::ipc::fixture",
                "--ignored",
                "--nocapture",
            ]);

            crate::plugins::macos::prepare_child(&mut cmd);
            map.inherit(&mut cmd).map_err(|e| e.to_string())?;
            crate::audio::media::ara::Inheritance::install(&mut cmd, source);
            crate::plugins::reaper::ready().map_err(|e| e.to_string())?;
            let mut child = cmd
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?;
            let input = child.stdin.take().unwrap();
            let output = child.stdout.take().unwrap();
            (child, input, output)
        };
        let (tx, incoming) = mpsc::sync_channel(1);
        let (outgoing, rx) = mpsc::channel();
        let worker = Self {
            child: Some(child),
            retiring: super::Retiring::default(),
            #[cfg(test)]
            defer_exit: None,
            tx,
            rx,
            token,
            map,
            infos: vec![],
            gesture: None,
            approved_views: vec![false; devices.len()],
            placements: vec![Slot::default(); devices.len()],
            auto_save: (0..devices.len()).map(|_| AutoSave::default()).collect(),
            bindings: None,
            devices: devices.to_vec(),
            offline,
            deadline: None,
            startup: None,
            fault_requested: false,
            control_error: None,
            preparing_release: false,
            stopping: false,
            opening: None,
            editor_call: None,
            editor_error: None,
            next: Instant::now(),
        };
        let mut pending = worker.token.clone();
        thread::Builder::new()
            .name("plugin-control".into())
            .spawn(move || {
                if let Err(error) = trace
                    .scope(|| transfer(input, output, store, incoming, &outgoing, &mut pending))
                {
                    // Only the outstanding local request can report a transfer
                    // failure. Never forward a foreign token or its payload.
                    let reason = format!("Plugin control transfer failed: {error}");
                    let _ = outgoing.send((pending, Err(reason)));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok((worker, layout.bytes()))
    }

    // A synchronous caller can consume the only copy of a fatal reply before
    // poll retires this generation. Never save a refusal or a foreign payload.
    pub(super) fn fail_control(&mut self, reason: &str) {
        self.map.fail();
        self.control_error.get_or_insert_with(|| {
            let detail = super::recovery::retained_error(reason);
            match self.map.failed_processor() {
                Some(index) => processing_report(&self.devices, index, detail),
                None => detail,
            }
        });
    }

    #[cfg(windows)]
    pub(super) fn admitted(&mut self, now: Instant) {
        if !self.offline
            && self.token.seq == 1
            && self.deadline.is_none()
            && !self.infos.is_empty()
            && self.devices.iter().all(|d| d.format == PluginFormat::Vst3)
        {
            self.startup.get_or_insert(now);
        }
    }

    pub(super) fn end_startup(&mut self) {
        self.startup = None;
    }

    fn send(&mut self, call: Call, timeout: Duration) -> Result<(), String> {
        self.end_startup();
        self.enqueue(call, timeout)
    }

    fn enqueue(&mut self, call: Call, timeout: Duration) -> Result<(), String> {
        if self.deadline.is_some() {
            return Err("Plugin control channel busy".into());
        }
        let preparing = matches!(call, Call::PrepareRelease { hold: true, .. });
        let editor_call = match &call {
            Call::Editor { index, .. } => Some(*index),
            _ => None,
        };
        self.tx.try_send((self.token.clone(), call)).map_err(|_| {
            let reason = "Plugin control pipe closed";
            self.fail_control(reason);
            reason
        })?;
        self.editor_call = editor_call;
        if editor_call.is_some() {
            self.editor_error = None;
        }
        self.preparing_release = preparing;
        self.deadline = Some(Instant::now() + timeout);
        Ok(())
    }

    fn accept(&mut self, wire: Wire) -> Result<bool, String> {
        self.accept_before(wire, self.deadline)
    }

    fn accept_before(
        &mut self,
        (token, result): Wire,
        end: Option<Instant>,
    ) -> Result<bool, String> {
        let opening = self.opening.take();
        if token != self.token || end.is_none_or(|d| Instant::now() >= d) {
            return Err("Expired or stale plugin reply".into());
        }
        let accepted = self.accept_reply(result, opening)?;
        if let Some(index) = opening {
            let open = self.infos[index].editor_open;
            if open && !accepted {
                return Err("Plugin opened an editor after rejecting the request".into());
            }
            self.approved_views[index] = open;
            self.auto_save[index] = AutoSave::default();
            return Ok(open);
        }
        Ok(accepted)
    }

    fn accept_reply(&mut self, result: Reply, opening: Option<usize>) -> Result<bool, String> {
        let Response {
            ara,
            capture_error,
            editor_error,
            release_error: _,
            placement_failures,
            mapped,
            mut infos,
            accepted,
            gesture,
        } = result?;
        if ara.is_some() {
            return Err("Unsolicited ARA control reply.".into());
        }
        // Derive the target from the outstanding request, never from worker text.
        if let Some(detail) = editor_error {
            let Some(index) = self.editor_call.take() else {
                return Err("Unsolicited plugin editor diagnostic".into());
            };
            if accepted
                || index >= self.devices.len()
                || detail.is_empty()
                || detail.len() > 1024
                || detail.chars().any(char::is_control)
            {
                return Err("Invalid plugin editor diagnostic".into());
            }
            self.editor_error = Some((index, detail));
        }
        self.editor_call = None;
        let placing = self.placements.iter().any(Slot::in_flight);
        if (placing && (!accepted || gesture.is_some()))
            || !Slot::valid_failures(&self.placements, &placement_failures)
        {
            return Err("Unexpected plugin editor placement reply".into());
        }
        for (index, (info, device)) in infos.iter_mut().zip(&self.devices).enumerate() {
            info.check_layout(device)?;
            if let Some(previous) = self.infos.get(index) {
                previous.check_titles(device.format, info).map_err(|e| {
                    if device.format == PluginFormat::Vst3 {
                        format!("{}: VST3 [stage=inspect reason=parameter_mapping_changed flags=0x00000000] {e}", device.instance)
                    } else {
                        e
                    }
                })?;
            } else {
                info.check_parameters(device.format)?;
            }
        }
        if mapped.is_some()
            || infos.len() != self.devices.len()
            || infos.iter().enumerate().any(|(i, s)| {
                let device = &self.devices[i];
                (self.offline && s.reports_editor())
                    || !s.platform_editor_allowed(
                        device.format,
                        self.approved_views[i] || (opening == Some(i) && accepted),
                    )
                    || !s.valid_editor_metrics(
                        self.approved_views[i] || (opening == Some(i) && accepted),
                    )
                    || (device.format != PluginFormat::Vst3
                        && ((s.editor_open
                            && (!s.editor_supported
                                || !(self.approved_views[i] || (opening == Some(i) && accepted))))
                            || (!s.editor_open && (s.editor_focused || s.text_input))
                            || !s.keys.is_empty()))
                    || s.initial.as_ref().is_some_and(|c| {
                        self.offline || !s.history || !device.state_matches(&c.reference)
                    })
                    || (self.infos.is_empty()
                        && !self.offline
                        && s.history
                        && device.state.is_none()
                        && s.initial.is_none())
                    || (device.state.is_some() && !s.history)
                    || s.latency_frames > 16_384
                    || (s.instrument && i != 0)
                    || s.keys.len() > 1
                    || self.infos.get(i).is_some_and(|old| !old.accepts_update(s))
            })
        {
            return Err("Invalid or changed plugin chain configuration".into());
        }
        if let Some(index) = gesture
            .as_ref()
            .map(|g| g.index)
            .or_else(|| capture_error.as_ref().map(|(i, _)| *i))
        {
            if self.gesture.is_some()
                || self
                    .devices
                    .get(index)
                    .is_none_or(|d| d.format != PluginFormat::Vst3)
                || gesture.as_ref().is_some_and(|g| g.state.is_none())
                || self.approved_views.get(index) != Some(&true)
                || !self
                    .infos
                    .get(index)
                    .is_some_and(|i| i.history && i.editor_open)
            {
                return Err("Unapproved or overlapping plugin state change".into());
            }
            self.gesture = gesture;
        }
        for (index, (approved, info)) in self.approved_views.iter_mut().zip(&infos).enumerate() {
            *approved &= info.editor_open;
            self.placements[index].finish(*approved, placement_failures.contains(&index));
        }
        for (index, (old, new)) in self.infos.iter_mut().zip(&mut infos).enumerate() {
            self.auto_save[index].observe(old, new);
            new.initial = old.initial.take();
            if new.parameters.is_empty() {
                new.parameters = std::mem::take(&mut old.parameters);
            }
            if !new.editor_open || !new.editor_focused || new.text_input {
                new.keys.clear();
            } else if new.keys.is_empty() {
                new.keys = std::mem::take(&mut old.keys);
            }
        }
        self.infos = infos;
        if let Some((index, reason)) = capture_error {
            self.auto_save[index].error = Some(reason);
        }
        self.token.seq += 1;
        self.deadline = None;
        // A stream of moves must never postpone gesture or shortcut polling.
        if std::mem::take(&mut self.preparing_release) && accepted {
            // Outside the original release attempt a delayed vote must not
            // keep the processing gate until the next periodic heartbeat.
            self.next = Instant::now();
        } else if !placing {
            self.next = Instant::now() + PING;
        }
        Ok(accepted)
    }

    fn receive(&mut self) -> Result<Wire, String> {
        self.end_startup();
        let duration = self
            .deadline
            .unwrap()
            .saturating_duration_since(Instant::now());
        self.rx.recv_timeout(duration).map_err(|_| {
            let reason = "Plugin timeout or broken pipe";
            self.fail_control(reason);
            reason.into()
        })
    }

    fn accept_control(&mut self, reply: Wire) -> Result<bool, String> {
        self.accept(reply)
            .inspect_err(|reason| self.fail_control(reason))
    }

    fn wait(&mut self) -> Result<bool, String> {
        let reply = self.receive()?;
        self.accept_control(reply)
    }

    pub(super) fn capture(
        &mut self,
        index: usize,
        mode: SaveMode,
    ) -> Result<CaptureResult, String> {
        if self.offline {
            return Err("Offline workers cannot save plugin state".into());
        }
        // Consume only the response to this exact request. Never relax the
        // editor approval checks for unsolicited changes on ordinary polls.
        let call = match mode {
            SaveMode::Manual => Call::Capture(index),
            _ => Call::CheckEditor {
                index,
                on_blur: mode == SaveMode::FocusLoss,
            },
        };
        self.send(call, DEADLINE)?;
        let mut reply = self.receive()?;
        let error = reply.1.as_mut().ok().and_then(|r| r.capture_error.take());
        let snapshot = reply.1.as_mut().ok().and_then(|r| r.gesture.take());
        let accepted = self.accept(reply)?;
        if !self.map.healthy() {
            return Err("Plugin worker unavailable during capture".into());
        }
        if let Some((_, reason)) = error {
            return Ok(CaptureResult::Unreadable(reason));
        }
        if mode != SaveMode::Manual
            && (!self.approved_views[index] || !mode.allows(&self.infos[index]))
        {
            match (accepted, snapshot) {
                (true, Some(edit)) if edit.index == index => self.finish_capture(edit, false)?,
                (_, None) => {}
                _ => return Err("Mismatched plugin editor capture".into()),
            }
            return Ok(CaptureResult::Pending);
        }
        match (accepted, snapshot) {
            (true, Some(s)) if s.index == index => Ok(CaptureResult::Changed(s)),
            (true, None) if mode != SaveMode::Manual => Ok(CaptureResult::Unchanged),
            (false, None) => Ok(CaptureResult::Pending),
            _ => Err("Missing or mismatched plugin capture".into()),
        }
    }

    pub(super) fn finish_capture(&mut self, edit: Gesture, commit: bool) -> Result<(), String> {
        self.send(Call::FinishCapture { edit, commit }, DEADLINE)?;
        if !self.wait()? || self.gesture.is_some() || !self.map.healthy() {
            return Err("Plugin capture confirmation failed".into());
        }
        Ok(())
    }

    pub(super) fn ready_to_capture(&mut self) -> Result<bool, String> {
        if self.opening.is_some() {
            return Ok(false);
        }
        if self.deadline.is_some() {
            self.wait()?;
        }
        Ok(self.gesture.is_none())
    }

    pub(super) fn mapped(
        &mut self,
        request: super::mapped::Request,
    ) -> Result<super::mapped::Reply, String> {
        if self
            .devices
            .get(request.index)
            .is_none_or(|d| d.format != PluginFormat::Vst3)
        {
            return Err("Invalid VST3 mapping target".into());
        }
        if self.offline || !self.ready_to_capture()? {
            return Err("VST3 mapping unavailable during a pending gesture".into());
        }
        if request.window.is_some() && self.approved_views.get(request.index) != Some(&true) {
            return Err("An approved open editor is required".into());
        }
        self.send(Call::Mapped(request), DEADLINE)?;
        let mut reply = self.receive()?;
        let result = reply
            .1
            .as_mut()
            .ok()
            .map(|r| (r.mapped.take(), r.gesture.take()));
        if !self.accept_control(reply)? || !self.map.healthy() {
            return Err("VST3 mapping refused".into());
        }
        let Some((Some(values), staged)) = result else {
            return Err("Missing VST3 mapping response".into());
        };
        Ok((values?, staged))
    }

    fn poll_fault(&mut self, index: usize) -> Result<(), String> {
        // Never wait on the engine thread. A response queued before the
        // fault cannot publish gestures, editor keys or approval changes.
        let fallback = || processing_error(&self.devices, index);
        if let Some(end) = self.deadline {
            let end = end.min(Instant::now() + Duration::from_millis(250));
            self.deadline = Some(end);
            match self.rx.try_recv() {
                Ok((token, result)) if token == self.token && Instant::now() < end => {
                    result.map_err(|e| processing_report(&self.devices, index, e))?;
                    if self.fault_requested {
                        return Err(fallback());
                    }
                    self.token.seq += 1;
                    self.deadline = None;
                }
                Err(mpsc::TryRecvError::Empty) if Instant::now() < end => return Ok(()),
                _ => return Err(fallback()),
            }
        }
        self.fault_requested = true;
        self.send(Call::Idle(None), Duration::from_millis(250))
            .map_err(|e| processing_report(&self.devices, index, e))
    }

    fn check_exit(&mut self) -> Result<(), String> {
        if let Some(status) = self
            .child
            .as_mut()
            .unwrap()
            .try_wait()
            .map_err(|e| e.to_string())?
        {
            return Err(format!("Plugin worker exited unexpectedly: {status}"));
        }
        Ok(())
    }

    fn heartbeat(&mut self, now: Instant) -> Result<(), String> {
        // A single Windows STA callback can outlast a normal heartbeat.
        // Never move the admission anchor when another heartbeat succeeds.
        if self
            .startup
            .is_some_and(|start| now >= start + STARTUP_HEARTBEATS)
        {
            self.end_startup();
        }
        self.enqueue(Call::Idle(self.bindings.clone()), DEADLINE)
    }

    fn poll_deadline(&self) -> Option<Instant> {
        self.deadline
            .map(|end| self.startup.map_or(end, |start| start + STARTUP_LIMIT))
    }

    pub(super) fn poll(&mut self) -> Result<(), String> {
        if !self.map.healthy() {
            self.end_startup();
            if let Some(reason) = self.control_error.take() {
                return Err(reason);
            }
            if let Some(index) = self.map.failed_processor() {
                return self.poll_fault(index);
            }
            return Err("Plugin worker stopped or lost synchronization".into());
        }
        #[cfg(windows)]
        if self.startup.is_some() && self.map.audio_started() {
            self.end_startup();
        }
        if let Some(end) = self.poll_deadline() {
            match self.rx.try_recv() {
                Ok(reply) => {
                    let late_release = self.preparing_release;
                    if self.accept_before(reply, Some(end))? && late_release {
                        self.send(Call::Idle(self.bindings.clone()), DEADLINE)?;
                    }
                }
                Err(mpsc::TryRecvError::Empty) if Instant::now() < end => {
                    if self.startup.is_some() {
                        self.check_exit()?;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("Plugin control pipe closed or returned an invalid response".into());
                }
                Err(mpsc::TryRecvError::Empty) => {
                    return Err(if self.infos.is_empty() {
                        "Plugin initialization timed out"
                    } else if self.opening.is_some() {
                        "Opening the native plugin editor timed out"
                    } else {
                        "Plugin control timeout or invalid response"
                    }
                    .into());
                }
            }
        } else {
            self.check_exit()?;
            let now = Instant::now();
            if self.gesture.is_none() && now >= self.next {
                self.heartbeat(now)?;
            }
        }
        Ok(())
    }

    pub(super) fn verify(&mut self) -> Result<(), String> {
        if !self.map.healthy() {
            return Err("Plugin export processing failed or timed out".into());
        }
        if self.deadline.is_some() {
            self.wait()?;
        }
        self.send(Call::Idle(self.bindings.clone()), DEADLINE)?;
        self.wait()?;
        Ok(())
    }

    pub(super) fn can_open(&self) -> bool {
        self.map.healthy() && self.deadline.is_none() && self.gesture.is_none()
    }

    pub(super) fn can_place_editors(&self) -> bool {
        // poll() may just have consumed a response. Keep the next turn free
        // for an overdue heartbeat even if more geometry is already queued.
        !self.offline && self.can_open() && Instant::now() < self.next
    }

    pub(super) fn place_editors(&mut self, updates: Vec<Update>) -> Result<(), String> {
        self.send(Call::PlaceEditors(updates), DEADLINE)
    }

    pub(super) fn begin_open(&mut self, index: usize, embedded: bool) -> Result<(), String> {
        if !self.can_open() || !self.infos.get(index).is_some_and(|v| !v.editor_open) {
            return Err("The plugin is busy or its editor is already open".into());
        }
        if index == 0 {
            // A close and reopen can share the same worker generation.
            self.map.editor_signal().take();
        }
        self.send(
            Call::Editor {
                index,
                action: if embedded { "open_embedded" } else { "open" }.into(),
            },
            LOAD,
        )?;
        self.opening = Some(index);
        // Only the engine sees both the approved desktop ticket and the
        // current control sequence. No timestamp crosses this boundary.
        Trace::current()
            .slot(index)
            .value(Stage::OpenDispatch, self.token.seq);
        Ok(())
    }

    pub(super) fn editor(&mut self, index: usize, action: &str) -> Result<bool, String> {
        if self.deadline.is_some() {
            self.wait()?;
        }
        #[cfg(test)]
        if action == "open" {
            // Synchronous fixture setup only. Production opens through poll().
            self.begin_open(index, false)?;
            return self.wait();
        }
        self.send(
            Call::Editor {
                index,
                action: action.into(),
            },
            DEADLINE,
        )?;
        let accepted = self.wait()?;
        if accepted
            && matches!(action, "close" | "destroy")
            && self.infos.get(index).is_some_and(|s| !s.editor_open)
        {
            self.auto_save[index] = AutoSave::default();
        }
        Ok(accepted)
    }

    pub(super) fn restore(
        &mut self,
        index: usize,
        device: &Device,
        after: Option<&StateRef>,
    ) -> Result<(), String> {
        if self.offline || after.is_some_and(|s| !device.state_matches(s)) {
            return Err("Invalid plugin restore target".into());
        }
        if self.deadline.is_some() {
            self.wait()?;
        }
        if self.gesture.is_some() {
            return Err("Uncommitted plugin gesture during restore".into());
        }
        self.send(
            Call::Restore {
                index,
                instance: device.instance.clone(),
                before: device.state.clone(),
                after: after.cloned(),
            },
            DEADLINE,
        )?;
        if !self.wait()? || self.gesture.is_some() || !self.map.healthy() {
            return Err("Plugin state restore was rejected".into());
        }
        Ok(())
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.map.active.store(false, Ordering::Release);
        let mut child = self.child.take().unwrap();
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        if !self.stopping
            && self.deadline.is_some()
            && !self.infos.is_empty()
            && let Ok(reply) = self.rx.recv_timeout(Duration::from_millis(30))
        {
            let _ = self.accept(reply);
        }
        // A managed release already sent Stop. Project close can still
        // drop the group before the next managed exit poll.
        if self.stopping
            || (self.deadline.is_none()
                && self.tx.try_send((self.token.clone(), Call::Stop)).is_ok())
        {
            let end = Instant::now() + Duration::from_millis(150);
            while Instant::now() < end {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(3));
            }
        }
        let (finished, done) = mpsc::channel();
        #[cfg(test)]
        let defer = self.defer_exit.take();
        crate::plugins::reaper::retire(child, move || {
            // A silent test may delay the receipt only after actual exit.
            #[cfg(test)]
            if let Some(defer) = defer {
                let _ = defer.send(finished);
                return;
            }
            let _ = finished.send(());
        });
        if done.recv_timeout(Duration::from_millis(100)).is_err() {
            self.retiring.pending().push(super::PendingExit {
                generation: self.token.generation,
                instances: self.devices.iter().map(|d| d.instance.clone()).collect(),
                done,
            });
        }
    }
}

pub(crate) fn child() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    crate::plugins::macos::watch_owner()?;
    #[cfg(windows)]
    use windows_sys::Win32::System::{Com::*, Diagnostics::Debug::*};
    #[cfg(windows)]
    // SAFETY: only the private worker's owning thread initializes the UI apartment.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        if CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) < 0 {
            return Err("Cannot initialize plugin apartment".into());
        }
    }
    let result = serve().map_err(|e| e.to_string());
    // SAFETY: serve has torn down all controller and view bindings.
    #[cfg(windows)]
    unsafe {
        CoUninitialize()
    }
    result
}

// A single helper can pin and fingerprint the approved modules while the
// control thread receives and verifies a saved state. Always drain the input
// before reporting a binary failure, or the parent may still be writing it.
fn prepare_startup<S, B: Send>(
    overlap: bool,
    read: impl FnOnce() -> io::Result<S>,
    verify: impl Fn() -> B + Sync,
) -> io::Result<(S, B)> {
    if !overlap {
        return Ok((read()?, verify()));
    }
    thread::scope(|scope| {
        let Ok(task) = thread::Builder::new()
            .name("plugin-fingerprint".into())
            .spawn_scoped(scope, &verify)
        else {
            return Ok((read()?, verify()));
        };
        let states = read();
        let binaries = task
            .join()
            .map_err(|_| io::Error::other("Plugin binary verification failed"))?;
        Ok((states?, binaries))
    })
}

fn read_startup(
    input: &mut impl Read,
    devices: &[Device],
    initial: &mut [Option<Checkpoint>],
) -> io::Result<Vec<Option<Snapshot>>> {
    let mut states = Vec::with_capacity(devices.len());
    for (index, d) in devices.iter().enumerate() {
        states.push(
            d.state
                .as_ref()
                .map(|reference| receive_snapshot(input, reference, Trace::current().slot(index)))
                .transpose()?,
        );
    }
    read_initial(input, initial.iter_mut().flatten())?;
    // A freshly created processor may choose different defaults. Restore
    // the verified startup bytes if the project has no saved state yet.
    for ((device, state), old) in devices.iter().zip(&mut states).zip(initial) {
        if let Some(c) = old {
            if !device.state_matches(&c.reference) {
                return Err(io::Error::other("Invalid plugin undo checkpoint"));
            }
            if state.is_none() {
                *state = c.bytes.take().map(Arc::unwrap_or_clone);
            }
        }
    }
    Ok(states)
}

fn serve() -> io::Result<()> {
    #[cfg(windows)]
    let (mut input, mut output) = crate::plugins::native_ipc::receive(
        windows_sys::Win32::Storage::FileSystem::FILE_TYPE_PIPE,
    )?;
    #[cfg(target_os = "macos")]
    let (mut input, mut output) = (io::stdin(), io::stdout());
    #[cfg(test)]
    {
        output.write_all(b"VTH1")?;
        output.flush()?;
    }
    let (mut token, start): (Token, Call) = read_frame(&mut input)?;
    let Call::Start {
        mode,
        mut initial,
        mapping_bytes,
        rate,
        devices,
        offline,
    } = start
    else {
        return Err(io::Error::other("Missing plugin start"));
    };
    let response_limit = reply_limit(&devices);
    let layout = match check_transport(token.version, mapping_bytes, &devices) {
        Ok(layout) => layout,
        Err(error) => return write_frame(&mut output, &(token, Reply::Err(error))),
    };
    if token.seq != 0
        || token.scope.len() != 32
        || !token.scope.bytes().all(|c| c.is_ascii_hexdigit())
        || devices.iter().any(|d| {
            !d.format.valid_id(&d.class_id) || d.state.as_ref().is_some_and(|s| !d.state_matches(s))
        })
        || (!initial.is_empty() && (offline || initial.len() != devices.len()))
        || !(1..=768000).contains(&rate)
    {
        return Err(io::Error::other("Invalid plugin handshake"));
    }
    #[cfg(target_os = "macos")]
    mode.check_startup(crate::audio::media::ara::Inheritance::present())
        .map_err(io::Error::other)?;
    let map = match Mapping::open(&token.scope, false, layout) {
        Ok(map) => map,
        Err(error) => return write_frame(&mut output, &(token, Reply::Err(error))),
    };
    #[cfg(not(test))]
    let mut packet = match layout.packet() {
        Ok(packet) => packet,
        Err(error) => return write_frame(&mut output, &(token, Reply::Err(error))),
    };
    let mut mode = mode;
    let trace = if offline || cfg!(test) || !matches!(mode, ara::Mode::Rack) {
        Trace::default()
    } else {
        Trace::worker(token.generation)
    };
    let overlap = !offline && initial.is_empty() && devices.iter().any(|d| d.state.is_some());
    let (states, binaries) = prepare_startup(
        overlap,
        || {
            let states = trace.scope(|| read_startup(&mut input, &devices, &mut initial))?;
            mode.read_archive(&mut input)?;
            Ok(states)
        },
        #[cfg(not(test))]
        || trace.scope(|| super::worker::Rack::verify(&devices)),
        #[cfg(test)]
        || Ok(()),
    )?;
    let loaded: Result<_, String> = binaries.and_then(|verified| {
        let opened = mode.open(&devices, &initial, token.generation, rate)?;
        let requested = opened.is_some();
        #[cfg(test)]
        let () = verified;
        let rack = trace.scope(|| {
            super::worker::Rack::start(
                &devices,
                states,
                rate,
                offline,
                #[cfg(not(test))]
                verified,
                opened,
            )
        })?;
        let bound = rack.has_document();
        if requested != bound {
            return Err("ARA companion binding was not confirmed.".into());
        }
        Ok((rack, bound))
    });
    let (mut rack, is_ara) = match loaded {
        Ok(r) => r,
        Err(e) => return write_frame(&mut output, &(token, Reply::Err(e))),
    };
    let readback = trace.span(Stage::StateReadback);
    let mut bindings = match Binding::probe(&mut rack, &devices) {
        Ok(b) => b,
        Err(e) => return write_frame(&mut output, &(token, Reply::Err(e))),
    };
    for ((binding, device), old) in bindings.iter_mut().zip(&devices).zip(initial) {
        if let Some(c) = old {
            if device.state.is_some() {
                binding.initial = Some(c);
            } else if binding.initial.as_ref().map(|v| &v.reference) != Some(&c.reference) {
                return write_frame(
                    &mut output,
                    &(
                        token,
                        Reply::Err("Plugin initial checkpoint readback mismatch".into()),
                    ),
                );
            }
        }
    }
    readback.finish(true);
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        while let Ok(message) = read_frame::<(Token, Call)>(&mut input) {
            let state = if let Call::Restore {
                after: Some(reference),
                ..
            } = &message.1
            {
                let Ok(state) = read_snapshot(&mut input, reference) else {
                    break;
                };
                Some(state)
            } else {
                None
            };
            if tx.send((message, state)).is_err() {
                break;
            }
        }
    });
    #[cfg(not(test))]
    let generation = token.generation;
    #[cfg(not(test))]
    let mut processors = rack.processors();
    // Only the worker may defer consuming blocks during state I/O. The
    // engine callback sees the same bounded, nonblocking queues as before.
    let exclusive = std::sync::Mutex::new(super::worker::ProcessingGate::default());
    thread::scope(|scope| {
        #[cfg(test)]
        let _ = scope;
        #[cfg(not(test))]
        {
            let running = map.clone();
            let gate = &exclusive;
            let has_vst = devices
                .iter()
                .any(|d| matches!(d.format, PluginFormat::Vst2 | PluginFormat::Vst3));
            scope.spawn(move || {
                while running.healthy() {
                    if !gate.try_lock().is_ok_and(|mut guard| {
                        // Every pending change must reach its processing-thread
                        // stop, even while another slot is still waiting.
                        let mut ready = true;
                        for p in &mut processors {
                            ready &= p.ready();
                        }
                        if !ready
                            || !guard.can_consume(&running, has_vst, || {
                                for p in &mut processors {
                                    p.stop_sounds();
                                }
                            })
                        {
                            return false;
                        }
                        running.consume(generation, &mut packet, |packet| {
                            let b = &packet.block;
                            b.changes[..b.points as usize]
                                .iter()
                                .all(|p| usize::from(p.stage) < processors.len())
                                && processors.iter_mut().enumerate().all(|(i, p)| {
                                    let ok = p.process(packet);
                                    if !ok {
                                        running.processor_failed(i);
                                    }
                                    ok
                                })
                        })
                    }) {
                        thread::sleep(Duration::from_micros(150));
                    }
                }
                // A revoked mapping may end the loop while the owner is
                // still inside getState or setState. Serialize teardown too.
                if let Ok(_guard) = gate.lock() {
                    for processor in &mut processors {
                        processor.stop()
                    }
                }
            });
        }
        let result = (|| {
            let mut accepted = true;
            let mut editor_error = None;
            #[cfg(all(windows, not(test)))]
            let mut mouse = super::mouse::Observer::default();
            let mut placement_failures = vec![false; devices.len()];
            let mut observe = false;
            let mut release = None::<(Vec<_>, bool)>;
            let mut capture: Option<(usize, SaveMode)> = None;
            let mut mapping: Option<super::mapped::Request> = None;
            let mut document = is_ara.then_some(ara::Reply::Bound);
            let mut checkpoint_edit = None;
            loop {
                let mut prepared = None;
                let inspected = exclusive
                    .lock()
                    .map_err(|_| "Plugin processor failed".to_string())
                    .and_then(|_guard| {
                        #[cfg(not(test))]
                        let mut guard = _guard;
                        #[cfg(not(test))]
                        rack.service(&mut guard, &map);
                        rack.inspect()
                    });
                let reply = inspected.and_then(|mut infos| {
                    for (info, binding) in infos.iter_mut().zip(&bindings) {
                        info.history = binding.enabled;
                        if token.seq == 0 && !offline {
                            info.initial.clone_from(&binding.initial);
                        }
                    }
                    let mut gesture = checkpoint_edit.take();
                    let mut capture_error = None;
                    let mut mapped = None;
                    let mut release_error = None;
                    if let Some((expected, hold)) = release.take() {
                        let guard = exclusive.lock().map_err(|_| "Plugin processor failed")?;
                        release_error = if offline || !map.healthy() || map.pending_input() {
                            Some(format!(
                                "{} [stage=prepare] Plugin worker is busy or unavailable.",
                                devices[0].instance
                            ))
                        } else {
                            idle::unchanged(&mut rack, &devices, &bindings, &expected).err()
                        };
                        accepted = release_error.is_none();
                        // A desktop preflight must resume dispatch immediately,
                        // even if the desktop never asks to close again.
                        if hold && accepted {
                            prepared = Some(guard);
                        }
                    } else if let Some(request) = mapping.take() {
                        mapped = Some(
                            bindings[request.index]
                                .mapped(&mut rack, request, &exclusive)
                                .map(|(values, staged)| {
                                    gesture = staged;
                                    values
                                }),
                        );
                    } else if let Some((index, mode)) = capture.take() {
                        let view = &infos[index];
                        if !mode.allows(view) {
                            accepted = false;
                        } else {
                            let _guard = exclusive.lock().map_err(|_| "Plugin processor failed")?;
                            match bindings[index].gesture(&mut rack, index, Some(mode)) {
                                CaptureResult::Changed(g) => gesture = Some(g),
                                CaptureResult::Unchanged => {}
                                CaptureResult::Pending => accepted = false,
                                CaptureResult::Unreadable(e) => {
                                    capture_error = Some((index, e));
                                    accepted = false;
                                }
                            }
                        }
                    } else if observe {
                        let _guard = exclusive.lock().map_err(|_| "Plugin processor failed")?;
                        for (index, binding) in bindings.iter_mut().enumerate() {
                            if devices[index].format != PluginFormat::Vst3 {
                                continue;
                            }
                            match binding.gesture(&mut rack, index, None) {
                                CaptureResult::Changed(g) if is_ara => {
                                    // Drain the native notification without advancing the
                                    // saved preimage. A document and its companion state
                                    // are published only by an explicit paired checkpoint.
                                    binding.finish_capture(&g, false)?;
                                }
                                CaptureResult::Changed(g) => gesture = Some(g),
                                CaptureResult::Unreadable(e) => {
                                    capture_error = Some((index, e));
                                }
                                _ => continue,
                            }
                            break;
                        }
                    }
                    if capture_error.is_some() {
                        // A stream can be temporarily unreadable. Recheck for
                        // sticky native faults before keeping the group alive.
                        let _guard = exclusive.lock().map_err(|_| "Plugin processor failed")?;
                        let refreshed = rack.inspect()?;
                        for (info, mut next) in infos.iter_mut().zip(refreshed) {
                            next.history = info.history;
                            if next.parameters.is_empty() {
                                next.parameters = std::mem::take(&mut info.parameters);
                            }
                            if next.keys.is_empty() {
                                next.keys = std::mem::take(&mut info.keys);
                            }
                            *info = next;
                        }
                    }
                    Ok(Response {
                        ara: document.take(),
                        capture_error,
                        editor_error: editor_error.take(),
                        release_error,
                        placement_failures: take_placement_failures(&mut placement_failures),
                        mapped,
                        infos,
                        accepted,
                        gesture,
                    })
                });
                #[cfg(all(windows, not(test)))]
                let instrument_open = !offline
                    && reply
                        .as_ref()
                        .is_ok_and(|r| r.infos.first().is_some_and(Info::open_instrument));
                #[cfg(all(windows, test))]
                if devices[0].instance == "noisy" {
                    tests::native_stdio_noise()?;
                }
                write_bounded_frame(&mut output, &(&token, &reply), response_limit)?;
                if let Ok(Response {
                    ara: Some(ara::Reply::Saved { bytes, .. }),
                    ..
                }) = &reply
                {
                    output.write_all(bytes)?;
                    output.flush()?;
                }
                if token.seq == 0
                    && !offline
                    && let Ok(first) = &reply
                {
                    write_initial(
                        &mut output,
                        first.infos.iter().filter_map(|i| i.initial.as_ref()),
                    )?;
                }
                if let Ok(Response {
                    gesture: Some(g), ..
                }) = &reply
                {
                    write_snapshot(&mut output, g.state.as_ref().unwrap())?;
                }
                if reply.is_err() {
                    return Ok(());
                }
                // Do not retain the document and companion payloads while idle.
                drop(reply);
                token.seq += 1;
                let ((request, call), state) = loop {
                    // A clean vote freezes processing and window dispatch until
                    // the engine commits Stop or resumes the ordinary pipe.
                    if prepared.is_some() {
                        match rx.recv() {
                            Ok(pair) => break pair,
                            Err(_) => return Ok(()),
                        }
                    }
                    #[cfg(all(windows, not(test)))]
                    mouse.target(if instrument_open {
                        rack.instrument_frame()
                    } else {
                        None
                    });
                    rack.pump(&mut placement_failures);
                    #[cfg(not(test))]
                    if let Ok(mut guard) = exclusive.try_lock() {
                        rack.service(&mut guard, &map);
                    }
                    #[cfg(all(windows, not(test)))]
                    if instrument_open {
                        map.editor_signal().publish(mouse.poll());
                    }
                    match rx.recv_timeout(Duration::from_millis(5)) {
                        Ok(pair) => break pair,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
                        Err(_) => {
                            if !map.healthy() && map.failed_processor().is_none() {
                                return Ok(());
                            }
                        }
                    }
                };
                if request != token {
                    return Err(io::Error::other("Invalid plugin control sequence"));
                }
                if prepared.is_some() && matches!(call, Call::Stop) {
                    map.active.store(false, Ordering::Release);
                }
                drop(prepared);
                if let Some(index) = map.failed_processor() {
                    // A faulted mapping is silent. Never execute a queued edit
                    // after the failure, only return a scoped diagnostic.
                    let _guard = exclusive
                        .lock()
                        .map_err(|_| io::Error::other("Plugin processor failed"))?;
                    let error = rack
                        .inspect()
                        .err()
                        .unwrap_or_else(|| processing_error(&devices, index));
                    return write_frame(&mut output, &(token, Reply::Err(error)));
                }
                ara::check_call(is_ara, offline, &call)?;
                observe = !offline && matches!(call, Call::Idle(_) | Call::Editor { .. });
                accepted = match call {
                    Call::Archive { checkpoint } => {
                        let result = {
                            let _guard = exclusive
                                .lock()
                                .map_err(|_| io::Error::other("Plugin processor failed"))?;
                            ara::capture(&mut rack, &mut bindings[0], checkpoint)
                        };
                        // Inspect again on the next pass before returning even
                        // a recoverable refusal. A sticky fault retires the rack.
                        let accepted = result.is_ok();
                        document = Some(match result {
                            Ok((bytes, edit)) => {
                                checkpoint_edit = edit;
                                ara::Reply::saved(bytes)
                            }
                            Err(reason) => ara::Reply::Refused(reason),
                        });
                        accepted
                    }
                    Call::PrepareRelease { expected, hold } => {
                        release = Some((expected, hold));
                        false
                    }
                    Call::Mapped(request) => {
                        if offline
                            || !devices
                                .get(request.index)
                                .is_some_and(|d| d.format == PluginFormat::Vst3)
                        {
                            return Err(io::Error::other("Invalid VST3 mapping target"));
                        }
                        mapping = Some(request);
                        true
                    }
                    Call::Capture(index) | Call::CheckEditor { index, .. } => {
                        if offline || !bindings.get(index).is_some_and(|b| b.enabled) {
                            return Err(io::Error::other("Invalid plugin capture request"));
                        }
                        let mode = match call {
                            Call::CheckEditor { on_blur, .. } => {
                                if devices[index].format != PluginFormat::Vst3 {
                                    return Err(io::Error::other("Invalid editor capture request"));
                                }
                                if on_blur {
                                    SaveMode::FocusLoss
                                } else {
                                    SaveMode::Close
                                }
                            }
                            _ => SaveMode::Manual,
                        };
                        capture = Some((index, mode));
                        true
                    }
                    Call::Idle(map) => {
                        rack.bindings(map.as_ref());
                        true
                    }
                    Call::FinishCapture { edit, commit } => {
                        let binding = bindings
                            .get_mut(edit.index)
                            .filter(|_| !offline)
                            .ok_or_else(|| io::Error::other("Invalid plugin confirmation"))?;
                        binding
                            .finish_capture(&edit, commit)
                            .map_err(io::Error::other)?;
                        true
                    }
                    Call::Editor { .. } if offline => false,
                    Call::Editor { index, action } => {
                        #[cfg(test)]
                        let result = rack.fixture_editor(index, &action);
                        #[cfg(not(test))]
                        let result = if action == "open_embedded" {
                            trace
                                .slot(index)
                                .request(token.seq)
                                .scope(|| rack.editor(index, &action))
                        } else {
                            rack.editor(index, &action)
                        };
                        match result {
                            Ok(accepted) => accepted,
                            Err(detail) => {
                                // A view may fail to attach to a healthy processor.
                                editor_error = Some(detail);
                                false
                            }
                        }
                    }
                    Call::PlaceEditors(updates) => {
                        apply_placements(&mut rack, updates, &mut placement_failures, offline)?;
                        true
                    }
                    Call::Restore {
                        index,
                        instance,
                        before,
                        after,
                    } => {
                        if offline
                            || devices.get(index).is_none_or(|device| {
                                after.as_ref().is_some_and(|s| !device.state_matches(s))
                            })
                        {
                            return Err(io::Error::other("Invalid plugin restore target"));
                        }
                        let _guard = exclusive
                            .lock()
                            .map_err(|_| io::Error::other("Plugin processor failed"))?;
                        let outcome = bindings
                            .get_mut(index)
                            .ok_or_else(|| "Unknown plugin instance".to_string())
                            .and_then(|b| {
                                b.restore(&mut rack, index, &instance, before, after, state)
                            });
                        if let Err(e) = outcome {
                            return write_frame(&mut output, &(token, Reply::Err(e)));
                        }
                        true
                    }
                    Call::Stop => return Ok(()),
                    Call::Start { .. } => return Err(io::Error::other("Duplicate plugin start")),
                    #[cfg(test)]
                    Call::Stall => {
                        thread::sleep(Duration::from_secs(30));
                        false
                    }
                    #[cfg(test)]
                    Call::Exit => return Ok(()),
                    #[cfg(test)]
                    Call::Stale => {
                        token.generation = token.generation.wrapping_sub(1);
                        let stale = Reply::Err("Stale payload".into());
                        return write_frame(&mut output, &(token, stale));
                    }
                };
            }
        })();
        map.active.store(false, Ordering::Release);
        result
    })
}

#[test]
#[ignore = "Private silent worker fixture"]
fn fixture() {
    child().unwrap()
}

#[cfg(test)]
mod tests;
