#[path = "session/actors.rs"]
mod actors;
#[path = "session/ara.rs"]
mod ara;
#[path = "session/audio_recording.rs"]
mod audio_recording;
#[path = "automation/mod.rs"]
mod automation;
#[path = "session/backups.rs"]
mod backups;
#[path = "session/chain_presets.rs"]
mod chain_presets;
#[path = "session/changes.rs"]
mod changes;
#[path = "session/client_context.rs"]
mod client_context;
#[path = "session/collect.rs"]
mod collect;
#[path = "session/count_in.rs"]
mod count_in;
#[path = "session/curve_io.rs"]
mod curve_io;
#[path = "session/curves.rs"]
mod curves;
#[path = "session/devices.rs"]
mod devices;
#[path = "session/draft_proposals.rs"]
mod draft_proposals;
#[path = "session/draft_store.rs"]
mod draft_store;
#[path = "session/drafts.rs"]
mod drafts;
#[path = "exports.rs"]
mod exports;
#[path = "files.rs"]
mod files;
#[path = "session/history.rs"]
mod history;
#[path = "session/managed.rs"]
mod managed;
#[path = "session/managed_desktop.rs"]
mod managed_desktop;
#[path = "session/media.rs"]
mod media;
#[path = "session/merge.rs"]
mod merge;
#[path = "midi.rs"]
mod midi;
#[path = "session/midi_input.rs"]
mod midi_input;
#[path = "session/midi_memory.rs"]
mod midi_memory;
#[path = "session/midi_ports/mod.rs"]
pub(crate) mod midi_ports;
#[path = "session/mix_snapshots.rs"]
mod mix_snapshots;
#[path = "session/pack.rs"]
mod pack;
#[path = "session/package_import.rs"]
mod package_import;
#[path = "session/participants.rs"]
mod participants;
#[path = "session/plugin_editor.rs"]
mod plugin_editor;
#[path = "session/plugin_history.rs"]
pub(crate) mod plugin_history;
#[path = "session/plugin_host.rs"]
mod plugin_host;
#[path = "session/proposals.rs"]
mod proposals;
#[path = "session/realtime.rs"]
mod realtime;
#[path = "session/recording.rs"]
mod recording;
#[path = "session/resources.rs"]
mod resources;
#[path = "session/retrospective.rs"]
mod retrospective;
#[path = "score.rs"]
mod score;
#[path = "session/source_language.rs"]
mod source_language;
#[path = "templates.rs"]
mod templates;
#[path = "session/time_map.rs"]
mod time_map;
#[path = "session/track_versions.rs"]
mod track_versions;
#[path = "transaction.rs"]
mod transaction;
#[path = "audio/transport.rs"]
mod transport;
#[path = "session/version_git.rs"]
mod version_git;
#[path = "session/version_retention.rs"]
mod version_retention;
#[path = "session/versions.rs"]
mod versions;

use crate::{
    api::{self, Command},
    audio::Audio,
    edit, format, identity,
    model::{Document, Project, Status},
    reload::{self, Watcher},
    settings::SettingsStore,
};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;

type Outcome<T> = Result<T, (&'static str, String)>;
fn invalid(msg: impl Into<String>) -> (&'static str, String) {
    ("invalid", msg.into())
}
fn io_error(e: std::io::Error) -> (&'static str, String) {
    ("io", e.to_string())
}
fn conflict() -> (&'static str, String) {
    (
        "conflict",
        "Project changed. Read the latest source and revision, then merge your edits.".into(),
    )
}

fn reset_levels(
    doc: &Document,
    state: &mut Status,
    audio: Option<&mut Audio>,
    project: &str,
    track: Option<&str>,
) -> Outcome<()> {
    let current = doc
        .project
        .as_ref()
        .ok_or_else(|| invalid("Fix the source before using this project."))?;
    if current.id != project {
        return Err(conflict());
    }
    state.levels.reset(current, track).map_err(invalid)?;
    if let Some(audio) = audio {
        audio.reset_levels(project, track);
    }
    Ok(())
}

enum Change {
    Edit,
    DeleteTrackDevices(std::collections::HashSet<String>),
    Device,
    ParameterMacros(plugin_history::parameters::parameter_macros::Batch),
    ReusePlugin {
        instance: String,
        reference: crate::plugin_state::StateRef,
    },
    Plugin {
        instance: String,
        state: crate::plugin_state::Snapshot,
        proposal: Option<Box<plugin_history::parameters::Proposal>>,
    },
    Undo,
    Redo,
}

pub struct Session {
    pub(crate) discovery: crate::plugins::Manager,
    background: crate::background::Scheduler,
    hosts: crate::plugins::host::Hosts,
    editors: plugin_editor::Editors,
    ara: ara::Runtime,
    settings: SettingsStore,
    backups: backups::Scheduler,
    purge_preview: Option<resources::Preview>,
    automation: automation::Runtime,
    export: exports::Queue,
    media_dirs: crate::media::access::Directories,
    media_relink: media::RelinkState,
    media: crate::audio::media::Pool,
    separation: media::separation::Jobs,
    path: PathBuf,
    watcher: Watcher,
    doc: Document,
    temporary_id: String,
    parse_cache: format::ParseCache,
    plugins: plugin_history::Plugins,
    read_error: Option<String>,
    state: Status,
    paused_timeline: bool,
    audio: Option<Audio>,
    provider: Box<dyn crate::audio::devices::Provider>,
    capture: Option<crate::audio::capture::Capture>,
    input_owner: Option<u64>,
    take: Option<audio_recording::Take>,
    pending_midi: crate::audio::live::Input,
    ports: midi_ports::Ports,
    recordings: recording::Recordings,
    retrospective: retrospective::Buffer,
    connection: Option<u64>,
    pub(crate) export_socket: std::sync::Weak<()>,
    trusted_plugin_request: bool,
    local_plugin_request: bool,
    desktop_connection: Option<u64>,
    trusted_device_request: bool,
    undo: Vec<history::Step>,
    redo: Vec<history::Step>,
    history_edit: Option<crate::model::history::Edit>,
    transaction_name: Option<String>,
    realtime: realtime::Realtime,
    managed: Option<managed::Managed>,
    workspace: Option<crate::package_workspace::Workspace>,
    package_path: Option<PathBuf>,
    package_error: Option<String>,
    package_links: Vec<String>,
    package_dirty: bool,
    package_access: collect::package_access::Approvals,
    lease: Option<crate::project_lock::ProjectLock>,
    contexts: client_context::Contexts,
    participants: participants::Participants,
    merges: merge::Merges,
    proposal_receipts: proposals::Receipts,
    changes: changes::Changes,
    actor_id: String,
    drafts: drafts::Drafts,
    draft_reviews: draft_proposals::Reviews,
    recovery: Option<crate::package_workspace::recovery::Recovery>,
}

impl Session {
    pub fn open(path: PathBuf, config: PathBuf) -> Self {
        let settings = SettingsStore::open(config);
        let watcher = Watcher::start(path.clone());
        let mut session = Self::empty(path, settings, watcher);
        session
            .retrospective
            .configure(session.settings.retrospective_midi());
        session.apply_audio_settings();
        session.external(session.read());
        session
    }

    fn empty(path: PathBuf, settings: SettingsStore, watcher: Watcher) -> Self {
        let file = path.to_string_lossy().into_owned();
        let revision = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros() as u64;
        let background = crate::background::Scheduler::default();
        Self {
            discovery: crate::plugins::Manager::with_background(background.clone()),
            background,
            hosts: Default::default(),
            editors: Default::default(),
            ara: Default::default(),
            settings,
            backups: Default::default(),
            purge_preview: None,
            automation: Default::default(),
            export: Default::default(),
            media_dirs: Default::default(),
            media_relink: Default::default(),
            media: Default::default(),
            separation: Default::default(),
            path,
            watcher,
            temporary_id: identity::fresh(),
            parse_cache: Default::default(),
            doc: Document {
                file,
                revision,
                project: None,
                source: String::new(),
                error: None,
            },
            read_error: None,
            plugins: Default::default(),
            state: Status::default(),
            paused_timeline: false,
            audio: None,
            provider: Box::new(crate::audio::devices::System::default()),
            capture: None,
            input_owner: None,
            take: None,
            pending_midi: Default::default(),
            ports: Default::default(),
            recordings: Default::default(),
            retrospective: Default::default(),
            connection: None,
            export_socket: Default::default(),
            trusted_plugin_request: false,
            local_plugin_request: false,
            desktop_connection: None,
            trusted_device_request: false,
            undo: vec![],
            redo: vec![],
            history_edit: None,
            transaction_name: None,
            realtime: Default::default(),
            managed: Default::default(),
            workspace: Default::default(),
            package_path: Default::default(),
            package_error: Default::default(),
            package_links: Vec::new(),
            package_dirty: Default::default(),
            package_access: Default::default(),
            lease: Default::default(),
            contexts: Default::default(),
            participants: Default::default(),
            merges: Default::default(),
            proposal_receipts: Default::default(),
            changes: Default::default(),
            actor_id: "local".into(),
            drafts: Default::default(),
            draft_reviews: Default::default(),
            recovery: None,
        }
    }
    fn read(&self) -> Result<String, String> {
        reload::read_text(&self.path, String::new())
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    fn startup_plugin_references(
        &self,
    ) -> Vec<(crate::model::plugins::PluginFormat, String, String)> {
        self.doc
            .project
            .iter()
            .flat_map(Project::plugin_devices)
            .filter_map(|(_, _, _, device)| {
                Some((
                    device.format,
                    device.class_id.clone(),
                    device.fingerprint.clone()?,
                ))
            })
            .collect()
    }

    pub(crate) fn restore_launch_folders(&mut self) {
        #[cfg(all(windows, target_arch = "x86_64"))]
        if self.discovery.has_launch_roots() && self.settings.check_plugin_startup().is_ok() {
            self.discovery
                .restore_launch_folders(&self.settings, self.startup_plugin_references());
        }
        #[cfg(not(all(windows, target_arch = "x86_64")))]
        self.discovery.restore_launch_folders(&self.settings);
    }
    pub fn poll(&mut self) {
        self.discovery.poll();
        self.poll_hosts();
        if self.poll_ara() {
            self.update_audio();
        }
        self.poll_plugin_editor();
        self.poll_exports();
        self.settings.poll();
        self.retrospective
            .configure(self.settings.retrospective_midi());
        self.retrospective.expire();
        self.poll_midi_ports();
        self.poll_editor_bindings();
        self.poll_separation();
        self.apply_audio_settings();
        if self.managed.is_some() {
            self.refresh();
        } else {
            self.poll_devices();
        }
        self.poll_automation();
        self.sync_midi_selection();
        self.poll_backups(std::time::Instant::now());
        self.release_idle_realtime();
        let Some(update) = self.watcher.poll() else {
            return;
        };
        if match &update {
            Ok(text) => self.read_error.is_none() && self.doc.source == *text,
            Err(e) => self.read_error.as_ref() == Some(e),
        } {
            return;
        }
        // Ignore stale notifications that raced an API save.
        if update == self.read() {
            self.external_change(update);
            self.sync_midi_selection();
        } else {
            // The worker must observe the last *installed* bytes, even if the file
            // changes back to the rejected candidate between its next two samples.
            self.watcher.reset();
        }
    }
    fn external(&mut self, update: Result<String, String>) {
        self.separation.clear();
        self.package_dirty |= self.workspace.is_some();
        if self.private_view() {
            // A watcher event has no authenticated author, even if the previous
            // transaction belonged to the sole connected editor.
            self.drafts.pending.unattributed = true;
        }
        self.interrupt_take("The project changed during recording.");
        self.hosts.clear();
        self.recordings.clear();
        self.undo.clear();
        self.redo.clear();
        self.sync_history();
        self.media.discard_redo();
        self.doc.revision += 1;
        self.read_error = update.as_ref().err().cloned();
        match update {
            Err(e) => self.doc.error = Some(e),
            Ok(source) => {
                let parsed = self
                    .parse_cache
                    .parse_document(&source, &self.temporary_id)
                    .and_then(|pair| {
                        self.check_package_media(&pair.0).map_err(|e| e.1)?;
                        Ok(pair)
                    });
                let next = parsed
                    .as_ref()
                    .ok()
                    .map(|(p, states)| (p, source.as_str(), states));
                if let Err((_, message)) = self.preserve_resources(next, None, || Ok(())) {
                    // Retry the same external save once its resources are writable.
                    self.read_error = Some(message.clone());
                    self.doc.error = Some(message);
                    self.watcher.reset();
                    return;
                }
                self.doc.source = source;
                match parsed {
                    Ok((p, states)) => {
                        self.refresh();
                        self.plugins.reset(states);
                        self.install(p);
                    }
                    Err(e) => self.doc.error = Some(e),
                }
            }
        }
    }
    fn install(&mut self, p: Project) {
        self.interrupt_take("The project changed during recording.");
        self.hosts
            .reconcile(&p, &self.plugins.index, &self.discovery, self.doc.revision);
        if self.doc.project.as_ref().is_some_and(|old| old.id != p.id) {
            self.media.clear();
            self.retrospective.clear();
        }
        self.media.reconcile(&p);
        self.recordings.clear();
        if let Some(track) = &self.state.devices.armed_track
            && !p.tracks.iter().any(|t| t.id == *track)
        {
            self.disarm();
        }
        self.pending_midi.reconcile(&p);
        self.state.levels.reconcile(&p);
        self.doc.error = None;
        self.clamp_region(p.beats());
        self.state.beat = self.state.beat.min(p.beats());
        if let Some(track) = p
            .tracks
            .iter()
            .find(|t| Some(&t.id) == self.state.track.as_ref())
        {
            if self.state.clip.is_some()
                && !track
                    .clips
                    .iter()
                    .any(|c| Some(&c.id) == self.state.clip.as_ref())
            {
                self.state.clip = None;
            }
        } else if let Some(first) = p.tracks.first() {
            self.state.track = Some(first.id.clone());
            self.state.clip = first.clips.first().map(|c| c.id.clone());
        }
        self.automation
            .compare_project(self.doc.project.as_ref(), &p);
        if !self.private_view() {
            self.reconcile_client_contexts(&p);
            self.reconcile_participants(&p);
        }
        self.doc.project = Some(p);
        self.update_audio();
        self.poll_timed(self.midi_time_us());
    }
    fn refresh(&mut self) {
        // Export completion may commit a consolidation. Only poll between
        // commands, never inside a save or a revision-checked operation.
        let playing = self.state.playing;
        self.poll_devices();
        if let (Some(a), Some(p)) = (&mut self.audio, &self.doc.project) {
            let pass = a.refresh(&mut self.state, p);
            self.recordings.observe(&self.state, p.beats(), pass);
        }
        if playing && !self.state.playing {
            self.retrospective.transition(&self.state);
        }
    }

    fn project(&self) -> Outcome<&Project> {
        self.doc
            .project
            .as_ref()
            .ok_or_else(|| invalid("Fix the source before using this project."))
    }
    fn check(&self, rev: u64) -> Outcome<()> {
        if rev != self.doc.revision || self.read_error.is_some() {
            Err(conflict())
        } else {
            Ok(())
        }
    }
    fn verify_source(&self) -> Outcome<()> {
        if self.read().as_ref() != Ok(&self.doc.source) {
            return Err(conflict());
        }
        Ok(())
    }
    fn save(&mut self, text: String, change: Change) -> Outcome<()> {
        self.save_with_publication(text, change, None, &[])
            .map(|_| ())
    }

    fn save_with_publication(
        &mut self,
        mut text: String,
        change: Change,
        recording: Option<&str>,
        outputs: &[crate::audio::wav::FreezeOutput],
    ) -> Outcome<Option<String>> {
        if text.starts_with('\u{feff}') {
            text.remove(0);
        }
        let (project, states) = self
            .parse_cache
            .parse_document(&text, &self.temporary_id)
            .map_err(invalid)?;
        let mut new_ids = Vec::with_capacity(outputs.len());
        for output in outputs {
            if !project.media.iter().any(|s| output.loaded.matches(s)) {
                return Err(invalid("The packaged media declaration changed."));
            }
            new_ids.push(output.loaded.native.id.as_str());
        }
        self.check_package_media_except(&project, &new_ids)?;
        if text == self.doc.source {
            return self.verify_source().map(|()| None);
        }
        let (temp, staged) =
            crate::package_workspace::Staging::prepare(&self.path, text.as_bytes())
                .map_err(io_error)?;
        self.check_ara_change(&project)?;
        self.check_device_write(&project, &text, &states, &change)?;
        if matches!(change, Change::Edit | Change::DeleteTrackDevices(_)) {
            self.hosts.check_buses(&project).map_err(invalid)?;
        }
        let prepared = self.prepare_plugin_change(&states, &change)?;
        self.verify_source()?;
        let mut touched = Vec::new();
        if let Change::ParameterMacros(batch) = &change {
            self.check_macro_hosts(batch)?;
        } else {
            self.check_host_write(&change)?;
        }
        let pending =
            managed::PackageFreeze::stage(self, outputs, (&project, &text, &states), recording)?;
        let saved_package = pending.is_some();
        let recording_version = if let Some(publication) = &pending {
            publication.index.recording_version.clone()
        } else {
            self.preserve_resources(Some((&project, &text, &states)), recording, || {
                self.verify_resource_source()
            })?
        };
        let publication = self
            .hosts
            .restore_states(&project, &states, &mut touched)
            .map_err(invalid)
            .and_then(|()| {
                let path = self.path.clone();
                reload::replace(
                    temp,
                    &path,
                    || {
                        staged.verify(&path).map_err(io_error)?;
                        if let Change::ParameterMacros(batch) = &change {
                            self.recheck_parameter_macros(batch, &prepared, &states)?;
                        } else {
                            self.recheck_plugin_write(&change, &prepared, &states)?;
                        }
                        self.verify_source()
                    },
                    io_error,
                )
            });
        let publication = if let Some(freeze) = pending {
            freeze.finish(self, &text, publication)
        } else {
            publication
        };
        if let Err((code, reason)) = publication {
            if !touched.is_empty() {
                self.hosts
                    .retire_states(&touched, &self.plugins.index, reason.clone());
                self.update_audio();
            }
            return Err((code, reason));
        }
        self.hosts.confirm_capture(&states);
        if self.doc.error.is_some() {
            // A repaired external document cannot inherit a previous binding
            // just by repeating its instance ID and resource references.
            self.plugins.reset(states);
        } else {
            self.plugins.install(states, prepared);
        }
        self.watcher.saved(&text);
        // The persisted document is final. Borrow both versions for history
        // before moving the old text to undo and installing the new graph.
        let next = Document {
            revision: self.doc.revision + 1,
            file: self.doc.file.clone(),
            source: text,
            project: Some(project),
            error: None,
        };
        let edit = self.committed_edit(&change, next.project.as_ref().unwrap());
        let edit = self.changes.record(
            &self.actor_id,
            &self.doc,
            &next,
            self.managed.is_some(),
            edit,
        );
        let action = self
            .transaction_name
            .clone()
            .unwrap_or_else(|| history::operation_name(&edit));
        let previous = std::mem::replace(&mut self.doc.source, next.source);
        match change {
            Change::Edit
            | Change::DeleteTrackDevices(_)
            | Change::Device
            | Change::ParameterMacros(_)
            | Change::Plugin { .. }
            | Change::ReusePlugin { .. } => {
                self.redo.clear();
                self.media.discard_redo();
                if self.doc.error.is_none() {
                    self.undo.push(history::Step {
                        actor_id: self.actor_id.clone(),
                        name: self
                            .transaction_name
                            .clone()
                            .unwrap_or_else(|| history::operation_name(&edit)),
                        source: previous,
                        version_focus: None,
                        id: next.revision,
                        edit,
                    });
                }
            }
            Change::Undo => {
                self.media.undo_freezes(next.project.as_ref().unwrap());
                history::transfer(&mut self.undo, &mut self.redo, previous);
            }
            Change::Redo => {
                self.media.redo_freezes(next.project.as_ref().unwrap());
                history::transfer(&mut self.redo, &mut self.undo, previous);
            }
        }
        self.track_transaction(&action);
        self.sync_history();
        self.doc.revision += 1;
        self.refresh();
        for output in outputs {
            self.media.install(output.loaded.clone());
        }
        self.install(next.project.unwrap());
        self.package_dirty = self.workspace.is_some() && (!saved_package || self.private_view());
        self.note_private_edit();
        Ok(recording_version)
    }
    fn arrange(
        &mut self,
        revision: u64,
        apply: impl FnOnce(&Project, &str) -> Result<edit::Edit, String>,
    ) -> Outcome<()> {
        self.arrange_as(revision, Change::Edit, apply)
    }
    fn arrange_as(
        &mut self,
        revision: u64,
        change: Change,
        apply: impl FnOnce(&Project, &str) -> Result<edit::Edit, String>,
    ) -> Outcome<()> {
        self.check(revision)?;
        if let Some(e) = &self.doc.error {
            return Err(invalid(e));
        }
        let edit = apply(self.project()?, &self.doc.source).map_err(invalid)?;
        self.save(edit.source, change)?;
        if let Some((track, clip)) = edit.select {
            self.state.track = Some(track);
            self.state.clip = clip;
        }
        Ok(())
    }
    #[cfg(test)]
    fn socket_reply(
        &mut self,
        connection: u64,
        source: &'static str,
        nonce: Option<u128>,
        request: Value,
    ) -> Value {
        let command = serde_json::from_value(request).unwrap();
        serde_json::from_str(&self.dispatch_socket(connection, command, source, nonce)).unwrap()
    }

    #[cfg(test)]
    fn dispatch(&mut self, command: Command) -> String {
        self.dispatch_from(0, command, "client")
    }
    #[cfg(test)]
    pub fn dispatch_from(
        &mut self,
        connection: u64,
        command: Command,
        source: &'static str,
    ) -> String {
        self.dispatch_socket(connection, command, source, None)
    }

    fn trusted_desktop(&self) -> bool {
        self.trusted_plugin_request
    }

    fn desktop_plugin_request(
        &self,
        command: &Command,
        source: &str,
        challenge: Option<u128>,
    ) -> bool {
        source == "gui"
            && matches!(
                command,
                Command::DiscoverPlugins { .. }
                    | Command::ListPlugins { .. }
                    | Command::ListPluginTrust {}
                    | Command::RevokePluginTrust { .. }
                    | Command::SetPluginPaths { .. }
                    | Command::ScanPlugin { .. }
                    | Command::CancelPluginScan { .. }
                    | Command::ControlPluginHost { .. }
                    | Command::EditAraClip { .. }
                    | Command::Separation(_)
                    | Command::CheckPluginExit { .. }
                    | Command::ControlPluginEditor { .. }
                    | Command::PlacePluginEditor { .. }
                    | Command::PackProject { .. }
                    | Command::SetParticipant { .. }
                    | Command::ResolveProposal { .. }
                    | Command::ListChanges {}
                    | Command::UndoChange { .. }
                    | Command::SetRealtimeMode { .. }
            )
            && challenge.is_some_and(|nonce| self.desktop_matches(nonce))
    }

    pub fn dispatch_socket(
        &mut self,
        connection: u64,
        command: Command,
        source: &'static str,
        challenge: Option<u128>,
    ) -> String {
        self.poll_exports();
        self.refresh();
        self.sync_history();
        // Live control is scoped to this dispatch. Approved recording jobs
        // additionally check the original arm when their worker completes.
        self.connection = Some(connection);
        self.state.devices.owns_input = self.input_owner == Some(connection);
        // Never lend the desktop's identity to nested actions, transactions,
        // adapter requests or later work dispatched on the control thread.
        self.trusted_plugin_request = self.desktop_plugin_request(&command, source, challenge);
        let desktop = source == "gui" && challenge.is_some_and(|nonce| self.desktop_matches(nonce));
        let desktop_sync = desktop && matches!(&command, Command::Sync { .. });
        // A client label cannot grant desktop access. Only direct loopback
        // operations may consult a prior native decision, never their callers.
        self.local_plugin_request = cfg!(all(windows, target_arch = "x86_64"))
            && (desktop || (self.managed.is_none() && matches!(source, "gui" | "cli")))
            && matches!(
                &command,
                Command::ControlPluginHost { .. }
                    | Command::ControlPluginEditor { .. }
                    | Command::EditAraClip { .. }
            );
        let history_request = matches!(
            &command,
            Command::Undo { .. } | Command::Redo { .. } | Command::UndoChange { .. }
        );
        let keyboard =
            source == "client" && challenge.is_some_and(|nonce| self.desktop_midi_matches(nonce));
        if desktop && self.desktop_connection != Some(connection) {
            self.separation.clear();
            if let Some(previous) = self.desktop_connection {
                self.retrospective.disconnect(previous);
                self.forget_client_context(previous);
                self.drop_participant(previous);
            }
            self.desktop_connection = Some(connection);
        }
        self.trusted_device_request = match &command {
            Command::MidiInput(_) | Command::MidiRecording(_) => desktop || keyboard,
            Command::QueueExports(batch) if batch.realtime => desktop,
            Command::RetryExport { job, .. } if self.export.is_realtime(*job) => desktop,
            Command::Get {}
            | Command::Sync { .. }
            | Command::ListAudioDevices {}
            | Command::ListMidiPorts {}
            | Command::MidiConsole { .. }
            | Command::RetrospectiveMidi(_)
            | Command::SetRetrospectiveMidi { .. }
            | Command::ConnectMidiPort { .. }
            | Command::RememberMidiInput { .. }
            | Command::DisconnectMidiPort { .. }
            | Command::ReadMidiEvents { .. }
            | Command::ConfigureAudio { .. }
            | Command::SetAudioInput { .. }
            | Command::AudioRecording(_) => desktop,
            _ => false,
        };
        let keyboard_probe =
            source == "client" && challenge.is_some() && matches!(command, Command::Status {});
        let verified_catalog = matches!(command, Command::Describe {})
            && challenge.is_some_and(|nonce| self.desktop_matches(nonce));
        self.drafts.reply_revision = None;
        let snapshot = matches!(command, Command::Get {} | Command::Sync { .. });
        self.retrospective.identify(connection, source, desktop);
        if self.managed.is_none()
            && (snapshot
                || matches!(
                    command,
                    Command::ConnectMidiPort { .. }
                        | Command::RetrospectiveMidi(_)
                        | Command::SetRetrospectiveMidi { .. }
                ))
        {
            self.retrospective.authorize(connection, desktop);
        }
        let mut result = self.dispatch_scoped(
            connection,
            command,
            source,
            desktop || verified_catalog,
            keyboard,
        );
        // Publish on this direct reply only, never on Status or a nested get.
        if snapshot
            && let Ok(reply) = &mut result
            && let Some(status) = self.retrospective_status()
        {
            reply["retrospective_midi"] = json!(status);
        }
        self.retrospective.revoke();
        self.sync_midi_selection();
        self.poll_separation();
        self.release_idle_realtime();
        self.trusted_plugin_request = false;
        self.local_plugin_request = false;
        self.trusted_device_request = false;
        self.state.devices.owns_input = false;
        self.connection = None;
        if let Ok(reply) = &mut result {
            if desktop_sync && let Some(events) = self.take_plugin_editor_events(connection) {
                reply["plugin_editor_events"] = events;
            }
            if desktop_sync && !self.editors.history.is_empty() {
                reply["editor_history"] = json!(std::mem::take(&mut self.editors.history));
            }
            if keyboard_probe {
                reply["desktop_midi"] = json!(keyboard);
            }
            if desktop {
                let (input, recording) = if self.managed.is_some() {
                    self.desktop_audio_access(connection)
                } else {
                    (true, true)
                };
                // Project writes can also return a status. Only modify the
                // outgoing snapshot, never the grants seen by automation.
                for path in ["/status/devices", "/transport/devices"] {
                    if let Some(Value::Object(devices)) = reply.pointer_mut(path) {
                        devices.insert("input_allowed".into(), json!(input));
                        devices.insert("recording_allowed".into(), json!(recording));
                    }
                }
            }
        }
        match result {
            Ok(result) => json!({"ok":true,"result":result}),
            Err((code, error)) => {
                let error = if history_request {
                    crate::model::history::diagnostic(&error)
                } else {
                    error
                };
                let revision = if self.private_view() && !desktop {
                    self.drafts
                        .reply_revision
                        .unwrap_or(self.shared_document().revision)
                } else {
                    self.doc.revision
                };
                json!({"ok":false,"code":code,"error":error,"revision":revision})
            }
        }
        .to_string()
    }
    #[cfg(test)]
    fn execute(&mut self, command: Command) -> Outcome<Value> {
        self.run_command(command, "client")
    }
    fn execute_from(&mut self, command: Command, client: &'static str) -> Outcome<Value> {
        self.with_history_edit(history::describe(&command), |s| {
            s.execute_command(command, client)
        })
    }
    fn execute_command(&mut self, command: Command, client: &'static str) -> Outcome<Value> {
        use Command::*;
        let current = self.doc.revision;
        self.check_realtime_command(&command)?;
        let status_request = matches!(&command, Status {});
        if client == "mcp"
            && matches!(
                &command,
                Sync { view: Some(_), .. } | ExecuteAction { ui: Some(_), .. }
            )
        {
            return Err(("denied", "Only the desktop can publish a view.".into()));
        }
        match &command {
            EditMedia(api::MediaEdit { revision, .. }) | EditCurves { revision, .. } => {
                self.check(*revision)?;
                self.check_source_ids([&command])?;
            }
            _ => {}
        }
        match command {
            Describe {} => {
                let mut catalog = api::describe();
                catalog["extensions"] = self.automation.mcp_tools();
                return Ok(catalog);
            }
            GetContext {
                fields,
                window,
                selection,
            } => {
                return self.snapshot(window.as_deref(), None, selection, "api", fields.as_deref());
            }
            ListCapabilities {} => return Ok(automation::capabilities()),
            ListResources {
                filter,
                offset,
                limit,
            } => {
                return self.list_resources(filter, offset, limit);
            }
            ProtectResource {
                revision,
                id,
                protected,
            } => {
                self.protect_resource(revision, &id, protected)?;
            }
            PreviewPurgeUnusedData {
                revision,
                recursive,
                include_history,
            } => {
                return self.preview_purge(revision, recursive, include_history);
            }
            PurgeUnusedData {
                revision,
                preview_id,
                confirm_history,
            } => {
                return self.purge(revision, &preview_id, confirm_history);
            }
            ReuseResource {
                revision,
                id,
                version,
                track,
                start,
                instance,
            } => {
                self.reuse_resource(
                    revision,
                    &id,
                    version.as_deref(),
                    track.as_deref(),
                    start,
                    instance,
                )?;
            }
            Query {
                entity,
                filter,
                fields,
                offset,
                limit,
            } => {
                return self.query(
                    &entity,
                    filter,
                    fields,
                    offset.unwrap_or(0),
                    limit.unwrap_or(100),
                    true,
                );
            }
            ListActions { origin } => {
                return Ok(self
                    .automation
                    .list(client == "mcp" || origin.as_deref() == Some("mcp")));
            }
            DescribeAction { id, origin } => {
                return self
                    .automation
                    .describe(&id, client == "mcp" || origin.as_deref() == Some("mcp"));
            }
            ExecuteAction {
                id,
                input,
                preview,
                arguments,
                revision,
                selection,
                window,
                ui,
                origin,
            } => {
                return self.invoke(automation::Invocation {
                    id,
                    input,
                    preview: preview.unwrap_or(false),
                    arguments: arguments.unwrap_or_else(|| json!({})),
                    revision,
                    selection,
                    window,
                    ui,
                    origin: if client == "mcp" {
                        "mcp".into()
                    } else {
                        origin.unwrap_or_else(|| client.into())
                    },
                });
            }
            GetActionsStatus { job, origin } => {
                return self
                    .automation
                    .tasks(job, client == "mcp" || origin.as_deref() == Some("mcp"));
            }
            CancelAction { job, origin } => {
                return self
                    .automation
                    .cancel(job, client == "mcp" || origin.as_deref() == Some("mcp"));
            }
            Transaction {
                revision,
                edits,
                name,
            } => {
                if let Some(label) = &name {
                    versions::label(label)?;
                }
                self.transaction_name = name;
                let result = self.transaction(revision, edits, false);
                self.transaction_name = None;
                return result;
            }
            PreviewTransaction { revision, edits } => {
                return self.transaction(revision, edits, true);
            }
            GetChanges {
                since,
                topics,
                subscription,
                limit,
            } => {
                return self.automation.changes(
                    since,
                    topics,
                    subscription,
                    limit,
                    client == "mcp",
                );
            }
            SubscribeEvents {
                topics,
                exclude_origin,
                min_interval_ms,
            } => {
                return self.automation.subscribe(
                    topics,
                    exclude_origin,
                    min_interval_ms,
                    client == "mcp",
                );
            }
            UnsubscribeEvents { subscription } => {
                return self.automation.unsubscribe(subscription, client == "mcp");
            }
            EditTrack(e) => {
                let change = self.track_change(std::iter::once(&e));
                self.arrange_as(e.revision, change, |p, s| edit::track(p, s, e))?;
            }
            EditTrackVersion(e) => self.edit_track_version(e)?,
            EditMixSnapshot(e) => self.edit_mix_snapshot(e)?,
            EditModulation {
                revision,
                modulation,
            } => self.arrange(revision, |p, s| edit::modulation::replace(p, s, modulation))?,
            EditVca(e) => self.arrange(e.revision, |p, s| edit::vca::apply(p, s, e))?,
            EditMedia(e) => self.edit_media_with_import(e)?,
            Separation(request) => return self.separation_request(request),
            ReadMediaPeaks(query) => return self.read_media_peaks(query),
            ReadMediaTransients(query) => return self.read_media_transients(query),
            PrepareMedia {
                revision,
                id,
                action,
                path,
                fingerprint,
            } => {
                return self.prepare_media(
                    revision,
                    &id,
                    action,
                    path.as_deref(),
                    fingerprint.as_deref(),
                );
            }
            PreviewMediaRelink {
                revision,
                directory,
            } => return self.preview_media_relink(revision, &directory),
            PollMediaRelink { preview_id } => return self.poll_media_relink(&preview_id),
            CancelMediaRelink { preview_id } => return self.cancel_media_relink(&preview_id),
            ApplyMediaRelink {
                revision,
                preview_id,
                choices,
            } => self.apply_media_relink(revision, &preview_id, choices)?,
            CheckMedia { revision, id } => {
                self.check(revision)?;
                if let Some(error) = &self.doc.error {
                    return Err(invalid(error));
                }
                let items = self.check_media_references(id.as_deref())?;
                return Ok(json!({"revision":revision, "items":items}));
            }
            EditNetwork { revision, network } => {
                return self.edit_network(revision, network, false);
            }
            EditRouting(e) => self.arrange(e.revision, |p, s| edit::routing(p, s, e))?,
            EditClip(e) => {
                self.check(e.revision)?;
                let ids = self.pattern_ids()?;
                self.arrange(e.revision, |p, s| edit::clip(p, s, e, &ids))?;
            }
            EditNote(e) => {
                self.check(e.revision)?;
                let ids = self.pattern_ids()?;
                self.arrange(e.revision, |p, s| edit::note_batch(p, s, &[e], &ids))?;
            }
            EditTimeMap {
                revision,
                initial_meter,
                changes,
            } => self.arrange(revision, |p, s| {
                edit::time_map(p, s, initial_meter, changes)
            })?,
            ConvertTime(query) => {
                return time_map::convert(self.project()?, current, query).map_err(invalid);
            }
            SetTransport {
                metronome,
                loop_start,
                loop_end,
                master_gain,
            } => {
                self.set_transport(metronome, loop_start, loop_end, master_gain)?;
            }
            ResetLevels { project, track } => {
                reset_levels(
                    &self.doc,
                    &mut self.state,
                    self.audio.as_mut(),
                    &project,
                    track.as_deref(),
                )?;
            }
            ExportWav { path } => return self.export_wav(path),
            QueueExports(batch) => {
                if batch.request_plugin_hosts && !matches!(client, "cli" | "gui") {
                    return Err((
                        "denied",
                        "Only a local GUI or CLI can request plugin export prompts.".into(),
                    ));
                }
                return self.queue_exports(batch);
            }
            Consolidate {
                revision,
                clips,
                start,
                end,
                path,
                sample_rate,
            } => {
                if !matches!(client, "cli" | "gui")
                    && crate::audio::ara::selection_requires_host(self.project()?, &clips)
                {
                    return Err((
                        "denied",
                        "Use a local GUI or CLI to request plugin execution".into(),
                    ));
                }
                return self.consolidate(revision, clips, start, end, path, sample_rate);
            }
            FreezeTrack {
                revision,
                track,
                sample_rate,
                request_plugin_hosts,
            } => {
                if request_plugin_hosts && !matches!(client, "cli" | "gui") {
                    return Err((
                        "denied",
                        "Only a local GUI or CLI can request plugin freeze prompts.".into(),
                    ));
                }
                return self.freeze_track(revision, track, sample_rate, request_plugin_hosts);
            }
            ThawTrack { revision, track } => {
                self.arrange(revision, |p, s| edit::thaw(p, s, &track))?;
            }
            CancelExport { job } => return self.cancel_export(job),
            RetryExport {
                job,
                path,
                priority,
            } => {
                if self.export.needs_hosts(job) && !matches!(client, "cli" | "gui") {
                    return Err((
                        "denied",
                        "Retry plugin exports from a local GUI or CLI.".into(),
                    ));
                }
                return self.retry_export(job, path, priority);
            }
            ImportMidi { revision, path } => self.import_midi(revision, &path)?,
            ImportMidiControls {
                revision,
                path,
                track,
                beat,
                from_beat,
                channel,
            } => {
                return self.import_midi_controls(
                    revision,
                    &path,
                    &track,
                    beat.unwrap_or(0.),
                    from_beat.unwrap_or(0.),
                    channel,
                );
            }
            ExportMidi { path } => self.export_midi(&path)?,
            PreviewMusicXml { revision, path } => return self.preview_music_xml(revision, &path),
            ImportMusicXml {
                revision,
                path,
                fingerprint,
            } => self.import_music_xml(revision, &path, &fingerprint)?,
            ExportMusicXml { revision, path } => return self.export_music_xml(revision, &path),
            ExportScorePrint {
                revision,
                path,
                track,
            } => return self.export_score_print(revision, &path, track.as_deref()),
            MidiInput(input) => return self.midi_input(input),
            MidiRecording(request) => return self.midi_recording(request),
            RetrospectiveMidi(request) => return self.retrospective_midi(request),
            SetRetrospectiveMidi { settings } => return self.set_retrospective_midi(settings),
            ListMidiPorts {} => {
                self.refresh_midi_ports();
                return Ok(json!(self.midi_port_status()));
            }
            ConnectMidiPort {
                port,
                targets,
                automatic,
            } => return self.connect_midi_port(port, targets, automatic),
            RememberMidiInput {
                port,
                targets,
                reconnect,
            } => return self.remember_midi_input(&port, targets, reconnect),
            MidiConsole {
                action,
                input,
                output,
                protocol,
            } => return self.midi_console(&action, &input, &output, &protocol),
            DisconnectMidiPort { port } => return self.disconnect_midi_port(&port),
            ReadMidiEvents { since, limit } => {
                return self
                    .ports
                    .events(since, limit.unwrap_or(128), self.trusted_device_request);
            }
            ListPlugins { include_preview } => {
                return Ok(if self.trusted_desktop() {
                    let mut page = self.discovery.desktop_list(&self.settings, include_preview);
                    // Reading the catalog requires fewer capabilities than refreshing it.
                    // The subsequent command still checks the live grant and folder version.
                    let allowed = self.managed.is_none()
                        || self.connection.is_some_and(|id| {
                            self.check_participant(
                                id,
                                &Command::DiscoverPlugins {
                                    paths_version: None,
                                    startup: false,
                                },
                            )
                            .is_ok()
                        });
                    page["can_discover"] = json!(crate::plugins::SUPPORTED && allowed);
                    page
                } else {
                    self.discovery.list_for_poll(include_preview)
                });
            }
            ListPluginTrust {} | RevokePluginTrust { .. } => {
                if !cfg!(all(windows, target_arch = "x86_64"))
                    || client != "gui"
                    || !self.trusted_desktop()
                    || self.connection.is_none()
                    || self.connection != self.desktop_connection
                {
                    return Err((
                        "denied",
                        "Use the verified Windows desktop to manage plug-in trust.".into(),
                    ));
                }
                let path = self.settings.path();
                return if let RevokePluginTrust { id } = command {
                    crate::plugins::trust::revoke(path, &id)
                } else {
                    crate::plugins::trust::list(path)
                }
                .map_err(invalid);
            }
            SetPluginPaths {
                paths_version,
                paths,
                reset,
                discover,
                check_on_startup,
            } => {
                if !self.trusted_desktop() {
                    return Err((
                        "denied",
                        "Choose plug-in folders in the engine-launched desktop.".into(),
                    ));
                }
                return self.discovery.set_paths(
                    &mut self.settings,
                    &paths_version,
                    paths,
                    reset,
                    discover,
                    check_on_startup,
                );
            }
            ListPluginDevices {} => return self.list_plugin_devices(),
            ListChainPresets {} => return self.list_chain_presets(),
            SaveChainPreset {
                revision,
                track,
                name,
            } => {
                return self.save_chain_preset(revision, &track, &name);
            }
            PreviewChainPreset(load) => return self.load_chain_preset(load, true),
            ApplyChainPreset(load) => return self.load_chain_preset(load, false),
            ListPluginEditors {} => return self.list_plugin_editors(),
            ListAraEditors {} => return self.list_ara_editors(),
            EditAraClip {
                revision,
                clip_uid,
                action,
                module_id,
                class_id,
            } => {
                if !matches!(client, "cli" | "gui") {
                    return Err((
                        "denied",
                        "Use a local GUI or CLI to request plugin execution".into(),
                    ));
                }
                return self.edit_ara_clip(
                    revision,
                    &clip_uid,
                    &action,
                    module_id.as_deref(),
                    class_id.as_deref(),
                );
            }
            SetInstrumentParts {
                revision,
                instance,
                parts,
            } => self.arrange(revision, |p, s| edit::parts::set(p, s, &instance, &parts))?,
            ListPluginHosts {} => return Ok(self.host_status()),
            CheckPluginExit { revision } => return self.check_plugin_exit(revision),
            ControlPluginHost {
                revision,
                action,
                instance,
                isolated,
                generation,
            } => {
                return self.control_plugin_host(
                    client, revision, action, &instance, isolated, generation,
                );
            }
            PlacePluginEditor {
                revision,
                instance,
                generation,
                surface,
            } => {
                return self.place_plugin_editor(revision, &instance, generation, surface);
            }
            ControlPluginEditor {
                revision,
                instance,
                generation,
                action,
                embed_ticket,
                external_ticket,
            } => {
                let ticket = match (embed_ticket, external_ticket) {
                    (Some(_), Some(_)) => return Err(invalid("Specify only one editor ticket.")),
                    (Some(id), None) => Some(plugin_editor::OpenTicket::Embedded(id)),
                    (None, Some(id)) => Some(plugin_editor::OpenTicket::External(id)),
                    (None, None) => None,
                };
                return self.control_plugin_editor(
                    revision, &instance, generation, action, ticket, client,
                );
            }
            EditPluginDevice(edit) => return self.edit_plugin_device(edit, false),
            CancelPluginScan { scan_id } => {
                if !matches!(client, "cli" | "gui") {
                    return Err((
                        "denied",
                        "Cancel the scan from the initiating local client.".into(),
                    ));
                }
                let connection = self
                    .connection
                    .ok_or(("denied", "A direct connection is required.".to_owned()))?;
                return self.discovery.cancel_scan(connection, &scan_id);
            }
            #[cfg(all(windows, target_arch = "x86_64"))]
            DiscoverPlugins {
                startup: true,
                paths_version,
            } if client == "gui"
                && self.trusted_desktop()
                && self.connection.is_some()
                && self.connection == self.desktop_connection =>
            {
                let version = paths_version
                    .ok_or_else(|| invalid("Startup discovery requires paths_version."))?;
                self.discovery
                    .check_folder_version(&self.settings, &version)?;
                self.settings
                    .check_plugin_startup()
                    .map_err(|e| ("conflict", e))?;
                return self
                    .discovery
                    .startup(&self.settings, self.startup_plugin_references());
            }
            DiscoverPlugins { startup: true, .. } => {
                return Err((
                    "forbidden",
                    "Only the verified Windows desktop can request startup discovery.".into(),
                ));
            }
            DiscoverPlugins { .. } | ScanPlugin { .. } => {
                if let DiscoverPlugins {
                    paths_version: Some(version),
                    ..
                } = &command
                {
                    if !self.trusted_desktop() {
                        return Err((
                            "forbidden",
                            "Only the verified desktop can check local plug-in folders.".into(),
                        ));
                    }
                    self.discovery
                        .check_folder_version(&self.settings, version)?;
                }
                use crate::plugins::Requester;
                let requester = if self.trusted_desktop() {
                    Requester::Desktop
                } else {
                    Requester::Client(client)
                };
                if let ScanPlugin { id, fingerprint } = command {
                    let connection = self
                        .connection
                        .ok_or(("denied", "A direct connection is required.".to_owned()))?;
                    return self.discovery.scan(
                        connection,
                        (id, fingerprint),
                        requester,
                        &self.settings,
                    );
                }
                return self.discovery.start(None, requester, &self.settings);
            }
            ListAudioDevices {} => return self.list_audio_devices(),
            AudioRecording(request) => return self.audio_recording(request),
            ConfigureAudio { settings } => return self.configure_audio(settings),
            SetAudioInput {
                armed,
                input,
                track,
                monitor,
                channels,
            } => {
                return self.set_audio_input(armed, input, track, monitor, channels, client);
            }
            GetSettings {} => return Ok(self.settings.describe()),
            GetKeymaps(query) => return self.get_keymaps(query, client == "mcp"),
            SetKeymap(write) => return self.set_keymap(write, client == "mcp"),
            ManageSession { .. }
            | BindSession { .. }
            | ListParticipants {}
            | SetParticipant { .. }
            | FollowSelection { .. } => {
                return Err((
                    "denied",
                    "Session management requires a direct connection.".into(),
                ));
            }
            MergeTransaction {
                revision,
                edits,
                base,
                preview,
            } => return self.merge_transaction(revision, edits, base.as_deref(), preview),
            ProposeTransaction {
                revision,
                edits,
                title,
            } => return self.propose_transaction(revision, edits, &title, &self.actor_id.clone()),
            ListProposals {} => {
                let mut result = self.list_proposals()?;
                if self.private_view() {
                    self.append_draft_proposals(&mut result);
                }
                return Ok(result);
            }
            ResolveProposal {
                revision,
                proposal_id,
                accept,
                version,
            } if self.private_view() && proposal_id.starts_with("draft-") => {
                return self.resolve_draft_proposal(revision, &proposal_id, accept, version);
            }
            ResolveProposal {
                revision,
                proposal_id,
                accept,
                version: _,
            } => return self.resolve_proposal(revision, &proposal_id, accept),
            ListChanges {} => return self.list_changes(),
            UndoChange {
                revision,
                transaction_id,
                actor,
            } => return self.undo_change(revision, transaction_id.as_deref(), actor.as_deref()),
            RealtimeStatus {} => return Ok(self.realtime_view()),
            SetRealtimeMode { mode } => {
                if mode == "sleeping" && self.participants.len() > 0 {
                    return Err((
                        "busy",
                        "Disconnect other project participants first.".into(),
                    ));
                }
                return self.set_realtime_mode(&mode);
            }
            CollectProject {
                revision,
                path,
                preview_id,
                media_mode,
            } => {
                return match media_mode {
                    None => self.collect_project(revision, &path, preview_id.as_deref()),
                    Some(mode) => {
                        self.collect_project_mode(revision, &path, preview_id.as_deref(), &mode)
                    }
                };
            }
            PackProject {
                revision,
                path,
                preview_id,
                media_mode,
            } => {
                return self.pack_project(
                    revision,
                    &path,
                    preview_id.as_deref(),
                    media_mode.as_deref().unwrap_or("copy"),
                );
            }
            DraftStatus {} => return self.draft_status(),
            SharedSnapshot {} => return self.shared_snapshot(),
            KeepDraft { revision } => return self.keep_draft(revision),
            DiscardDraft {
                revision,
                only_mine,
            } => return self.discard_draft(revision, only_mine),
            SubmitDraft { revision, title } => {
                self.require_private_view()?;
                return self.submit_draft(revision, &title);
            }
            ResolveWorkspaceRecovery {
                revision,
                id,
                action,
            } => return self.resolve_workspace_recovery(revision, &id, &action),
            SavePackage { revision, message } => {
                if let Some(label) = &message {
                    versions::label(label)?;
                }
                return if self.private_view() {
                    self.commit_draft(revision, message.as_deref())
                } else {
                    self.save_package_named(revision, message.as_deref())
                };
            }
            SyncWorkspace { revision, preview } => return self.sync_workspace(revision, preview),
            ListTransactions {} => return self.workspace_transactions(),
            ListCommits {} => return self.list_commits(),
            RevertTransaction {
                revision,
                transaction_id,
                preview,
                resolutions,
            } => return self.revert_step(revision, transaction_id, preview, resolutions),
            RevertCommit {
                revision,
                commit,
                preview,
                resolutions,
            } => return self.revert_version(revision, &commit, preview, resolutions),
            RestoreSnapshot {
                revision,
                commit,
                preview,
            } => return self.restore_version(revision, &commit, preview),
            SetSnapshotTag { name, commit } => return self.snapshot_tag(&name, &commit),
            UpdateDraftProposal {
                revision,
                proposal_id,
                version,
                title,
            } => return self.update_draft_proposal(revision, &proposal_id, version, &title),
            WithdrawDraftProposal {
                revision,
                proposal_id,
                version,
            } => return self.withdraw_draft_proposal(revision, &proposal_id, version),
            RelinkMediaLink {
                revision,
                path,
                source,
            } => {
                let mut value = self.relink_media_link(revision, &path, &source)?;
                if value["changed"] == true {
                    self.separation.clear();
                    self.package_dirty |= self.workspace.is_some();
                    if self.private_view() {
                        self.doc.revision += 1;
                        value["revision"] = json!(self.doc.revision);
                        self.note_private_edit();
                    }
                }
                self.refresh_links();
                return Ok(value);
            }
            ListBackups {} => return self.list_backups(),
            RecoverBackup { revision, id, path } => {
                return self.recover_backup(revision, &id, &path);
            }
            PersistProjectId { revision } => {
                self.arrange(revision, |p, s| Ok(identity::persist(p, s.to_owned())))?;
            }
            ListTemplates {} => return Ok(json!({"templates":self.template_ids()?})),
            SaveTemplate { revision, id } => self.save_template(revision, &id)?,
            NewFromTemplate { revision, id, path } => {
                let path = std::path::Path::new(path.trim());
                templates::check_destination(path)?;
                let destination = self.output_base().with_file_name(path);
                files::package_extension(&destination)?;
                self.instantiate_template(revision, &id, &destination)?;
                return Ok(
                    json!({"revision":self.doc.revision,"created":true,"project":destination}),
                );
            }
            SetSettings {
                settings_version,
                language,
                mut desktop,
                backups,
            } => {
                if language.is_none() && desktop.is_none() && backups.is_none() {
                    return Err(invalid("Specify language, desktop or backups"));
                }
                if let Some(version) = settings_version.as_deref() {
                    self.settings
                        .check_version(version)
                        .map_err(|e| ("conflict", e))?;
                }
                if let Some(desktop) = &mut desktop {
                    self.prepare_keymaps(desktop, settings_version.is_some(), client == "mcp")?;
                    if client == "mcp" {
                        self.check_controller_actions(desktop)?;
                    }
                }
                self.settings
                    .update(language, desktop, backups, None)
                    .map_err(|e| ("settings", e))?;
                return Ok(self.settings.describe());
            }
            Source {} => {
                return Ok(
                    json!({"revision":current,"source":self.doc.source,"error":self.doc.error}),
                );
            }
            Get {} | Sync { .. } => {
                let changed = !matches!(&command,Sync{since:Some(rev),..} if *rev==current);
                let mut result = self.settings.describe();
                result["build"] = velto_protocol::build_info();
                result["session_id"] = json!(self.managed_id());
                result["package"] = self.package_view();
                if self.private_view() {
                    result["draft"] = self.draft_status()?;
                }
                if let Sync {
                    view: Some(view),
                    cursor,
                    catalog,
                    ..
                } = command
                {
                    result["automation"] = self.automation.sync(
                        view,
                        cursor,
                        catalog,
                        current,
                        if client == "gui" {
                            self.connection
                        } else {
                            None
                        },
                    )?;
                }
                result["cursor"] = json!(self.automation.cursor);
                result["midi_ports"] = json!(self.midi_port_status());
                result["media_generation"] = json!(self.media.generation());
                result["media_relink_preview_id"] = json!(self.relink_preview_id());
                result["revision"] = json!(current);
                result["status"] = json!(self.state);
                result["backup_error"] = json!(self.backups.error);
                result["document"] = json!(changed.then_some(&self.doc));
                if changed && let Some(path) = &self.package_path {
                    result["document"]["file"] = json!(path);
                }
                return Ok(result);
            }
            Status {} => (),
            SourceLanguage {
                method,
                source,
                version,
                offset,
            } => {
                return source_language::request(method, source.as_deref(), version, offset);
            }
            Validate { source } => {
                let p = format::parse(&source).map_err(invalid)?;
                return Ok(json!({"valid":true,"tracks":p.tracks.len(),"bars":p.bars}));
            }
            Apply { revision, source } => {
                self.check(revision)?;
                self.save(source, Change::Edit)?;
            }
            Replace { revision, from, to } => {
                self.check(revision)?;
                let first = self.doc.source.find(&from);
                if from.is_empty() || first.is_none() || first != self.doc.source.rfind(&from) {
                    return Err(invalid(
                        "The search text must be nonempty and match exactly once.",
                    ));
                }
                self.save(self.doc.source.replacen(&from, &to, 1), Change::Edit)?;
            }
            Undo {
                revision,
                transaction_id,
            }
            | Redo {
                revision,
                transaction_id,
            } => {
                self.check(revision)?;
                let stack = if matches!(command, Redo { .. }) {
                    &self.redo
                } else {
                    &self.undo
                };
                if let Some(expected) = transaction_id
                    && stack.last().map(|s| s.id) != Some(expected)
                {
                    return Err((
                        "conflict",
                        "The workspace history target has changed.".into(),
                    ));
                }
                return self.restore_step(matches!(command, Redo { .. }));
            }
            SetTempo { revision, tempo } => {
                self.check(revision)?;
                if let Some(e) = &self.doc.error {
                    return Err(invalid(e));
                }
                let mut source = self.doc.source.clone();
                edit::property(&mut source, None, "tempo", &tempo.to_string());
                self.save(source, Change::Edit)?;
            }
            GetParameter { address, beat } => return self.get_parameter(&address, beat),
            edit @ EditParameterMacro { revision, .. } => {
                return self.parameter_macro_transaction(revision, edit, false);
            }
            edit @ EditPluginParameter { revision, .. } => {
                return self.plugin_transaction(revision, [edit], false);
            }
            SetParameter {
                revision,
                address,
                value,
                record_at,
            } => {
                if address.starts_with("macro:") {
                    return self.parameter_macro_transaction(
                        revision,
                        SetParameter {
                            revision,
                            address,
                            value,
                            record_at,
                        },
                        false,
                    );
                }
                if address.starts_with("plugin:") {
                    let edit = SetParameter {
                        revision,
                        address,
                        value,
                        record_at,
                    };
                    return self.plugin_transaction(revision, [edit], false);
                }
                self.arrange(revision, |p, s| {
                    edit::parameters::set(p, s, revision, address, value, record_at)
                })?
            }
            EditAutomation(e) => {
                self.arrange(e.revision, |p, s| edit::parameters::automation(p, s, e))?
            }
            EditCurves { revision, changes } => {
                self.arrange(revision, |p, s| edit::curves(p, s, changes))?
            }
            SampleCurve(query) => {
                return curves::sample(self.project()?, current, query).map_err(invalid);
            }
            PreviewCurveTransform { transform } => {
                return curve_io::transform(self.project()?, current, transform).map_err(invalid);
            }
            PreviewCurveImport(request) => {
                return curve_io::import(
                    self.project()?,
                    current,
                    &self.path,
                    *request,
                    self.resource_pool()?.curve_source_ids(),
                );
            }
            ExportCurve(request) => return self.export_curve(request),
            SetMidiChain {
                revision,
                track,
                processors,
            } => self.arrange(revision, |p, s| {
                edit::midi_chain::set(p, s, &track, &processors)
            })?,
            SetKeyMap {
                revision,
                track,
                instance,
                map,
            } => self.arrange(revision, |p, s| {
                edit::key_map(p, s, &track, instance.as_deref(), &map)
            })?,
            SetTrack {
                revision,
                track,
                mute,
                solo,
                gain,
                pan,
            } => self.arrange(revision, |p, s| {
                edit::parameters::mix(p, s, &track, mute, solo, gain, pan)
            })?,
            Select { track, clip } => {
                let t = self
                    .project()?
                    .tracks
                    .iter()
                    .find(|t| t.id == track)
                    .ok_or_else(|| invalid("Unknown track."))?;
                // Resolve a persistent UID to the track-local ID consumed by all clients.
                let clip = clip
                    .map(|id| {
                        t.clips
                            .iter()
                            .find(|c| c.id == id || c.uid == id)
                            .map(|c| c.id.clone())
                            .ok_or_else(|| invalid("Unknown clip."))
                    })
                    .transpose()?;
                self.state.track = Some(track);
                self.state.clip = clip;
            }
            Play {} => {
                let resuming = !self.state.playing;
                let project = self
                    .doc
                    .project
                    .as_ref()
                    .ok_or_else(|| invalid("Fix the source before using this project."))?;
                let audio = self.realtime.output(
                    &mut self.audio,
                    &mut *self.provider,
                    &mut self.state,
                    &mut self.pending_midi,
                    project,
                )?;
                self.state.audio_error = None;
                let was_paused = std::mem::take(&mut self.paused_timeline);
                let restart = audio.at_end(project, self.state.beat);
                if restart {
                    self.state.beat = 0.0;
                }
                self.state.playing = true;
                if resuming {
                    if restart || !was_paused || !audio.resume_timeline() {
                        if !restart && was_paused {
                            // The idle device may have been released after the last tail.
                            audio.resume_without_chase();
                        }
                        self.update_audio();
                    }
                    self.recording_transition(false);
                }
            }
            Pause {} => {
                if self.state.playing {
                    self.state.playing = false;
                    self.paused_timeline = true;
                    if let Some(audio) = &mut self.audio {
                        audio.pause_timeline();
                    }
                    self.recording_transition(false);
                }
            }
            Stop {} => {
                self.cut_sounds(None, true)?;
                self.state.playing = false;
                self.paused_timeline = false;
                self.state.beat = 0.0;
                self.update_audio();
                self.recording_transition(true);
            }
            StopSounds { track } => {
                self.cut_sounds(track.as_deref(), false)?;
            }
            Seek { beat } => {
                if !(0.0..=self.project()?.beats()).contains(&beat) {
                    return Err(invalid("Beat is outside the project."));
                }
                self.paused_timeline = false;
                self.state.beat = beat;
                self.update_audio();
                self.recording_transition(false);
            }
            Loop { enabled } => {
                let changed = self.state.looping != enabled;
                self.state.looping = enabled;
                self.update_audio();
                if changed {
                    self.recording_transition(false);
                }
            }
        }
        let mut result = json!({"revision":self.doc.revision,"status":self.state});
        if status_request {
            result["build"] = crate::model::build_info();
            result["engine_pid"] = json!(std::process::id());
        }
        Ok(result)
    }
}

#[cfg(test)]
#[path = "edit/tests.rs"]
mod edit_tests;

#[cfg(test)]
#[path = "identity/tests.rs"]
mod identity_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_reset_at_rest_rejects_stale_targets_and_keeps_history() {
        let doc: Document = serde_json::from_value(json!({
            "file":"", "revision":27, "source":"", "project":{
                "id":"demo", "id_persisted":true, "title":"Demo", "tempo":120,
                "meter":[4,4], "bars":1, "sections":[], "tracks":[]
            }
        }))
        .unwrap();
        let mut state = Status {
            can_undo: true,
            undo_id: Some(9),
            peaks: [0.4, 0.3],
            ..Default::default()
        };
        state.levels.reconcile(doc.project.as_ref().unwrap());
        state.levels.master.clipped_frames = 5;
        let before = json!(state);
        assert_eq!(
            reset_levels(&doc, &mut state, None, "stale", None)
                .unwrap_err()
                .0,
            "conflict"
        );
        assert_eq!(
            reset_levels(&doc, &mut state, None, "demo", Some("missing"))
                .unwrap_err()
                .0,
            "invalid"
        );
        assert_eq!(json!(state), before);
        reset_levels(&doc, &mut state, None, "demo", None).unwrap();
        let mut expected = before;
        expected["levels"]["master"]["clipped_frames"] = json!(0);
        assert_eq!(json!(state), expected);
        assert_eq!(doc.revision, 27);
    }

    #[test]
    fn get_and_unchanged_sync_identify_the_engine_build() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.velto");
        let source =
            "velto 1\ntitle \"Test\"\ntempo 108\nmeter 4/4\nbars 1\ntrack t \"T\"\nend\nfinish";
        std::fs::write(&path, source).unwrap();
        let mut session = Session::open(path, dir.path().join("settings.json"));
        let get = session.execute(Command::Get {}).unwrap();
        assert_eq!(get["build"], velto_protocol::build_info());
        let sync = session
            .execute(Command::Sync {
                since: Some(session.doc.revision),
                view: None,
                cursor: None,
                catalog: None,
            })
            .unwrap();
        assert_eq!(sync["build"], get["build"]);
        assert!(sync["document"].is_null());
    }

    #[test]
    fn play_restarts_at_rounded_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.velto");
        let source =
            "velto 1\ntitle \"Test\"\ntempo 108\nmeter 4/4\nbars 16\ntrack t \"T\"\nend\nfinish";
        std::fs::write(&path, source).unwrap();
        let mut session = Session::open(path, dir.path().join("settings.json"));
        let project = session.project().unwrap();
        let end = project.beats();
        let unit = project.seconds_per_beat();
        // The duration in frames is exact, rounded up, then rounded down.
        for rate in [44_100., 48_000., 96_000.] {
            let (audio, mut step) = Audio::without_device(rate);
            session.audio = Some(audio);
            let last = ((end * unit * rate).round() - 1.) / rate / unit;
            session.dispatch(Command::Seek { beat: last });
            session.dispatch(Command::Play {});
            session.refresh();
            assert_eq!(session.state.beat, last, "{rate} Hz");
            assert!(session.state.playing);

            let restart = |session: &mut Session| {
                session.refresh();
                assert!(!session.state.playing);
                session.dispatch(Command::Play {});
                session.refresh();
                assert_eq!(session.state.beat, 0., "{rate} Hz");
                assert!(session.state.playing);
            };
            step();
            restart(&mut session);
            session.dispatch(Command::Seek { beat: end });
            restart(&mut session);
        }
    }

    #[test]
    fn bundled_project() {
        let p = crate::format::parse(crate::package::sketch_source()).unwrap();
        assert_eq!((p.tracks.len(), p.bars), (5, 16));
    }
}
