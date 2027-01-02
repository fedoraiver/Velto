//! Session-owned native execution grants. Each grant is consumed by exactly
//! one process launch and is never reconstructed from project identifiers.
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use super::trust::{self, Purpose};
use super::{
    Lang, Manager,
    trust::{Identity, Permit},
};
use crate::{
    model::{
        Project,
        plugins::{PluginFormat, PluginModule},
        routing::Insert,
    },
    plugin_state::{Index, Snapshot, StateRef, resources::Store},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex, MutexGuard, atomic::Ordering, mpsc},
    thread::JoinHandle,
};
use velto_protocol::plugins::DeclaredIo;

pub(crate) mod ara;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod audio_unit;
#[cfg(any(
    test,
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod bridge;
mod buses;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[path = "worker/cocoa.rs"]
mod cocoa;

/// ABI 9 also describes bridges with no Cocoa editor. A symbol check cannot
/// authorize a VST3 or ARA view until the bridge can prove this capability.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(crate) const fn macos_editor_ready() -> bool {
    false
}
#[cfg(all(target_os = "macos", target_arch = "aarch64", not(test)))]
pub(crate) fn confirm_cocoa_editor(lang: Lang, message: &str) -> bool {
    super::macos::alert(lang, message)
}
mod diagnostic;
use diagnostic::Diagnostic;
mod idle;
mod mapped;
#[cfg(all(windows, target_arch = "x86_64", not(test)))]
#[path = "worker/mouse.rs"]
mod mouse;
pub(crate) use mapped::{MappingTarget, WindowField, same_normalized};
pub(crate) mod offline;
mod placement;
pub(crate) use placement::{EditorDesktop, EditorPlacement, EditorView};
mod plan;
#[path = "worker/pointer.rs"]
mod pointer;
pub(crate) use pointer::EditorActivity;
mod recovery;
use buses::Buses;
mod schedule;
pub(crate) use schedule::Schedule;
pub(crate) mod shared;
mod state;
pub(crate) use plan::Plan;
pub(crate) use state::SaveMode;
use state::{AutoSave, CaptureResult};
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod ipc;
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(crate) use ipc::child;
#[cfg(all(
    not(test),
    any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )
))]
mod clap;
#[cfg(all(test, target_pointer_width = "64"))]
#[path = "clap/tests.rs"]
mod clap;
#[cfg(all(
    not(test),
    any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )
))]
mod native;
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(crate) mod vst2;
#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod worker;
#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
mod ipc {
    use super::*;
    pub(super) struct Worker {
        pub(super) infos: Vec<Info>,
        pub(super) map: std::sync::Arc<shared::Mapping>,
        pub(super) gesture: Option<Gesture>,
        pub(super) opening: Option<usize>,
        pub(super) editor_error: Option<(usize, String)>,
        pub(super) control_error: Option<String>,
        pub(super) bindings: Option<Bindings>,
        pub(super) approved_views: Vec<bool>,
        pub(super) placements: Vec<placement::Slot>,
        pub(super) auto_save: Vec<AutoSave>,
    }
    impl Worker {
        pub(super) fn launch(
            _: u64,
            _: u32,
            _: &[Device],
            _: Store,
            _: bool,
            _: Vec<Option<Checkpoint>>,
        ) -> Result<Self, String> {
            Err(UNAVAILABLE.into())
        }
        pub(super) fn verify(&mut self) -> Result<(), String> {
            Err(UNAVAILABLE.into())
        }
        pub(super) fn poll(&mut self) -> Result<(), String> {
            Err(UNAVAILABLE.into())
        }
        pub(super) fn fail_control(&mut self, _: &str) {
            self.map.fail();
        }
        pub(super) fn can_open(&self) -> bool {
            false
        }
        pub(super) fn can_place_editors(&self) -> bool {
            false
        }
        pub(super) fn begin_open(&mut self, _: usize, _: bool) -> Result<(), String> {
            Err(UNAVAILABLE.into())
        }
        pub(super) fn editor(&mut self, _: usize, _: &str) -> Result<bool, String> {
            Err(UNAVAILABLE.into())
        }
        pub(super) fn place_editors(&mut self, _: Vec<placement::Update>) -> Result<(), String> {
            Err(UNAVAILABLE.into())
        }
        pub(super) fn ready_to_capture(&mut self) -> Result<bool, String> {
            Err(UNAVAILABLE.into())
        }
        pub(super) fn capture(&mut self, _: usize, _: SaveMode) -> Result<CaptureResult, String> {
            Err(UNAVAILABLE.into())
        }
        pub(super) fn mapped(&mut self, _: mapped::Request) -> Result<mapped::Reply, String> {
            Err(UNAVAILABLE.into())
        }
        pub(super) fn restore(
            &mut self,
            _: usize,
            _: &Device,
            _: Option<&StateRef>,
        ) -> Result<(), String> {
            Err(UNAVAILABLE.into())
        }
    }
}

#[cfg(not(all(
    not(test),
    any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )
)))]
const UNAVAILABLE: &str = "Native plug-in hosting requires Windows x64 or macOS arm64.";

fn check_format(format: PluginFormat) -> Result<(), &'static str> {
    #[cfg(all(
        not(test),
        any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        )
    ))]
    {
        match format {
            #[cfg(target_os = "macos")]
            PluginFormat::Auv2 | PluginFormat::Auv3 => Ok(()),
            #[cfg(windows)]
            PluginFormat::Auv2 | PluginFormat::Auv3 => {
                Err("Audio Units require the macOS arm64 host.")
            }
            PluginFormat::Vst2 | PluginFormat::Clap => Ok(()),
            PluginFormat::Vst3 => bridge::path()
                .and_then(|path| bridge::check(&path))
                .map_err(bridge::Problem::message),
        }
    }
    #[cfg(not(all(
        not(test),
        any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        )
    )))]
    {
        let _ = format;
        Err(UNAVAILABLE)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Device {
    format: PluginFormat,
    buses: Buses,
    instance: String,
    class_id: String,
    module_id: String,
    fingerprint: String,
    path: String,
    slot: String,
    position: usize,
    state: Option<StateRef>,
}

impl Device {
    fn trust_identity(&self) -> Identity {
        Identity::new(
            self.format,
            &self.class_id,
            &self.module_id,
            &self.path,
            &self.fingerprint,
        )
    }

    fn matches_slot(&self, slot: &Insert, states: &Index) -> bool {
        slot.id == self.slot
            && slot.device.as_ref().is_some_and(|v| {
                !v.bypassed
                    && v.instance_id == self.instance
                    && v.format == self.format
                    && v.class_id == self.class_id
                    && v.fingerprint.as_ref() == Some(&self.fingerprint)
            })
            && self.state.as_ref() == states.get(&self.instance)
    }

    fn plugin_id(&self) -> String {
        self.format.plugin_id(&self.class_id)
    }

    fn state_matches(&self, state: &StateRef) -> bool {
        state.plugin == self.plugin_id()
            && state.version == 1
            && (self.format == PluginFormat::Vst3 || state.controller.is_none())
    }
}

fn pinned_module<'a>(
    manager: &'a Manager,
    format: PluginFormat,
    class_id: &str,
    fingerprint: &str,
) -> Option<&'a PluginModule> {
    if !manager.catalog.discovered || manager.catalog.error.is_some() || manager.job.is_some() {
        return None;
    }
    manager.catalog.modules.iter().find(|m| {
        m.error.is_none()
            && m.format == format
            && (!format.is_audio_unit()
                || m.scan
                    .is_some_and(|s| s.outcome == velto_protocol::plugins::ScanOutcome::Success))
            && m.fingerprint.as_deref() == Some(fingerprint)
            && m.classes.iter().any(|c| c.cid == class_id)
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Bindings {
    index: usize,
    epoch: u64,
    sequences: Vec<[u32; 8]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Key {
    pub epoch: u64,
    pub index: usize,
}

#[derive(Clone, Serialize, Deserialize)]
struct Param {
    id: u32,
    value: f64,
    steps: u32,
    automatable: bool,
    declared_automatable: bool,
    title: String,
}

// The reference crosses the private JSON channel. Bounded opaque bytes
// follow separately and never enter the public host list or project text.
#[derive(Clone, Serialize, Deserialize)]
struct Checkpoint {
    reference: StateRef,
    #[serde(skip)]
    bytes: Option<std::sync::Arc<Snapshot>>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Info {
    plugin_version: Option<String>,
    /// The live VST2 channel counts, before grouping channels into buses.
    pub declared_io: Option<DeclaredIo>,
    audio_inputs: u32,
    audio_outputs: u32,
    initial: Option<Checkpoint>,
    latency_frames: usize,
    tail_frames: u32,
    parameters: Vec<Param>,
    instrument: bool,
    editor_supported: bool,
    editor_open: bool,
    editor_metrics: Option<velto_protocol::editor_surface::EditorMetrics>,
    editor_focused: bool,
    text_input: bool,
    keys: Vec<Key>,
    history: bool,
}

// A mono bus and a stereo bus occupy the same routing index. Keep the
// original counts across status updates and restarts, even without a worker.
#[derive(Clone, Copy, PartialEq, Eq)]
struct BusLayout {
    inputs: u32,
    outputs: u32,
    declared_io: Option<DeclaredIo>,
}

impl Info {
    fn layout(&self) -> BusLayout {
        BusLayout {
            inputs: self.audio_inputs,
            outputs: self.audio_outputs,
            declared_io: self.declared_io,
        }
    }

    fn open_instrument(&self) -> bool {
        self.instrument && self.editor_supported && self.editor_open
    }

    fn listing(&self, device: &Device, can_auto_save: bool, auto_save: &AutoSave) -> Value {
        let history = if !self.history {
            "unavailable"
        } else if device.format == PluginFormat::Vst3 {
            "notified_gestures"
        } else {
            "explicit_capture"
        };
        json!({
            "instance": device.instance, "format": device.format, "plugin_id": device.plugin_id(),
            "module_id": device.module_id, "class_id": device.class_id, "fingerprint": device.fingerprint,
            "plugin_version": self.plugin_version, "declared_io": self.declared_io,
            "audio_inputs": self.audio_inputs, "audio_outputs": self.audio_outputs,
            "latency_frames": self.latency_frames, "tail_frames": self.tail_frames,
            "parameters": self.parameters, "instrument": self.instrument,
            "editor_supported": self.editor_supported, "editor_open": self.editor_open,
            "editor_focused": self.editor_focused, "text_input": self.text_input,
            "editor_metrics": self.editor_metrics, "state_history": history,
            "can_save_state": self.history, "can_auto_save": can_auto_save,
            "auto_save": auto_save.enabled, "auto_save_error": auto_save.error,
            "state_version": device.state.as_ref().map(|s| s.version)
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Gesture {
    index: usize,
    instance: String,
    before: Option<StateRef>,
    after: StateRef,
    #[serde(skip)]
    state: Option<Snapshot>,
}

#[derive(Clone, PartialEq, Eq)]
struct Chain {
    track: String,
    devices: Vec<Device>,
}

impl Chain {
    fn accepts_editor_preview(
        &self,
        info: &Info,
        approved: bool,
        p: &Project,
        states: &Index,
    ) -> bool {
        approved && info.open_instrument() && self.current(p, states)
    }

    fn check_available(&self) -> Result<(), String> {
        for format in [
            PluginFormat::Vst3,
            PluginFormat::Clap,
            PluginFormat::Vst2,
            PluginFormat::Auv2,
            PluginFormat::Auv3,
        ] {
            if self.devices.iter().any(|d| d.format == format) {
                check_format(format)?;
            }
        }
        Ok(())
    }
    fn contains(&self, id: &str) -> bool {
        self.devices.iter().any(|d| d.instance == id)
    }
    fn current(&self, p: &Project, states: &Index) -> bool {
        let Some(track) = p.tracks.iter().find(|t| t.id == self.track) else {
            return false;
        };
        self.devices.iter().all(|d| {
            track
                .inserts
                .get(d.position)
                .is_some_and(|slot| d.matches_slot(slot, states))
        })
    }

    // Only a running effect chain can move as a unit. A hosted instrument
    // already occupies slot zero, so any shift would displace it.
    fn shift_effects(
        &mut self,
        p: &Project,
        states: &Index,
        manager: &Manager,
        infos: &[Info],
    ) -> bool {
        let Some(first) = self.devices.first() else {
            return false;
        };
        let Some(track) = p.tracks.iter().find(|t| t.id == self.track) else {
            return false;
        };
        let Some(start) = track.inserts.iter().position(|slot| slot.id == first.slot) else {
            return false;
        };
        if start == first.position
            || infos.len() != self.devices.len()
            || infos.iter().any(|info| info.instrument)
        {
            return false;
        }
        let Some(slots) = track.inserts.get(start..start + self.devices.len()) else {
            return false;
        };
        for (offset, (d, slot)) in self.devices.iter().zip(slots).enumerate() {
            if d.position != first.position + offset
                || !d.matches_slot(slot, states)
                || pinned_module(manager, d.format, &d.class_id, &d.fingerprint)
                    .is_none_or(|m| m.id != d.module_id || m.path != d.path)
            {
                return false;
            }
        }
        for (offset, device) in self.devices.iter_mut().enumerate() {
            device.position = start + offset;
        }
        true
    }
}

struct Group {
    generation: u64,
    chain: Chain,
    rate: u32,
    worker: ipc::Worker,
}

// The whole chain crosses the process boundary once. Both quantities are
// in frames at Group::rate. Convert to milliseconds as frames * 1000 / rate.
struct GroupLatency {
    native_frames: usize,
    pipeline_frames: usize,
}

impl GroupLatency {
    fn total_frames(&self) -> usize {
        self.native_frames + self.pipeline_frames
    }
}

// Keep the compensation and source kind after killing a failed process.
// This record owns no handle, mapping, editor binding or permission.
struct Fallback {
    generation: u64,
    // Keep the original worker fault through later requests and failed retries.
    error: Option<String>,
    chain: Chain,
    latency: usize,
    instrument: bool,
    initial: Vec<Option<Checkpoint>>,
    tail_frames: usize,
    layouts: Vec<BusLayout>,
}

impl Group {
    fn editor_activity(&self, project: &Project, states: &Index) -> EditorActivity {
        // The mapping belongs to this generation only. Wait for the open
        // reply, then require its actual approval and the current placement.
        let worker = &self.worker;
        if worker.opening == Some(0) {
            return EditorActivity::Idle;
        }
        let activity = worker.map.editor_signal().take();
        if activity != EditorActivity::Idle
            && self.ready()
            && self.chain.accepts_editor_preview(
                &worker.infos[0],
                worker.approved_views.first() == Some(&true),
                project,
                states,
            )
        {
            activity
        } else {
            EditorActivity::Idle
        }
    }

    fn fallback(&self, cause: Option<&str>) -> Option<Fallback> {
        Some(Fallback {
            generation: self.generation,
            error: self
                .worker
                .control_error
                .as_deref()
                .or(cause)
                .map(recovery::retained_error),
            chain: self.chain.clone(),
            latency: self.latency(false).total_frames(),
            instrument: self.worker.infos.first()?.instrument,
            initial: self
                .worker
                .infos
                .iter()
                .map(|i| i.initial.clone())
                .collect(),
            tail_frames: self
                .worker
                .infos
                .iter()
                .map(|i| i.tail_frames as usize)
                .sum(),
            layouts: self.worker.infos.iter().map(Info::layout).collect(),
        })
    }
    fn latency(&self, offline: bool) -> GroupLatency {
        GroupLatency {
            native_frames: self.worker.infos.iter().map(|i| i.latency_frames).sum(),
            pipeline_frames: if offline {
                0
            } else {
                shared::live_pipeline_frames(self.rate)
            },
        }
    }
    fn ready(&self) -> bool {
        !self.worker.infos.is_empty() && self.worker.map.healthy()
    }
}

// An authenticated desktop request is ready immediately. Both paths still
// consume one decision and revalidate the target on the control thread.
pub(crate) enum LocalDecision<T> {
    TrustedDesktop(T),
    Prompt(JoinHandle<T>),
}

impl<T> LocalDecision<T> {
    pub(crate) fn is_finished(&self) -> bool {
        match self {
            Self::TrustedDesktop(_) => true,
            Self::Prompt(handle) => handle.is_finished(),
        }
    }

    pub(crate) fn resolve(self) -> std::thread::Result<T> {
        match self {
            Self::TrustedDesktop(value) => Ok(value),
            Self::Prompt(handle) => handle.join(),
        }
    }
}

fn launch_decision(
    trusted_desktop: bool,
    devices: &[Device],
    prompt: impl FnOnce(&[Device]) -> Option<Permit> + Send + 'static,
) -> Result<LocalDecision<Option<Permit>>, String> {
    if trusted_desktop {
        return Ok(LocalDecision::TrustedDesktop(Some(Permit::once())));
    }
    let devices = devices.to_vec();
    std::thread::Builder::new()
        .name("plugin-permission".into())
        .spawn(move || prompt(&devices))
        .map(LocalDecision::Prompt)
        .map_err(|e| e.to_string())
}

struct Approval {
    project_id: String,
    generation: u64,
    #[cfg(all(windows, target_arch = "x86_64"))]
    warm: Option<ipc::prewarm::Pending>,
    restart: Option<u64>,
    revision: u64,
    chain: Chain,
    isolated: bool,
    instance: String,
    decision: LocalDecision<Option<Permit>>,
}

#[derive(Debug, PartialEq)]
enum HostError {
    ApprovalDenied,
    Startup(String),
    Other(String),
}

struct PendingExit {
    generation: u64,
    instances: Vec<String>,
    done: mpsc::Receiver<()>,
}

// All removals (including failed admission, retain and project close) pass
// through Worker::drop. Keep their exit receipts with the owning session.
#[derive(Clone, Default)]
struct Retiring(Arc<Mutex<Vec<PendingExit>>>);

impl Retiring {
    fn pending(&self) -> MutexGuard<'_, Vec<PendingExit>> {
        let mut exits = self.0.lock().unwrap();
        // Disconnection alone is never proof that the child exited.
        exits.retain(|exit| exit.done.try_recv().is_err());
        exits
    }

    fn contains(&self, id: &str, generation: Option<u64>) -> bool {
        self.pending().iter().any(|exit| {
            generation.is_none_or(|n| exit.generation == n)
                && exit.instances.iter().any(|instance| instance == id)
        })
    }
}

#[derive(Default)]
pub(crate) struct Hosts {
    pending_capture: Option<(u64, Gesture)>,
    groups: Vec<Group>,
    // Detached from discovery, editor commands and new audio plans as soon
    // as Stop is sent. Keep ownership until the child has actually exited.
    releasing: Vec<Group>,
    retiring: Retiring,
    failed: Vec<Fallback>,
    approval: Option<Approval>,
    error: Option<HostError>,
    diagnostics: Vec<Diagnostic>,
    missed: u64,
    offline: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

impl Hosts {
    /// Automation metadata is a snapshot of the approved instance after
    /// state restore. It never turns transient edits into saved base values.
    pub(crate) fn parameters(&self, instance: Option<&str>) -> Vec<Value> {
        use crate::model::parameters::{Definition, Kind, Provider};
        let mut rows = vec![];
        for g in self.groups.iter().filter(|g| g.ready()) {
            for (device, info) in g.chain.devices.iter().zip(&g.worker.infos) {
                if instance.is_some_and(|id| id != device.instance) {
                    continue;
                }
                for param in &info.parameters {
                    let key = format!("{}_{}", device.format.key(), param.id);
                    let address = format!("plugin:{}:{key}", device.instance);
                    let field = Definition {
                        key,
                        provider: match device.format {
                            PluginFormat::Vst2 => Provider::Vst2,
                            PluginFormat::Vst3 => Provider::Vst3,
                            PluginFormat::Clap => Provider::Clap,
                            PluginFormat::Auv2 => Provider::Auv2,
                            PluginFormat::Auv3 => Provider::Auv3,
                        },
                        source: json!(param.id),
                        kind: Kind::Scalar,
                        unit: Some("normalized".into()),
                        min: Some(0.),
                        max: Some(1.),
                        step: (param.steps > 0).then(|| 1. / f64::from(param.steps)),
                        choices: vec![],
                        readable: true,
                        writable: false,
                        automatable: param.automatable,
                        realtime: param.automatable,
                        undoable: false,
                    };
                    let mut row = field.describe(address, Some(json!(param.value)));
                    row["instance_id"] = json!(device.instance);
                    row["param_id"] = json!(param.id);
                    row["declared_automatable"] = json!(param.declared_automatable);
                    row["title"] = json!(param.title);
                    row["step_count"] = json!(param.steps);
                    row["generation"] = json!(g.generation);
                    row["class_id"] = json!(device.class_id);
                    row["format"] = json!(device.format);
                    row["plugin_id"] = json!(device.plugin_id());
                    row["module_id"] = json!(device.module_id);
                    row["fingerprint"] = json!(device.fingerprint);
                    row["value_source"] = json!("host_start");
                    rows.push(row);
                }
            }
        }
        rows
    }

    pub(crate) fn has_native_parameter(&self, address: &str) -> bool {
        let Some(crate::model::curves::Target::Plugin {
            format,
            instance,
            param_id,
            ..
        }) = crate::model::curves::Target::parse(address)
        else {
            return false;
        };
        self.groups.iter().filter(|g| g.ready()).any(|g| {
            g.chain
                .devices
                .iter()
                .zip(&g.worker.infos)
                .any(|(d, info)| {
                    d.format == format
                        && d.instance == instance
                        && info
                            .parameters
                            .binary_search_by_key(&param_id, |p| p.id)
                            .is_ok()
                })
        })
    }

    pub(crate) fn list(&self, revision: u64) -> Value {
        self.list_with_formats(revision, check_format)
    }

    fn list_with_formats(
        &self,
        revision: u64,
        check: impl Fn(PluginFormat) -> Result<(), &'static str>,
    ) -> Value {
        let vst3 = check(PluginFormat::Vst3).err();
        let clap = check(PluginFormat::Clap).err();
        let vst2 = check(PluginFormat::Vst2).err();
        let auv2 = check(PluginFormat::Auv2).err();
        let auv3 = check(PluginFormat::Auv3).err();
        let (error_kind, error) = match &self.error {
            Some(HostError::ApprovalDenied) => (
                Some("approval_denied"),
                Some("Local plugin permission was not granted"),
            ),
            Some(HostError::Startup(e)) => (Some("startup_failed"), Some(e.as_str())),
            Some(HostError::Other(e)) => (Some("host"), Some(e.as_str())),
            None => (None, None),
        };
        let mut tracks = std::collections::BTreeMap::<&str, shared::metering::TrackLoad>::new();
        let mut hosts = Vec::with_capacity(self.groups.len());
        for g in self.groups.iter().filter(|g| g.ready()) {
            let latency = g.latency(self.offline.is_some());
            let map = &g.worker.map;
            let timing = map.processing(g.generation, g.chain.devices.len());
            tracks.entry(g.chain.track.as_str()).or_default().include(
                g.generation,
                map.mapping_bytes(),
                g.rate,
                timing.as_ref(),
            );
            let instances = g
                .chain
                .devices
                .iter()
                .zip(&g.worker.infos)
                .enumerate()
                .map(|(index, (device, info))| {
                    let mut row =
                        info.listing(device, g.can_auto_save(index), &g.worker.auto_save[index]);
                    row["processing"] = timing
                        .as_ref()
                        .and_then(|t| t.processing(index + 1, g.rate))
                        .unwrap_or(Value::Null);
                    row
                })
                .collect();
            let mut group = json!({"generation":g.generation,"track":g.chain.track,"sample_rate":g.rate,
                "latency_frames":latency.total_frames(),"pipeline_frames":latency.pipeline_frames,
                "submit_to_dequeue":timing.as_ref().and_then(|t| t.queue_wait()),
                "mapping_bytes":map.mapping_bytes(),
                "misses":map.misses.load(Ordering::Relaxed),
                "late_output_frames":map.late_output_frames.load(Ordering::Relaxed),
                "queued_arrangement_note_ons":map.queued_arrangement_note_ons.load(Ordering::Relaxed),
                "queued_live_note_ons":map.queued_live_note_ons.load(Ordering::Relaxed)});
            group["instances"] = Value::Array(instances);
            hosts.push(group);
        }
        let track_load: serde_json::Map<_, _> = tracks
            .into_iter()
            .map(|(id, load)| (id.to_owned(), load.row()))
            .collect();
        let pending = self.retiring.pending();
        let failed: Vec<_> = self
            .failed
            .iter()
            .map(|f| {
                let restartable = f.has_checkpoint()
                    && !pending
                        .iter()
                        .any(|exit| exit.instances.iter().any(|id| f.chain.contains(id)));
                json!({
                    "generation":f.generation,"track":f.chain.track,"latency_frames":f.latency,
                    "tail_frames":f.tail_frames,"restartable":restartable,"error":f.error,
                    "instances":f.chain.devices.iter().map(|d|&d.instance).collect::<Vec<_>>(),
                    "fallback":if f.instrument {"silence"} else {"dry"}
                })
            })
            .collect();
        let mut status = json!({"revision":revision,"available":!hosts.is_empty() || vst3.is_none() || clap.is_none() || vst2.is_none() || auv2.is_none() || auv3.is_none(),
            "formats":{"vst3":vst3.is_none(), "clap":clap.is_none(), "vst2":vst2.is_none(), "auv2":auv2.is_none(), "auv3":auv3.is_none()},
            "format_diagnostics":{"vst3":vst3, "clap":clap, "vst2":vst2, "auv2":auv2, "auv3":auv3},
            "diagnostics":self.diagnostics,"error":error,"error_kind":error_kind,"failed":failed,
            "retired_misses":self.missed,"busy":self.busy()});
        status["hosts"] = Value::Array(hosts);
        if !pending.is_empty() {
            status["stopping"] = Value::Array(
                pending
                    .iter()
                    .map(|exit| json!({"generation": exit.generation, "instances": exit.instances}))
                    .collect(),
            );
        }
        status["track_load"] = Value::Object(track_load);
        status
    }
    fn launch_pending(&self) -> bool {
        self.approval.is_some() || self.groups.iter().any(|g| g.worker.infos.is_empty())
    }
    pub(crate) fn busy(&self) -> bool {
        // Forced retirements reserve only their own instances. Global busy
        // would prevent a healthy peer from starting or opening its editor.
        self.launch_pending() || !self.releasing.is_empty()
    }
    pub(crate) fn has_live_groups(&self) -> bool {
        !self.groups.is_empty() || !self.releasing.is_empty() || !self.retiring.pending().is_empty()
    }

    pub(crate) fn stopping(&self, id: &str) -> bool {
        self.retiring.contains(id, None)
    }

    pub(crate) fn clear(&mut self) {
        *self = Self {
            retiring: self.retiring.clone(),
            ..Self::default()
        }
    }
    pub(crate) fn reconcile(
        &mut self,
        p: &Project,
        index: &Index,
        manager: &Manager,
        revision: u64,
    ) {
        if self
            .approval
            .as_ref()
            .is_some_and(|a| a.revision != revision)
        {
            self.approval = None
        }
        self.groups.retain_mut(|g| {
            g.chain.current(p, index)
                || (g.ready() && g.chain.shift_effects(p, index, manager, &g.worker.infos))
        });
        self.diagnostics.retain(|d| d.matches(p));
        self.reconcile_buses(p);
        self.failed.retain_mut(|g| {
            g.chain.follow(index);
            g.chain.current(p, index)
        });
        self.validate_groups(p);
    }

    fn validate_groups(&mut self, p: &Project) {
        if self.plan(p).is_ok() {
            return;
        }
        // Recheck in admission order. A new sidechain or changed routing
        // budget must not revoke unrelated chains on other tracks.
        let groups = std::mem::take(&mut self.groups);
        if self.plan(p).is_err() {
            // A later routing edit can exhaust the delay budget even after
            // all live workers detach. Preserve instrument silence in place.
            for failed in &mut self.failed {
                failed.latency = 0;
            }
            self.error = Some(HostError::Other(
                "Routing changed. Retired plugin latency was reset.".into(),
            ));
        }
        for group in groups {
            self.groups.push(group);
            if let Err(e) = self.plan(p) {
                self.groups.pop();
                self.error = Some(HostError::Other(e));
            }
        }
    }
    pub(crate) fn running(&self, id: &str) -> bool {
        self.running_generation(id).is_some()
    }
    pub(crate) fn running_generation(&self, id: &str) -> Option<u64> {
        self.groups
            .iter()
            .find(|g| g.ready() && g.chain.contains(id))
            .map(|g| g.generation)
    }
    // The separate editor controller verifies local UI consent before these calls.
    #[allow(dead_code)]
    pub(crate) fn contains(&self, instance: &str, generation: u64) -> bool {
        self.groups
            .iter()
            .any(|g| g.generation == generation && g.ready() && g.chain.contains(instance))
    }
    pub(crate) fn editor_supported(&self, instance: &str, generation: u64) -> Option<bool> {
        let (group, index) = self.editor_slot(instance, generation)?;
        Some(self.groups[group].worker.infos[index].editor_supported)
    }
    pub(crate) fn editor_identity(&self, instance: &str, generation: u64) -> Option<Identity> {
        let (group, index) = self.editor_slot(instance, generation)?;
        Some(self.groups[group].chain.devices[index].trust_identity())
    }
    pub(crate) fn editor_info(&self, instance: &str, generation: u64) -> Option<bool> {
        let (group, index) = self.editor_slot(instance, generation)?;
        let info = &self.groups[group].worker.infos[index];
        info.editor_open
            .then_some(info.editor_focused && !info.text_input)
    }

    pub(crate) fn editor_keys(&mut self, instance: &str, generation: u64) -> Option<Key> {
        if self.editor_info(instance, generation) != Some(true) {
            return None;
        }
        let g = self
            .groups
            .iter_mut()
            .find(|g| g.generation == generation && g.ready())?;
        let index = g
            .chain
            .devices
            .iter()
            .position(|d| d.instance == instance)?;
        g.worker.infos[index].keys.pop()
    }

    pub(crate) fn bind_editor(
        &mut self,
        instance: &str,
        generation: u64,
        epoch: u64,
        sequences: Vec<[u32; 8]>,
    ) {
        for g in &mut self.groups {
            if g.generation == generation
                && g.ready()
                && let Some(index) = g
                    .chain
                    .devices
                    .iter()
                    .position(|d| d.instance == instance && d.format == PluginFormat::Vst3)
            {
                g.worker.bindings = (!sequences.is_empty()).then_some(Bindings {
                    index,
                    epoch,
                    sequences,
                });
                return;
            }
        }
    }
    pub(crate) fn can_open_editor(&mut self, instance: &str, generation: u64) -> bool {
        self.editor_slot(instance, generation)
            .is_some_and(|(g, _)| {
                // A pending editor request must not queue behind a longer startup heartbeat.
                #[cfg(all(windows, target_arch = "x86_64"))]
                self.groups[g].worker.end_startup();
                self.groups[g].worker.can_open()
            })
    }

    pub(crate) fn opening_editor(&self, instance: &str, generation: u64) -> bool {
        self.editor_slot(instance, generation)
            .is_some_and(|(g, i)| self.groups[g].worker.opening == Some(i))
    }

    pub(crate) fn editor_failure(&self, instance: &str, generation: u64) -> Option<String> {
        let (g, i) = self.editor_slot(instance, generation)?;
        self.groups[g]
            .worker
            .editor_error
            .as_ref()
            .filter(|(index, _)| *index == i)
            .map(|(_, detail)| detail.clone())
    }

    pub(crate) fn begin_open_editor(
        &mut self,
        instance: &str,
        generation: u64,
        embedded: bool,
    ) -> Result<(), String> {
        if self.editor_supported(instance, generation) != Some(true) {
            return Err("Unavailable plugin editor".into());
        }
        let (g, i) = self
            .editor_slot(instance, generation)
            .ok_or("Stale plugin host")?;
        self.groups[g].worker.begin_open(i, embedded)
    }

    pub(crate) fn editor(
        &mut self,
        instance: &str,
        generation: u64,
        action: &str,
    ) -> Result<(), String> {
        if !matches!(action, "close" | "destroy" | "focus") && !(cfg!(test) && action == "open") {
            return Err("Invalid plugin editor action".into());
        }
        let group = self
            .groups
            .iter_mut()
            .find(|g| g.generation == generation && g.ready())
            .ok_or("Stale plugin host")?;
        let index = group
            .chain
            .devices
            .iter()
            .position(|d| d.instance == instance)
            .ok_or("Unknown plugin instance")?;
        if !group.worker.infos[index].editor_supported {
            return Err("Plugin editor unavailable".into());
        }
        if group.worker.opening.is_some() {
            return Err("Wait for the pending plugin editor".into());
        }
        match group.worker.editor(index, action) {
            Ok(true) => Ok(()),
            Ok(false) => Err(self
                .editor_failure(instance, generation)
                .unwrap_or_else(|| "Plugin editor unavailable".into())),
            Err(e) => {
                group.worker.map.fail();
                Err(e)
            }
        }
    }

    fn resolve(
        &self,
        p: &Project,
        states: &Index,
        manager: &Manager,
        id: &str,
        isolated: bool,
    ) -> Result<Chain, String> {
        let (track, pos, _, device) = p
            .plugin_devices()
            .find(|(_, _, _, d)| d.instance_id == id)
            .ok_or("Unknown plugin device")?;
        if device.bypassed {
            return Err("Enable the plugin device before starting".into());
        }
        let buses = Buses::resolve(p)?;
        let free = |i: usize| {
            track.inserts[i].device.as_ref().is_some_and(|d| {
                !d.bypassed
                    && !self.stopping(&d.instance_id)
                    && !self.groups.iter().any(|g| g.chain.contains(&d.instance_id))
                    && (i == pos
                        || (!buses.contains_key(d.instance_id.as_str())
                            && !self.failed.iter().any(|f| f.chain.contains(&d.instance_id))))
            })
        };
        if !free(pos) {
            return Err("Plugin instance already hosted".into());
        }
        let (mut start, mut end) = (pos, pos + 1);
        if !isolated && !buses.contains_key(id) {
            while start > 0 && free(start - 1) {
                start -= 1
            }
            while end < track.inserts.len() && free(end) {
                end += 1
            }
        }
        let mut devices = vec![];
        for position in start..end {
            let slot = &track.inserts[position];
            let d = slot.device.as_ref().unwrap();
            if !d.format.can_add() {
                return Err("Audio Units require the macOS arm64 host.".into());
            }
            let requested = buses
                .get(d.instance_id.as_str())
                .cloned()
                .unwrap_or_default();
            if !requested.valid(end - start) {
                return Err("Invalid auxiliary port selection for this plugin chain.".into());
            }
            let hash = d.fingerprint.as_ref().ok_or(if d.format.is_audio_unit() {
                "Pin the exact Audio Unit registration fingerprint first"
            } else {
                "Pin the exact plugin binary fingerprint first"
            })?;
            let module = pinned_module(manager, d.format, &d.class_id, hash).ok_or(
                if d.format.is_audio_unit() {
                    "Discover and successfully scan the pinned Audio Unit on macOS arm64 first"
                } else {
                    "Discover the pinned plugin processor first"
                },
            )?;
            let device = Device {
                format: d.format,
                buses: requested,
                instance: d.instance_id.clone(),
                class_id: d.class_id.clone(),
                module_id: module.id.clone(),
                fingerprint: hash.clone(),
                path: module.path.clone(),
                slot: slot.id.clone(),
                position,
                state: states.get(&d.instance_id).cloned(),
            };
            if device
                .state
                .as_ref()
                .is_some_and(|s| !device.state_matches(s))
            {
                return Err("Unsupported plugin state identity or version".into());
            }
            devices.push(device);
        }
        let chain = Chain {
            track: track.id.clone(),
            devices,
        };
        chain.check_size()?;
        Ok(chain)
    }

    pub(crate) fn request(
        &mut self,
        revision: u64,
        p: &Project,
        states: &Index,
        manager: &Manager,
        id: &str,
        isolated: bool,
        restart: Option<u64>,
        lang: Lang,
        trusted_desktop: bool,
        settings: Option<&std::path::Path>,
    ) -> Result<(), String> {
        let chain = self.requested_chain(p, states, manager, id, isolated, restart)?;
        chain.check_available()?;
        let generation = loop {
            let value = rand::random_range(1..1u64 << 53);
            if !self.groups.iter().any(|g| g.generation == value)
                && !self.failed.iter().any(|f| f.generation == value)
            {
                break value;
            }
        };
        let settings = settings.map(std::path::Path::to_owned);
        let decision = launch_decision(trusted_desktop, &chain.devices, move |devices| {
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                let _ = settings;
                confirm(lang, devices, None).then(Permit::once)
            }
            #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
            trust::confirm(
                settings.as_deref(),
                lang,
                Purpose::Load,
                devices
                    .iter()
                    .map(|d| (d.trust_identity(), d.instance.clone())),
            )
        })?;
        self.approval = Some(Approval {
            project_id: p.id.clone(),
            generation,
            #[cfg(all(windows, target_arch = "x86_64"))]
            warm: ipc::prewarm::Pending::begin(generation),
            restart,
            revision,
            chain,
            isolated,
            instance: id.to_owned(),
            decision,
        });
        self.error = None;
        Ok(())
    }
    pub(crate) fn decided(&self) -> bool {
        self.approval
            .as_ref()
            .is_some_and(|a| a.decision.is_finished())
    }

    pub(crate) fn launch(
        &mut self,
        current: impl Fn(u64, &str) -> bool,
        p: &Project,
        states: &Index,
        manager: &Manager,
        rate: u32,
        store: Store,
    ) {
        let Some(a) = self.approval.take() else {
            return;
        };
        let Some(permit) = a.decision.resolve().ok().flatten() else {
            self.error = Some(HostError::ApprovalDenied);
            return;
        };
        let start = || -> Result<Group, String> {
            let validate = || -> Result<(), String> {
                if !current(a.revision, &a.instance)
                    || p.id != a.project_id
                    || self.requested_chain(
                        p,
                        states,
                        manager,
                        &a.instance,
                        a.isolated,
                        a.restart,
                    )? != a.chain
                {
                    return Err("Plugin request changed before launch".into());
                }
                Ok(())
            };
            // The speculative worker receives no project data.
            validate()?;
            if a.restart.is_some() {
                permit.validate()?;
                for state in a.chain.devices.iter().filter_map(|d| d.state.as_ref()) {
                    state
                        .load(&store)
                        .map_err(|e| format!("Cannot verify the saved plugin checkpoint: {e}"))?;
                }
            }
            let generation = a.generation;
            let initial = self
                .failed
                .iter()
                .find(|f| Some(f.generation) == a.restart)
                .map(|f| f.initial.clone())
                .unwrap_or_default();
            #[cfg(all(windows, target_arch = "x86_64"))]
            let worker = ipc::Worker::launch_live(
                generation,
                rate,
                &a.chain.devices,
                store,
                initial,
                a.warm,
                validate,
                permit,
            )?;
            #[cfg(not(all(windows, target_arch = "x86_64")))]
            let worker = {
                validate()?;
                let _lease = permit.commit()?;
                ipc::Worker::launch(generation, rate, &a.chain.devices, store, false, initial)?
            };
            #[cfg(any(
                all(windows, target_arch = "x86_64"),
                all(target_os = "macos", target_arch = "aarch64")
            ))]
            let worker = worker.track_exits(&self.retiring);
            Ok(Group {
                generation,
                chain: a.chain,
                rate,
                worker,
            })
        };
        match start() {
            Ok(g) => {
                self.diagnostics.retain(|d| !d.belongs_to(&g.chain));
                self.groups.push(g);
            }
            Err(e) => self.error = Some(HostError::Startup(e)),
        }
    }

    pub(crate) fn take_editor_activity(&self, project: &Project, states: &Index) -> EditorActivity {
        if self.offline.is_some() {
            return EditorActivity::Idle;
        }
        self.groups
            .iter()
            .map(|group| group.editor_activity(project, states))
            .max()
            .unwrap_or_default()
    }

    pub(crate) fn poll(&mut self, p: &Project) -> bool {
        let mut changed = false;
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        {
            changed |= self.reap_idle();
        }
        let mut candidate = None;
        self.groups.retain_mut(|g| {
            let starting = g.worker.infos.is_empty();
            match g.worker.poll() {
                Ok(()) => {
                    if starting && g.ready() {
                        candidate = Some(g.generation);
                    }
                    changed |= starting && g.ready();
                    true
                }
                Err(e) => {
                    if let Some(fallback) = g.fallback(Some(&e)) {
                        self.failed.push(fallback);
                    }
                    if let Some(mut detail) = Diagnostic::parse(&g.chain, g.generation, &e) {
                        // A rejected restart keeps its earlier checkpoint. Report the
                        // new attempt without turning its generation into a retry key.
                        if starting {
                            detail.retry_of = self
                                .failed
                                .iter()
                                .find(|f| f.chain == g.chain)
                                .map(|f| f.generation);
                        }
                        detail.remember(&mut self.diagnostics);
                    } else {
                        self.error = Some(if starting {
                            HostError::Startup(e)
                        } else {
                            HostError::Other(e)
                        });
                    }
                    self.missed = self
                        .missed
                        .saturating_add(g.worker.map.misses.load(Ordering::Relaxed));
                    changed = true;
                    false
                }
            }
        });
        if let Some(generation) = candidate {
            self.admit(p, generation);
        }
        if changed {
            self.validate_groups(p);
        }
        changed
    }

    /// False means audio has detached but the OS has not confirmed exit.
    pub(crate) fn stop(&mut self, id: &str, generation: Option<u64>) -> Result<bool, String> {
        if self.retiring.contains(id, generation) {
            return Ok(false);
        }
        if generation.is_none() && self.approval.as_ref().is_some_and(|a| a.chain.contains(id)) {
            self.approval = None;
            return Ok(true);
        }
        if let Some(index) = self
            .failed
            .iter()
            .position(|g| g.chain.contains(id) && generation.is_none_or(|n| n == g.generation))
        {
            // Stopping a failed generation cancels any outstanding restart
            // before discarding the checkpoint and its compensation.
            if self.approval.as_ref().is_some_and(|a| a.chain.contains(id)) {
                self.approval = None;
            }
            self.groups.retain(|g| !g.chain.contains(id));
            self.diagnostics
                .retain(|d| !d.belongs_to(&self.failed[index].chain));
            self.failed.remove(index);
            return Ok(!self.stopping(id));
        }
        let index = self
            .groups
            .iter()
            .position(|g| g.chain.contains(id) && generation.is_none_or(|n| n == g.generation))
            .ok_or("Unknown or stale plugin worker")?;
        self.groups.remove(index);
        Ok(!self.stopping(id))
    }
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
fn confirm(lang: Lang, devices: &[Device], job: Option<&crate::model::ExportJob>) -> bool {
    #[cfg(windows)]
    use windows_sys::{Win32::UI::WindowsAndMessaging::*, w};
    #[cfg(target_os = "macos")]
    let request = if job.is_some() {
        "Run this plug-in chain once for this export attempt? Native code runs with your macOS account privileges. Only approve trusted code. This is not a sandbox."
    } else {
        "Run this plug-in chain once with your macOS account privileges? Only approve trusted code. This is not a sandbox. This approval does not grant editor access."
    };
    #[cfg(windows)]
    let request = if job.is_some() {
        "Run this plug-in chain once for this export attempt? Native code runs with your Windows account privileges. Only approve trusted code. This is not a sandbox."
    } else {
        return false;
    };
    let translations: Value = serde_json::from_str(include_str!(
        "../../../../assets/locales/plugins.zh-CN.json"
    ))
    .unwrap();
    let mut message = if lang == Lang::Zh {
        translations[request].as_str().unwrap_or(request)
    } else {
        request
    }
    .to_owned();
    if let Some(job) = job {
        message.push_str(&format!(
            "\n\n#{}.{} / r{} / {} Hz\n{:?}\n→ {:?}",
            job.id, job.attempt, job.revision, job.sample_rate, job.project, job.path
        ));
    }
    #[cfg(target_os = "macos")]
    if devices.iter().any(|d| d.format.is_audio_unit()) {
        message.push_str("\n\n");
        message.push_str(&super::macos::registration_notice(lang));
    }
    for d in devices {
        let path = d
            .path
            .chars()
            .flat_map(char::escape_debug)
            .collect::<String>()
            .replace("\\\\", "\\");
        message.push_str(&format!(
            "\n\n{}  {}  {}\n{}\nSHA-256  {}",
            d.instance,
            d.format.key().to_ascii_uppercase(),
            d.class_id.escape_debug(),
            path,
            d.fingerprint
        ));
    }
    #[cfg(target_os = "macos")]
    {
        super::macos::alert(lang, &message)
    }
    #[cfg(windows)]
    let text: Vec<_> = message.encode_utf16().chain([0]).collect();
    #[cfg(windows)]
    // SAFETY: the OS dialog borrows this buffer only for its synchronous lifetime.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            w!("Velto · Plug-ins"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND,
        ) == IDYES
    }
}
#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
fn confirm(_: Lang, _: &[Device], _: Option<&crate::model::ExportJob>) -> bool {
    false
}

#[cfg(test)]
mod tests;
