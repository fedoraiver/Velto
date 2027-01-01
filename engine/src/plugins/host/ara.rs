//! One approved clip per process. Session owns consent, revision checks,
//! source freshness, history and resource publication. Never add this worker
//! to the insert list or grant it access to another clip on a later request.
use super::{
    Bindings, EditorDesktop, EditorPlacement, Key, Manager, PluginFormat, Snapshot, StateRef,
    Store, ipc, shared,
};
use crate::audio::media::ara as media;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::{Arc, atomic::AtomicBool};
use velto_protocol::{
    media::{AraBinding, AraPlayback},
    plugins::{PluginCatalog, PluginClass, PluginModule},
};

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
const UNAVAILABLE: &str = "ARA hosting is unavailable on this platform.";

pub(super) const ARCHIVE_LIMIT: u32 = 64 * 1024 * 1024;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const EDITOR_UNAVAILABLE: &str =
    "ARA requires native editor support and local approval on this Mac.";

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const BRIDGE_UNAVAILABLE: &str =
    "ARA requires the matching macOS arm64 VST3 bridge with ARA 2 support.";

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(super) const EXPORTS: [&std::ffi::CStr; 3] = [
    c"velto_vst3_ara_probe_v1",
    c"velto_vst3_ara_create_v1",
    c"velto_vst3_ara_archive_v1",
];

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn check_bridge(path: &std::path::Path) -> Result<(), &'static str> {
    let image = super::bridge::macos_image(path).map_err(|_| BRIDGE_UNAVAILABLE)?;
    if !EXPORTS.iter().all(|name| image.function(name.to_bytes())) {
        return Err(BRIDGE_UNAVAILABLE);
    }
    Ok(())
}

/// Listing and approval never load the bridge. Check again at both ends of
/// startup, including for an export retry with a previously frozen document.
pub(crate) fn availability() -> Result<(), &'static str> {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        if !super::macos_editor_ready() {
            return Err(EDITOR_UNAVAILABLE);
        }
        check_bridge(&super::bridge::path().map_err(|_| BRIDGE_UNAVAILABLE)?)
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        Ok(())
    }
    #[cfg(not(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )))]
    {
        Err(UNAVAILABLE)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Device(super::Device);

impl Device {
    pub(crate) fn trust_identity(&self) -> super::Identity {
        self.0.trust_identity()
    }
    pub(crate) fn confirm_load(
        &self,
        lang: crate::i18n::Lang,
        binding: &AraBinding,
        settings: Option<&std::path::Path>,
    ) -> Option<super::Permit> {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            let _ = settings;
            self.confirm(lang, binding, None)
                .ok()?
                .then(super::Permit::once)
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            availability().ok()?;
            binding.validate().ok()?;
            check_target(&self.0, binding).ok()?;
            super::trust::confirm(
                settings,
                lang,
                super::Purpose::Load,
                [(self.trust_identity(), self.0.instance.clone())],
            )
        }
    }

    pub(crate) fn confirm(
        &self,
        language: crate::i18n::Lang,
        binding: &AraBinding,
        job: Option<&crate::model::ExportJob>,
    ) -> Result<bool, String> {
        availability()?;
        binding.validate()?;
        check_target(&self.0, binding)?;
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            let message = self.approval_text(language, binding, job);
            Ok(super::super::macos::alert(language, &message))
        }
        #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
        {
            Ok(super::confirm(language, std::slice::from_ref(&self.0), job))
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    fn approval_text(
        &self,
        language: crate::i18n::Lang,
        binding: &AraBinding,
        job: Option<&crate::model::ExportJob>,
    ) -> String {
        let question = if job.is_some() {
            "Run this ARA plug-in once for this export attempt? It receives a read-only copy of the entire source and runs with your macOS account privileges. Only approve trusted code. This is not a sandbox."
        } else {
            "Run this ARA plug-in once for this clip? It receives a read-only copy of the entire source and runs with your macOS account privileges. Only approve trusted code. This is not a sandbox. Editor access requires separate approval."
        };
        let table = (language == crate::i18n::Lang::Zh).then(|| {
            serde_json::from_str::<Value>(include_str!("../../../../assets/locales/ara.zh-CN.json"))
                .unwrap_or_default()
        });
        let translate =
            |key: &'static str| table.as_ref().and_then(|t| t[key].as_str()).unwrap_or(key);
        let mut text = translate(question).to_owned();
        if let Some(job) = job {
            text.push_str(&format!(
                "\n\n#{}.{} / r{} / {} Hz\n{:?}\n→ {:?}",
                job.id, job.attempt, job.revision, job.sample_rate, job.project, job.path
            ));
        }
        text.push_str(&format!(
            "\n\n{} · {}\n{} Hz · {} {} · {} {}\nSHA-256  {}\n\nVST3  {}\n{}\nSHA-256  {}",
            self.0.instance.escape_debug(),
            binding.modification_id.escape_debug(),
            binding.sample_rate,
            binding.channels,
            translate("source channels"),
            binding.source_frames,
            translate("source frames"),
            binding.source_fingerprint,
            self.0.class_id,
            self.0.path.escape_debug(),
            self.0.fingerprint
        ));
        text
    }

    pub(crate) fn state(&self) -> Option<&StateRef> {
        self.0.state.as_ref()
    }
    pub(crate) fn with_state(mut self, state: StateRef) -> Result<Self, String> {
        if !self.0.state_matches(&state) {
            return Err("Invalid ARA companion state.".into());
        }
        self.0.state = Some(state);
        Ok(self)
    }
    pub(crate) fn plugin_id(&self) -> String {
        self.0.plugin_id()
    }
    pub(crate) fn instance(&self) -> &str {
        &self.0.instance
    }
}

/// The picker and the execution request must agree on the exact class,
/// module path and binary fingerprint. This inspects catalog metadata only.
pub(crate) fn candidates<'a>(
    catalog: &'a PluginCatalog,
    selected_module: Option<&str>,
) -> impl Iterator<Item = (&'a PluginModule, &'a PluginClass, &'a str)> {
    catalog
        .modules
        .iter()
        // A live session checks its target on every poll. Skip unrelated
        // modules before hashing paths or traversing class metadata.
        .filter(move |module| selected_module.is_none_or(|id| id == module.id))
        .filter_map(move |module| {
            let fingerprint = module.fingerprint.as_deref()?;
            if !catalog.discovered
                || catalog.busy
                || catalog.error.is_some()
                || module.error.is_some()
                || module.format != PluginFormat::Vst3
                || fingerprint.len() != 64
                || !fingerprint
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                || module.path.is_empty()
                || module.path.contains('\0')
                || module.id != super::super::discovery::module_id(&module.path)
            {
                return None;
            }
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            if super::super::discovery::module_format(std::path::Path::new(&module.path))
                != Ok(PluginFormat::Vst3)
            {
                return None;
            }
            Some((module, fingerprint))
        })
        .flat_map(|(module, fingerprint)| {
            module
                .classes
                .iter()
                .filter(move |class| {
                    super::super::valid(module.format, class)
                        && !class.cid.bytes().any(|b| b.is_ascii_lowercase())
                })
                .map(move |class| (module, class, fingerprint))
        })
}

/// Resolve again after approval and compare the entire result. A matching
/// fingerprint on a different catalog path cannot substitute for this module.
pub(crate) fn device(
    manager: &Manager,
    clip_uid: &str,
    binding: &AraBinding,
    state: Option<StateRef>,
) -> Result<Device, String> {
    binding.validate()?;
    if !manager.catalog.discovered || manager.catalog.error.is_some() || manager.busy() {
        return Err("A current plugin catalog is required for ARA.".into());
    }
    let (module, _, _) = candidates(&manager.catalog, Some(&binding.module_id))
        .find(|(_, c, fingerprint)| {
            *fingerprint == binding.fingerprint && c.cid == binding.class_id
        })
        .ok_or("Discover the pinned ARA companion first.")?;
    let d = super::Device {
        format: module.format,
        buses: Default::default(),
        instance: clip_uid.into(),
        class_id: binding.class_id.clone(),
        module_id: module.id.clone(),
        fingerprint: binding.fingerprint.clone(),
        path: module.path.clone(),
        slot: binding.modification_id.clone(),
        position: 0,
        state,
    };
    check_target(&d, binding)?;
    Ok(Device(d))
}

fn check_target(device: &super::Device, binding: &AraBinding) -> Result<(), String> {
    if binding.bypassed
        || device.format != PluginFormat::Vst3
        || device.position != 0
        || !device.buses.inputs.is_empty()
        || !device.buses.outputs.is_empty()
        || !device
            .instance
            .split_once(':')
            .is_some_and(|(track, clip)| {
                velto_protocol::identifier(track) && velto_protocol::identifier(clip)
            })
        || device.slot != binding.modification_id
        || device.module_id != binding.module_id
        || device.class_id != binding.class_id
        || device.fingerprint != binding.fingerprint
        || device.path.is_empty()
        || device.path.contains('\0')
        || format!("{:x}", Sha256::digest(device.path.as_bytes())) != binding.module_id
        || device
            .state
            .as_ref()
            .is_some_and(|s| !device.state_matches(s))
    {
        return Err("Invalid or stale ARA companion target.".into());
    }
    Ok(())
}

pub(crate) struct Start {
    pub generation: u64,
    pub rate: u32,
    pub offline: bool,
    pub device: Device,
    pub source: media::Source,
    pub binding: AraBinding,
    pub playback: AraPlayback,
    pub name: Option<String>,
    pub archive: Option<Vec<u8>>,
}

pub(crate) struct Checkpoint {
    pub archive: Vec<u8>,
    pub state: Option<Snapshot>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Clip {
    pub(super) info: media::Info,
    pub(super) binding: AraBinding,
    #[serde(with = "playback")]
    pub(super) playback: AraPlayback,
    pub(super) name: Option<String>,
}

// Preserve exact frame-derived durations. A one-ULP change in JSON can
// turn an unmodified region into a request for the time-stretch role.
mod playback {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(p: &AraPlayback, s: S) -> Result<S::Ok, S::Error> {
        (
            p.source_rate.to_bits(),
            p.source_frames,
            p.channels,
            p.start_frame,
            p.frame_count,
            p.playback_start.to_bits(),
            p.playback_duration.to_bits(),
        )
            .serialize(s)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<AraPlayback, D::Error> {
        let (rate, source_frames, channels, start_frame, frame_count, start, duration) =
            Deserialize::deserialize(d)?;
        Ok(AraPlayback {
            source_rate: f64::from_bits(rate),
            source_frames,
            channels,
            start_frame,
            frame_count,
            playback_start: f64::from_bits(start),
            playback_duration: f64::from_bits(duration),
        })
    }
}

impl Clip {
    pub(super) fn validate(
        &self,
        device: &super::Device,
        generation: u64,
        rate: u32,
        archive: Option<&[u8]>,
    ) -> Result<(), String> {
        let b = &self.binding;
        b.validate()?;
        check_target(device, b)?;
        let info = &self.info;
        let p = &self.playback;
        let end = p.playback_start + p.playback_duration;
        if !(1..1u64 << 53).contains(&generation)
            || !(1..=768000).contains(&rate)
            || !velto_protocol::identifier(&info.media_id)
            || info.fingerprint != b.source_fingerprint
            || AraBinding::source_id(&info.media_id, &info.fingerprint) != b.source_id
            || info.source_rate != f64::from(b.sample_rate)
            || info.source_frames != b.source_frames
            || info.channels != b.channels
            || p.source_rate != info.source_rate
            || p.source_frames != info.source_frames
            || p.channels != info.channels
            || p.start_frame < 0
            || p.frame_count <= 0
            || p.frame_count > p.source_frames - p.start_frame
            || !(p.playback_start >= 0. && end.is_finite() && end > p.playback_start)
            || self.name.as_ref().is_some_and(|n| n.contains('\0'))
        {
            return Err("Invalid ARA source identity, clip bounds or playback timing.".into());
        }
        match (archive, &b.archive_digest) {
            (None, None) => Ok(()),
            (Some(bytes), Some(expected))
                if (1..=ARCHIVE_LIMIT as usize).contains(&bytes.len())
                    && format!("{:x}", Sha256::digest(bytes)) == *expected =>
            {
                Ok(())
            }
            _ => Err("Missing, oversized or changed ARA archive.".into()),
        }
    }
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(super) struct Opened {
    pub(super) clip: Clip,
    pub(super) reader: Arc<media::Reader>,
    pub(super) archive: Option<Vec<u8>>,
}

pub(crate) struct Worker {
    // Field order is significant. Reap the private child before returning
    // the source snapshot's file and byte reservation to the engine.
    worker: ipc::Worker,
    _source: media::Snapshot,
    generation: u64,
    device: Device,
    offline: bool,
    pipeline: usize,
    pending: Option<Pending>,
}

struct Pending {
    edit: Option<super::Gesture>,
}

pub(crate) fn launch(start: Start, store: Store, cancelled: &AtomicBool) -> Result<Worker, String> {
    prepare(start, store, cancelled)?.launch(cancelled)
}

// Split snapshot I/O from dispatch so the session can revalidate a pending
// live decision after preparation. Offline attempts keep their own approval.
pub(crate) struct Prepared {
    generation: u64,
    rate: u32,
    offline: bool,
    device: Device,
    store: Store,
    snapshot: media::Snapshot,
    clip: Clip,
    archive: Option<Vec<u8>>,
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
pub(crate) fn prepare(
    start: Start,
    store: Store,
    cancelled: &AtomicBool,
) -> Result<Prepared, String> {
    let Start {
        generation,
        rate,
        offline,
        device,
        source,
        binding,
        playback,
        name,
        archive,
    } = start;
    let clip = Clip {
        binding,
        playback,
        name,
        info: source.info().clone(),
    };
    clip.validate(&device.0, generation, rate, archive.as_deref())?;
    availability()?;
    #[cfg(all(windows, not(test)))]
    super::check_format(PluginFormat::Vst3)?;
    let snapshot = source.snapshot(cancelled)?;
    Ok(Prepared {
        generation,
        rate,
        offline,
        device,
        store,
        snapshot,
        clip,
        archive,
    })
}

impl Prepared {
    #[cfg(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    pub(crate) fn launch(self, cancelled: &AtomicBool) -> Result<Worker, String> {
        use std::sync::atomic::Ordering;
        let Self {
            generation,
            rate,
            offline,
            device,
            store,
            snapshot,
            clip,
            archive,
        } = self;
        if cancelled.load(Ordering::Acquire) {
            return Err("ARA launch cancelled.".into());
        }
        let worker = ipc::Worker::launch_ara(
            generation, rate, &device.0, store, offline, &snapshot, clip, archive, cancelled,
        )?;
        Ok(Worker {
            worker,
            _source: snapshot,
            generation,
            device,
            offline,
            pipeline: if offline {
                0
            } else {
                shared::live_pipeline_frames(rate)
            },
            pending: None,
        })
    }

    #[cfg(not(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )))]
    pub(crate) fn launch(self, _: &AtomicBool) -> Result<Worker, String> {
        Err(super::UNAVAILABLE.into())
    }
}

#[cfg(not(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
pub(crate) fn prepare(_: Start, _: Store, _: &AtomicBool) -> Result<Prepared, String> {
    Err(super::UNAVAILABLE.into())
}

impl Worker {
    pub(crate) fn can_open(&self) -> bool {
        self.ready() && self.worker.can_open()
    }
    pub(crate) fn instance(&self) -> &str {
        self.device.instance()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    fn ready(&self) -> bool {
        self.worker.infos.len() == 1 && self.worker.map.healthy()
    }

    pub(crate) fn poll(&mut self) -> Result<bool, String> {
        self.worker.poll().inspect_err(|_| self.worker.map.fail())?;
        if self.ready() && !self.worker.approved_views[0] {
            self.worker.bindings = None;
        }
        Ok(self.ready())
    }

    pub(crate) fn latency_frames(&self) -> Option<usize> {
        self.ready()
            .then(|| self.worker.infos[0].latency_frames + self.pipeline)
    }

    /// The caller writes stage zero's project context and presents only the
    /// due return. The native playback renderer replaces the dry clip.
    pub(crate) fn endpoint(
        &self,
        cancelled: Option<Arc<AtomicBool>>,
    ) -> Result<shared::Endpoint, String> {
        if !self.ready() || self.offline != cancelled.is_some() {
            return Err("Unavailable or mismatched ARA processing endpoint.".into());
        }
        let mut endpoint = self.worker.map.endpoint(self.generation, false)?;
        endpoint.offline = cancelled;
        endpoint.schedule.pipeline_frames = self.pipeline;
        Ok(endpoint)
    }

    pub(crate) fn verify(&mut self) -> Result<(), String> {
        if !self.ready() || self.worker.opening.is_some() {
            return Err("The ARA worker is unavailable or busy.".into());
        }
        self.worker.verify().inspect_err(|_| self.worker.map.fail())
    }

    pub(crate) fn editor(&mut self, action: &str) -> Result<(), String> {
        if self.offline || !self.ready() || !self.worker.infos[0].editor_supported {
            return Err("Unavailable ARA editor.".into());
        }
        let worker = &mut self.worker;
        if worker.opening.is_some() || self.pending.is_some() {
            return Err("Wait for the pending ARA editor or checkpoint.".into());
        }
        match action {
            "open" | "open_embedded" => {
                worker.begin_open(0, action == "open_embedded")?;
                worker.bindings = None;
                Ok(())
            }
            "close" | "focus" if worker.approved_views[0] => {
                if !worker
                    .editor(0, action)
                    .inspect_err(|_| worker.map.fail())?
                {
                    return Err(worker.editor_error.as_ref().map_or_else(
                        || "ARA editor unavailable.".into(),
                        |(_, reason)| reason.clone(),
                    ));
                }
                if !worker.approved_views[0] {
                    worker.bindings = None;
                }
                Ok(())
            }
            _ => Err("Invalid or unapproved ARA editor action.".into()),
        }
    }

    pub(crate) fn place(&mut self, request: EditorPlacement) -> Result<(), String> {
        if self.offline || !self.ready() {
            return Err("Unavailable ARA editor.".into());
        }
        let worker = &mut self.worker;
        worker.placements[0].queue(request, worker.approved_views[0], &worker.infos[0])
    }

    pub(crate) fn poll_placement(&mut self, desktop: Option<EditorDesktop>, revision: u64) {
        if !self.ready() || !self.worker.can_place_editors() {
            return;
        }
        let worker = &mut self.worker;
        if !worker.approved_views[0] || !worker.infos[0].editor_open {
            worker.placements[0].finish(false, false);
        } else if let Some(update) = worker.placements[0].take(0, desktop, revision)
            && worker.place_editors(vec![update]).is_err()
        {
            worker.map.fail();
        }
    }

    pub(crate) fn editor_status(&self) -> Value {
        if !self.ready() {
            return Value::Null;
        }
        let worker = &self.worker;
        let info = &worker.infos[0];
        let slot = &worker.placements[0];
        json!({
            "generation": self.generation, "editor_supported": info.editor_supported,
            "editor_open": info.editor_open && worker.approved_views[0],
            "editor_metrics": info.editor_metrics, "editor_focused": info.editor_focused,
            "text_input": info.text_input, "placement_pending": slot.pending.is_some() || slot.in_flight(),
            "placement_error": slot.settled_error(), "pending": worker.opening.is_some(),
            "error": worker.editor_error.as_ref().map(|(_, reason)| reason),
            "can_auto_save": false, "auto_save": false, "auto_save_pending": false,
            "auto_save_error": worker.auto_save[0].error
        })
    }

    pub(crate) fn bind_editor(&mut self, epoch: u64, sequences: Vec<[u32; 8]>) {
        self.worker.bindings = (self.ready()
            && self.worker.approved_views[0]
            && epoch != 0
            && (1..=64).contains(&sequences.len()))
        .then_some(Bindings {
            index: 0,
            epoch,
            sequences,
        });
    }

    pub(crate) fn editor_keys(&mut self) -> Option<Key> {
        if !self.ready() || !self.worker.approved_views[0] {
            return None;
        }
        let bindings = self.worker.bindings.as_ref()?;
        let info = &mut self.worker.infos[0];
        if info.editor_focused && !info.text_input {
            return info
                .keys
                .pop()
                .filter(|key| key.epoch == bindings.epoch && key.index < bindings.sequences.len());
        }
        None
    }

    fn save(&mut self, checkpoint: bool) -> Result<Checkpoint, String> {
        if self.offline || !self.ready() || self.pending.is_some() || self.worker.opening.is_some()
        {
            return Err("ARA document unavailable or awaiting confirmation.".into());
        }
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        {
            let (archive, mut edit) = self.worker.ara_archive(checkpoint, &self.device.0)?;
            let state = edit.as_mut().and_then(|g| g.state.take());
            if checkpoint {
                self.pending = Some(Pending { edit });
            }
            Ok(Checkpoint { archive, state })
        }
        #[cfg(not(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        )))]
        {
            let _ = checkpoint;
            Err(UNAVAILABLE.into())
        }
    }

    pub(crate) fn archive(&mut self) -> Result<Vec<u8>, String> {
        self.save(false).map(|c| c.archive)
    }

    /// After a successful capture, confirm only after the engine has checked
    /// the clip and published both resources. Reject on cancellation or error.
    pub(crate) fn checkpoint(&mut self) -> Result<Checkpoint, String> {
        self.save(true)
    }

    pub(crate) fn finish_checkpoint(&mut self, commit: bool) -> Result<(), String> {
        let pending = self.pending.take().ok_or("Missing ARA checkpoint.")?;
        #[cfg(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        ))]
        {
            if let Some(edit) = pending.edit {
                let after = edit.after.clone();
                self.worker.finish_ara(edit, commit)?;
                if commit {
                    self.device.0.state = Some(after);
                    self.worker.auto_save[0].error = None;
                }
            }
            Ok(())
        }
        #[cfg(not(any(
            all(windows, target_arch = "x86_64"),
            all(target_os = "macos", target_arch = "aarch64")
        )))]
        {
            let _ = (pending, commit);
            Err(UNAVAILABLE.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use velto_protocol::plugins::{PluginRole, PluginSource};

    const UID: &str = "origin:voice";

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn macos_ara_requires_all_direct_exports_in_the_same_arm64_bridge() {
        use super::super::bridge;
        use std::fs;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join(bridge::FILE_NAME);
        assert_eq!(check_bridge(&path), Err(BRIDGE_UNAVAILABLE));
        // File bytes only. Use two-byte trie offsets and point every name
        // at the same inert address in the fixture's executable range.
        let mut image = crate::plugins::macos::tests::thin(&[]);
        image[12..16].copy_from_slice(&6u32.to_le_bytes());
        let mut trie = vec![0, 7];
        let mut labels = vec![];
        for name in [
            bridge::API,
            bridge::MARKER,
            bridge::EDITOR_SCALE,
            bridge::EDITOR_WINDOW,
        ]
        .into_iter()
        .chain(EXPORTS.map(|s| s.to_bytes_with_nul()))
        {
            trie.push(b'_');
            labels.push(288 + trie.len());
            trie.extend_from_slice(name);
            trie.extend([0xc0, 1]); // leaf at 192
        }
        assert!(trie.len() <= 192);
        trie.resize(192, 0);
        trie.extend([3, 0, 0x80, 2, 0]);
        image[140..144].copy_from_slice(&(trie.len() as u32).to_le_bytes());
        image[288..288 + trie.len()].copy_from_slice(&trie);
        fs::write(&path, &image).unwrap();
        assert_eq!(check_bridge(&path), Ok(()));
        for pos in labels.into_iter().chain([4, 12, 288 + 193]) {
            let mut bad = image.clone();
            bad[pos] ^= 8;
            fs::write(&path, bad).unwrap();
            assert_eq!(check_bridge(&path), Err(BRIDGE_UNAVAILABLE), "byte {pos}");
        }
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    fn macos_ara_approval_names_the_complete_source_and_export_attempt() {
        use crate::{
            i18n::Lang,
            model::{ExportFormat, ExportJob, ExportState},
        };
        let path = "/synthetic/companion.vst3";
        let device = Device(super::super::Device {
            format: PluginFormat::Vst3,
            buses: Default::default(),
            instance: UID.into(),
            class_id: "A".repeat(32),
            module_id: crate::plugins::discovery::module_id(path),
            fingerprint: "b".repeat(64),
            path: path.into(),
            slot: "m_take".into(),
            position: 0,
            state: None,
        });
        let binding = AraBinding {
            module_id: device.0.module_id.clone(),
            class_id: device.0.class_id.clone(),
            fingerprint: device.0.fingerprint.clone(),
            source_id: "s_take".into(),
            source_fingerprint: "d".repeat(64),
            sample_rate: 48000,
            source_frames: 4000,
            channels: 2,
            modification_id: device.0.slot.clone(),
            archive_digest: None,
            bypassed: false,
        };
        let job = ExportJob {
            id: 7,
            attempt: 2,
            state: ExportState::Running,
            priority: 0,
            project: "synthetic.veltopack".into(),
            revision: 9,
            source: None,
            realtime: false,
            realtime_input: None,
            through_master: true,
            master_gain: 0.,
            start: 0.,
            end: 1.,
            sample_rate: 44100,
            format: ExportFormat::Wav,
            bit_depth: 16,
            first_frame: 0,
            tail_frames: 0,
            loudness: None,
            frames: 1,
            written: 0,
            path: "unused.wav".into(),
            error: None,
            consolidation: None,
        };
        let live = device.approval_text(Lang::En, &binding, None);
        assert!(live.contains("entire source") && live.contains("separate approval"));
        assert!(!live.contains("unused.wav"));
        let export = device.approval_text(Lang::En, &binding, Some(&job));
        assert!(export.contains("#7.2 / r9 / 44100 Hz") && export.contains("unused.wav"));
        for text in [&live, &export] {
            for part in [
                UID,
                path,
                &binding.source_fingerprint,
                &binding.class_id,
                &binding.fingerprint,
            ] {
                assert!(text.contains(part));
            }
        }
        assert_ne!(device.approval_text(Lang::Zh, &binding, None), live);
        assert_ne!(device.approval_text(Lang::Zh, &binding, Some(&job)), export);
    }

    fn fixture(path: &str, archive: Option<Vec<u8>>) -> Start {
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        let path = &*format!("/synthetic/{path}.vst3");
        let declared = velto_protocol::media::Source {
            id: "take".into(),
            path: "never-opened.wav".into(),
            duration_seconds: None,
            sample_rate: None,
            frames: None,
            line: 0,
        };
        // Four mono frames of digital silence. No file, device or processor.
        let mut bytes = Vec::from(*b"RIFF");
        bytes.extend(44u32.to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.extend(48000u32.to_le_bytes());
        bytes.extend(96000u32.to_le_bytes());
        bytes.extend(2u16.to_le_bytes());
        bytes.extend(16u16.to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(8u32.to_le_bytes());
        bytes.extend([0; 8]);
        let mut pool = crate::audio::media::Pool::default();
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let loaded = pool
            .decode_embedded(declared.clone(), &bytes, digest.clone())
            .unwrap();
        pool.install(loaded);
        let source = pool.ara_source(&declared).unwrap();
        let binding = AraBinding {
            module_id: format!("{:x}", Sha256::digest(path.as_bytes())),
            class_id: "A".repeat(32),
            fingerprint: "b".repeat(64),
            source_id: AraBinding::source_id(&declared.id, &digest),
            source_fingerprint: digest,
            sample_rate: 48000,
            source_frames: 4,
            channels: 1,
            modification_id: "m_take".into(),
            archive_digest: archive.as_ref().map(|a| format!("{:x}", Sha256::digest(a))),
            bypassed: false,
        };
        let mut manager = Manager::default();
        manager.set_test_catalog(PluginCatalog {
            discovered: true,
            modules: vec![PluginModule {
                format: PluginFormat::Vst3,
                id: binding.module_id.clone(),
                path: path.into(),
                fingerprint: Some(binding.fingerprint.clone()),
                source: PluginSource::Factory,
                classes: vec![PluginClass {
                    cid: binding.class_id.clone(),
                    plugin_id: String::new(),
                    name: "Silent".into(),
                    vendor: "Fixture".into(),
                    role: PluginRole::Effect,
                }],
                duplicates: vec![],
                error: None,
                scan: None,
            }],
            ..Default::default()
        });
        let device = device(&manager, UID, &binding, None).unwrap();
        assert!(super::device(&manager, "voice", &binding, None).is_err());
        Start {
            generation: 9,
            rate: 44100,
            offline: false,
            device,
            source,
            binding,
            playback: AraPlayback {
                source_rate: 48000.,
                source_frames: 4,
                channels: 1,
                start_frame: 1,
                frame_count: 3,
                playback_start: 0.1,
                playback_duration: 3. / 48000.,
            },
            name: Some("Take".into()),
            archive,
        }
    }

    #[test]
    fn ara_checks_the_exact_device_source_time_and_archive_before_launch() {
        let start = fixture("fixture-ara", Some(vec![0, 1, 255]));
        let mut d = start.device.0;
        let mut clip = Clip {
            info: start.source.info().clone(),
            binding: start.binding,
            playback: start.playback,
            name: start.name,
        };
        let check =
            |c: &Clip, d: &super::super::Device| c.validate(d, 9, 44100, start.archive.as_deref());
        check(&clip, &d).unwrap();
        let wire = serde_json::to_vec(&clip).unwrap();
        let copy: Clip = serde_json::from_slice(&wire).unwrap();
        assert_eq!(copy.playback, clip.playback);
        assert_eq!(copy.info, clip.info);
        assert!(clip.validate(&d, 9, 44100, None).is_err());
        assert!(clip.validate(&d, 9, 44100, Some(&[0, 1, 254])).is_err());
        assert!(
            clip.validate(&d, 0, 44100, start.archive.as_deref())
                .is_err()
        );
        d.buses.inputs.push(1);
        assert!(check(&clip, &d).is_err());
        d.buses.inputs.clear();
        d.format = PluginFormat::Clap;
        assert!(check(&clip, &d).is_err());
        d.format = PluginFormat::Vst3;
        d.path.push('x');
        assert!(check(&clip, &d).is_err());
        d.path.pop();
        clip.playback.start_frame = i64::MAX;
        assert!(check(&clip, &d).is_err());
        clip.playback.start_frame = 1;
        clip.playback.playback_duration = f64::NAN;
        assert!(check(&clip, &d).is_err());
        clip.playback = start.playback;
        clip.info.channels = 2;
        assert!(check(&clip, &d).is_err());
        clip.info.channels = 1;
        clip.info.media_id.push('x');
        assert!(check(&clip, &d).is_err());
        clip.info.media_id.pop();
        clip.binding.bypassed = true;
        assert!(check(&clip, &d).is_err());
        clip.binding.bypassed = false;
        check(&clip, &d).unwrap();
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    fn settle(worker: &mut Worker) -> Result<(), String> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            if worker.poll()? && worker.worker.opening.is_none() {
                return Ok(());
            }
            assert!(std::time::Instant::now() < until);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn ara_silent_worker_separates_archives_and_confirms_paired_checkpoints() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("silent.velto");
        let archive = vec![0xab; 1024 * 1024 + 1];
        let mut start = fixture("fixture-ara", Some(archive.clone()));
        let state = Snapshot {
            component: vec![1, 2, 3],
            controller: Some(vec![4]),
        };
        let reference = StateRef::capture(&start.device.0.plugin_id(), 1, &state).unwrap();
        let store = Store::beside(&path);
        reference.save(&store, &state).unwrap();
        start.device.0.state = Some(reference.clone());
        let mut worker = launch(start, store, &AtomicBool::new(false)).unwrap();
        settle(&mut worker).unwrap();
        assert_eq!(worker.instance(), UID);
        assert_eq!(worker.generation(), 9);
        assert_eq!(
            worker.latency_frames(),
            Some(shared::live_pipeline_frames(44100) + 17)
        );
        assert!(worker.endpoint(None).unwrap().matches_buses(0, 0));
        let desktop = EditorDesktop {
            connection: 1,
            pid: 42,
        };
        let request = EditorPlacement {
            desktop,
            revision: 1,
            surface: None,
        };
        assert!(worker.place(request).is_err());
        assert_eq!(worker.archive().unwrap(), archive);
        worker.editor("open_embedded").unwrap();
        settle(&mut worker).unwrap();
        assert_eq!(worker.editor_status()["editor_open"], true);
        worker.place(request).unwrap();
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while worker.editor_status()["placement_pending"] == true {
            assert!(std::time::Instant::now() < until);
            worker.poll().unwrap();
            worker.poll_placement(Some(desktop), 1);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(worker.editor_status()["placement_pending"], false);
        worker.editor("focus").unwrap();
        worker.bind_editor(5, vec![[1, 2, 0, 0, 0, 0, 0, 0]]);
        worker.worker.infos[0].keys.push(Key { epoch: 4, index: 0 });
        assert!(worker.editor_keys().is_none());
        worker.worker.infos[0].keys.push(Key { epoch: 5, index: 0 });
        assert_eq!(worker.editor_keys(), Some(Key { epoch: 5, index: 0 }));
        for action in ["begin", "move", "end"] {
            assert!(worker.worker.editor(0, action).unwrap());
        }
        assert_eq!(worker.device.0.state.as_ref(), Some(&reference));
        let saved = worker.checkpoint().unwrap();
        assert_eq!(saved.archive, archive);
        let updated = saved.state.unwrap();
        assert_eq!(updated.component, [2, 2, 3]);
        assert_eq!(updated.controller, state.controller);
        assert!(worker.archive().is_err());
        worker.finish_checkpoint(false).unwrap();
        assert_eq!(worker.device.0.state.as_ref(), Some(&reference));
        assert_eq!(worker.checkpoint().unwrap().state, Some(updated));
        worker.finish_checkpoint(true).unwrap();
        assert_ne!(worker.device.0.state, Some(reference));
        assert!(worker.finish_checkpoint(true).is_err());
        worker.editor("close").unwrap();
        assert!(worker.worker.bindings.is_none());
        let map = worker.worker.map.clone();
        drop(worker);
        assert!(!map.healthy());
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn ara_recovers_from_refusals_but_retires_a_faulted_generation() {
        let dir = tempfile::tempdir().unwrap();
        let store = || Store::beside(&dir.path().join("silent.velto"));
        let cancelled = AtomicBool::new(false);
        let mut worker = launch(fixture("fixture-ara", None), store(), &cancelled).unwrap();
        settle(&mut worker).unwrap();
        for failure in ["fail_archive", "fail_capture", "unstable"] {
            assert!(worker.worker.editor(0, failure).unwrap());
            assert!(worker.checkpoint().is_err());
            assert!(worker.ready());
            assert!(worker.worker.editor(0, "stable").unwrap());
            let saved = worker.checkpoint().unwrap();
            assert_eq!(saved.archive, b"silent document");
            worker.finish_checkpoint(false).unwrap();
        }
        assert!(worker.worker.editor(0, "fault_during_capture").unwrap());
        assert!(worker.checkpoint().is_err());
        assert!(!worker.ready());
        assert!(worker.endpoint(None).is_err());
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    #[test]
    fn ara_requires_real_roles_and_keeps_offline_workers_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = || Store::beside(&dir.path().join("silent.velto"));
        let cancelled = AtomicBool::new(false);
        let mut ordinary = launch(fixture("fixture", None), store(), &cancelled).unwrap();
        assert!(settle(&mut ordinary).unwrap_err().contains("ARA roles"));
        assert!(!ordinary.ready());
        assert!(
            launch(
                fixture("fixture-ara", None),
                store(),
                &AtomicBool::new(true)
            )
            .is_err()
        );
        let mut start = fixture("fixture-ara", None);
        start.offline = true;
        let mut worker = launch(start, store(), &cancelled).unwrap();
        settle(&mut worker).unwrap();
        assert_eq!(worker.latency_frames(), Some(17));
        assert!(worker.endpoint(None).is_err());
        assert!(
            worker
                .endpoint(Some(Arc::new(AtomicBool::new(false))))
                .is_ok()
        );
        assert!(worker.editor("open").is_err());
        assert!(worker.checkpoint().is_err());
        assert!(worker.archive().is_err());
        worker.verify().unwrap();
    }
}
