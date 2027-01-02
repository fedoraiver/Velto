//! The control thread publishes one change after installation, with a stable
//! cause across a worker's lifetime. Readers only pull from bounded history.
mod diff;
#[cfg(test)]
mod tests;
mod views;

use super::*;
use std::time::Duration;

pub(super) const HISTORY: usize = 512;
const MAX_SUBSCRIPTIONS: usize = 128;

#[derive(Clone)]
pub(super) struct Cause {
    pub id: u64,
    pub source: &'static str,
    // The selection context can be absent or followed. Only the desktop
    // grant captured at dispatch can authorize deferred work.
    pub draft_epoch: u64,
    pub context_connection: Option<u64>,
    // Retain the requested capability even if every device was bypassed.
    freeze_plugin_request: bool,
    origin: String,
    operation: &'static str,
    private: bool,
}

impl Cause {
    fn freeze_submission(&self, request_plugin_hosts: bool) -> Outcome<Self> {
        if request_plugin_hosts
            && (self.operation != "freeze_track" || !matches!(self.source, "gui" | "cli"))
        {
            return Err((
                "denied",
                "Request plugin freeze approval directly from the local GUI or CLI.".into(),
            ));
        }
        Ok(Self {
            freeze_plugin_request: request_plugin_hosts,
            ..self.clone()
        })
    }

    pub(super) fn check_epoch(&self, current: Option<u64>) -> Outcome<()> {
        if current != Some(self.draft_epoch) {
            return Err(denied());
        }
        Ok(())
    }

    fn check_command(
        &self,
        current: Option<u64>,
        authorize: impl FnOnce() -> Outcome<()>,
    ) -> Outcome<()> {
        self.check_epoch(current)?;
        if self.draft_epoch != 0 {
            authorize()?;
        }
        Ok(())
    }
}

pub(super) struct Record {
    seq: u64,
    private: bool,
    value: Value,
}

pub(super) struct Subscription {
    topics: Option<Vec<String>>,
    exclude: Option<String>,
    interval: Duration,
    last: Option<Instant>,
    cursor: u64,
    mcp: bool,
}

fn validate(topics: Option<&[String]>, exclude: Option<&str>) -> Outcome<()> {
    if topics.is_some_and(|t| {
        t.is_empty() || t.len() > TOPICS.len() || t.iter().any(|s| !TOPICS.contains(&s.as_str()))
    }) {
        return Err(invalid("Expected a nonempty list of known event topics"));
    }
    if exclude.is_some_and(|s| s.is_empty() || s.len() > 96) {
        return Err(invalid("Invalid event origin"));
    }
    Ok(())
}

impl Runtime {
    // A new cause publishes its first record synchronously before any other
    // request can run. Subsequent records can arrive much later and interleave.
    fn cause(&self, source: &'static str, operation: &'static str) -> Cause {
        Cause {
            id: self.cursor + 1,
            source,
            draft_epoch: 0,
            context_connection: None,
            freeze_plugin_request: false,
            origin: source.into(),
            operation,
            private: false,
        }
    }

    pub(super) fn action_cause(&self, source: &str, info: &Value) -> Outcome<Cause> {
        let source = match source {
            "cli" => "cli",
            "gui" => "gui",
            "mcp" => "mcp",
            "client" => "client",
            "node" => "node",
            _ => return Err(invalid("Unknown action origin")),
        };
        Ok(Cause {
            origin: info["id"].as_str().unwrap().into(),
            private: info["expose_to_mcp"] != true,
            ..self.cause(source, "execute_action")
        })
    }

    pub(super) fn action_event(
        &mut self,
        cause: &Cause,
        state: &str,
        revision: u64,
        job: Option<u64>,
    ) {
        self.record(
            cause,
            "action",
            json!({"id":cause.origin,"state":state,"revision":revision,"job":job}),
        );
    }

    pub(super) fn emit(&mut self, topic: &'static str, source: &'static str, data: Value) {
        self.record(&self.cause(source, topic), topic, data);
    }

    pub(super) fn record(&mut self, cause: &Cause, topic: &'static str, data: Value) {
        self.cursor += 1;
        if self.events.len() >= HISTORY {
            self.events.pop_front();
        }
        self.events.push_back(Record {
            seq: self.cursor, private: cause.private,
            value: json!({"seq":self.cursor,"change_id":cause.id,"topic":topic,
                "source":cause.source,"origin":cause.origin,"operation":cause.operation,"data":data}),
        });
    }

    pub(in crate::session) fn subscribe(
        &mut self,
        topics: Option<Vec<String>>,
        exclude: Option<String>,
        ms: Option<u64>,
        mcp: bool,
    ) -> Outcome<Value> {
        validate(topics.as_deref(), exclude.as_deref())?;
        if self.subscriptions.len() >= MAX_SUBSCRIPTIONS {
            return Err(invalid("Subscription limit reached"));
        }
        self.next += 1;
        self.subscriptions.insert(
            self.next,
            Subscription {
                topics,
                exclude,
                interval: Duration::from_millis(ms.unwrap_or(0).min(60000)),
                last: None,
                cursor: self.cursor,
                mcp,
            },
        );
        Ok(json!({"subscription":self.next,"cursor":self.cursor}))
    }

    pub(in crate::session) fn unsubscribe(&mut self, id: u64, mcp: bool) -> Outcome<Value> {
        if !self.subscriptions.get(&id).is_some_and(|s| s.mcp == mcp) {
            return Err(invalid("Unknown subscription"));
        }
        self.subscriptions.remove(&id);
        Ok(json!({"released":id}))
    }

    pub(in crate::session) fn changes(
        &mut self,
        since: Option<u64>,
        topics: Option<Vec<String>>,
        sub: Option<u64>,
        limit: Option<usize>,
        mcp: bool,
    ) -> Outcome<Value> {
        validate(topics.as_deref(), None)?;
        let limit = limit.unwrap_or(100);
        if !(1..=500).contains(&limit) {
            return Err(invalid("Limit must be 1 to 500"));
        }
        let subscription = sub
            .map(|id| {
                self.subscriptions
                    .get_mut(&id)
                    .filter(|s| s.mcp == mcp)
                    .ok_or_else(|| invalid("Unknown subscription"))
            })
            .transpose()?;
        let mut filter = Filter {
            topics: topics.as_deref(),
            mcp,
            ..Default::default()
        };
        if let Some(s) = subscription {
            if since.is_some() {
                return Err(invalid("Use either a subscription or a cursor"));
            }
            filter.subscribed = s.topics.as_deref();
            filter.exclude = s.exclude.as_deref();
            let limited = s.last.is_some_and(|at| at.elapsed() < s.interval);
            let (page, cursor) = page(&self.events, self.cursor, s.cursor, limit, limited, filter)?;
            if !limited {
                s.last = Some(Instant::now());
                s.cursor = cursor;
            }
            Ok(page)
        } else {
            Ok(page(
                &self.events,
                self.cursor,
                since.unwrap_or_default(),
                limit,
                false,
                filter,
            )?
            .0)
        }
    }
}

#[derive(Default)]
struct Filter<'a> {
    topics: Option<&'a [String]>,
    subscribed: Option<&'a [String]>,
    exclude: Option<&'a str>,
    mcp: bool,
    script: Option<&'a Value>,
}

impl Filter<'_> {
    fn project(&self, record: &Record) -> Option<Value> {
        let event = &record.value;
        let origin = event["origin"].as_str()?;
        let topic = event["topic"].as_str()?;
        let private = record.private && (self.mcp || self.script.is_some());
        // Filter on the public label so a caller cannot probe private Action
        // IDs by comparing the results of different exclusion filters.
        let visible_origin = if private { "private" } else { origin };
        if [self.topics, self.subscribed]
            .into_iter()
            .flatten()
            .any(|t| !t.iter().any(|s| s == topic))
            || self.exclude == Some(visible_origin)
            || self.script.is_some_and(|info| info["id"] == origin)
        {
            return None;
        }
        if private && matches!(topic, "action" | "ui") {
            return None;
        }
        let mut value = event.clone();
        if private {
            value["origin"] = json!(visible_origin);
        }
        // UI arguments go only to the desktop through sync. No page contains
        // worker source, invocation arguments, logs, errors or return values.
        let data = value["data"].as_object_mut().unwrap();
        data.remove("arguments");
        if let Some(info) = self.script {
            let permission = match topic {
                "track" | "clip" | "note" | "media" => "project.read",
                "selection" => "selection.read",
                "focus" | "ui" => "ui.read",
                "transport" => "transport.read",
                _ => return Some(value),
            };
            if !has(info, permission) {
                data.retain(|key, _| key == "revision");
            } else if !has(info, "ui.read") {
                data.remove("window");
            }
        }
        Some(value)
    }
}

/// Bound the extension snapshot with the same permission filter as script reads.
pub(super) fn extension_page(runtime: &Runtime, info: &Value) -> Outcome<Value> {
    let limit = scripts::events::MAX_PAGE;
    let since = runtime.cursor.saturating_sub(limit as u64);
    let filter = Filter {
        script: Some(info),
        ..Default::default()
    };
    page(&runtime.events, runtime.cursor, since, limit, false, filter).map(|p| p.0)
}

fn page(
    events: &VecDeque<Record>,
    latest: u64,
    since: u64,
    limit: usize,
    limited: bool,
    filter: Filter<'_>,
) -> Outcome<(Value, u64)> {
    if since > latest {
        return Err(invalid(
            "Event cursor is ahead of this session. Read a fresh snapshot.",
        ));
    }
    let oldest = events.front().map_or(latest + 1, |e| e.seq);
    let mut items = Vec::new();
    let mut cursor = since;
    if !limited {
        for record in events.iter().filter(|e| e.seq > since) {
            cursor = record.seq;
            if let Some(value) = filter.project(record) {
                items.push(value);
                if items.len() == limit {
                    break;
                }
            }
        }
    }
    Ok((
        json!({"events":items,"cursor":cursor,"oldest":oldest,"latest":latest,
        "truncated":since+1<oldest,"rate_limited":limited}),
        cursor,
    ))
}

pub(super) fn serve(
    session: &mut Session,
    info: &Value,
    revision: &Value,
    request: scripts::events::Request,
) {
    use super::super::curve_io;
    use scripts::events::ReadQuery;
    let read = || -> Outcome<Value> {
        let doc = &session.doc;
        let events = &session.automation.events;
        let latest = session.automation.cursor;
        let q = match request.query {
            ReadQuery::Events(q) => q,
            ReadQuery::Keymaps(q) => {
                if !has(info, "ui.read") {
                    return Err(denied());
                }
                return session.get_keymaps(q, false);
            }
            ReadQuery::MediaTransients(_) if !can_read_transients(info) => return Err(denied()),
            method => {
                if !has(info, "project.read") {
                    return Err(denied());
                }
                if revision.as_u64() != Some(doc.revision) {
                    return Err(super::super::conflict());
                }
                let p = doc
                    .project
                    .as_ref()
                    .ok_or_else(|| invalid("No valid project."))?;
                return match method {
                    ReadQuery::Time(q) => super::super::time_map::convert(p, doc.revision, q),
                    ReadQuery::MediaTransients(q) => return session.read_media_transients(q),
                    ReadQuery::MediaPeaks(q) => {
                        if !has(info, "media.read") || !has(info, "files.read") {
                            return Err(denied());
                        }
                        return session.read_media_peaks(q);
                    }
                    ReadQuery::Curve(q) => super::super::curves::sample(p, doc.revision, q),
                    ReadQuery::Parameter(q) => {
                        if q.address.starts_with("plugin:") && !has(info, "plugins.read") {
                            return Err(denied());
                        }
                        if q.address.starts_with("plugin:") && !has(info, "windows.control") {
                            session.check_script_parameter(&q.address)?;
                        }
                        return session.get_parameter(&q.address, q.beat);
                    }
                    ReadQuery::Resources(q) => {
                        return session.resource_page(
                            q.filter,
                            q.offset,
                            q.limit,
                            has(info, "plugins.read"),
                        );
                    }
                    ReadQuery::Transform(q) => curve_io::transform(p, doc.revision, q),
                    ReadQuery::Import(q) => {
                        if matches!(q.input, crate::model::curve_io::Input::File { .. })
                            && !has(info, "files.read")
                        {
                            return Err(denied());
                        }
                        return curve_io::import(
                            p,
                            doc.revision,
                            &session.path,
                            *q,
                            session.resource_pool()?.curve_source_ids(),
                        );
                    }
                    ReadQuery::Export(q) => {
                        if q.path.is_some() {
                            return Err(denied());
                        }
                        curve_io::export_text(p, doc.revision, &q)
                    }
                    ReadQuery::Events(_) | ReadQuery::Keymaps(_) => unreachable!(),
                }
                .map_err(invalid);
            }
        };
        if !has(info, "events.read") {
            return Err(denied());
        }
        if !(1..=scripts::events::MAX_PAGE).contains(&q.limit) {
            return Err(invalid("Script event limit must be 1 to 32"));
        }
        validate(q.topics.as_deref(), q.exclude_origin.as_deref())?;
        let filter = Filter {
            topics: q.topics.as_deref(),
            exclude: q.exclude_origin.as_deref(),
            script: Some(info),
            ..Default::default()
        };
        Ok(page(events, latest, q.since, q.limit, false, filter)?.0)
    };
    let reply = match read() {
        Ok(value) => json!({"jsonrpc":"2.0","id":2,"result":value}),
        Err((_, msg)) => json!({"jsonrpc":"2.0","id":2,"error":{"code":-32602,"message":msg}}),
    };
    let _ = request.reply.try_send(reply);
}

fn export_metadata(
    mut data: Value,
    realtime: bool,
    input: Option<&str>,
    loudness: Option<crate::model::loudness::ExportLoudness>,
) -> Value {
    if let Some(settings) = loudness {
        data["loudness"] = json!(settings);
    }
    if realtime {
        data["realtime"] = json!(true);
        data["realtime_input"] = json!(input);
    }
    data
}

impl Session {
    pub(in crate::session) fn run_command(
        &mut self,
        cmd: Command,
        source: &'static str,
    ) -> Outcome<Value> {
        use Command::*;
        let op = match &cmd {
            EditTrack(_) => "edit_track",
            EditTrackVersion(_) => "edit_track_version",
            EditMixSnapshot(_) => "edit_mix_snapshot",
            EditParameterMacro { .. } => "edit_parameter_macro",
            EditModulation { .. } => "edit_modulation",
            EditVca(_) => "edit_vca",
            EditNetwork { .. } => "edit_network",
            EditRouting(_) => "edit_routing",
            SetInstrumentParts { .. } => "set_instrument_parts",
            EditPluginDevice(_) => "edit_plugin_device",
            ApplyChainPreset(_) => "apply_chain_preset",
            EditNote(_) => "edit_note",
            EditClip(_) => "edit_clip",
            EditMedia(_) => "edit_media",
            ApplyMediaRelink { .. } => "apply_media_relink",
            SetTrack { .. } => "set_track",
            SetKeyMap { .. } => "set_key_map",
            SetMidiChain { .. } => "set_midi_chain",
            SetParameter { .. } => "set_parameter",
            EditPluginParameter { .. } => "edit_plugin_parameter",
            EditAutomation(_) => "edit_automation",
            EditCurves { .. } => "edit_curves",
            SetTempo { .. } => "set_tempo",
            EditTimeMap { .. } => "edit_time_map",
            PersistProjectId { .. } => "persist_project_id",
            ReuseResource { .. } => "reuse_resource",
            ProtectResource { .. } => "protect_resource",
            PurgeUnusedData { .. } => "purge_unused_data",
            MergeTransaction { .. } => "merge_transaction",
            ResolveProposal { .. } => "resolve_proposal",
            UndoChange { .. } => "undo_change",
            Transaction { .. } => "transaction",
            MidiRecording(_) => "midi_recording",
            RetrospectiveMidi(request)
                if matches!(
                    request.action,
                    crate::model::retrospective::Action::Recover
                        | crate::model::retrospective::Action::Prepend
                ) =>
            {
                "retrospective_midi"
            }
            AudioRecording(_) => "audio_recording",
            Apply { .. } => "apply",
            Replace { .. } => "replace",
            Undo { .. } => "undo",
            Redo { .. } => "redo",
            ImportMidi { .. } => "import_midi",
            ImportMusicXml { .. } => "import_music_xml",
            ImportMidiControls { .. } => "import_midi_controls",
            NewFromTemplate { .. } => "new_from_template",
            Select { .. } => "select",
            Play {} => "play",
            Pause {} => "pause",
            Stop {} => "stop",
            StopSounds { .. } => "stop_sounds",
            Loop { .. } => "loop",
            Seek { .. } => "seek",
            SetTransport { .. } => "set_transport",
            ResetLevels { .. } => "reset_levels",
            ExportWav { .. } => "export_wav",
            QueueExports(_) => "queue_exports",
            Separation(crate::model::separation::Request::Import { .. }) => "separation",
            Consolidate { .. } => "consolidate",
            FreezeTrack { .. } => "freeze_track",
            ThawTrack { .. } => "thaw_track",
            RetryExport { .. } => "retry_export",
            ExportMidi { .. } => "export_midi",
            ExportMusicXml { .. } => "export_music_xml",
            ExportScorePrint { .. } => "export_score_print",
            SetSettings { .. } => "set_settings",
            SetKeymap(_) => "set_keymap",
            ConfigureAudio { .. } => "configure_audio",
            _ => return self.execute_from(cmd, source),
        };
        let cause = Cause {
            context_connection: self.contexts.connection(),
            draft_epoch: if matches!(cmd, Consolidate { .. } | FreezeTrack { .. }) {
                self.draft_epoch().ok_or_else(denied)?
            } else {
                0
            },
            ..self.automation.cause(source, op)
        };
        self.command_events(cmd, &cause)
    }

    pub(super) fn command_events(&mut self, cmd: Command, cause: &Cause) -> Outcome<Value> {
        use Command::*;
        if matches!(cmd, Separation(_)) && cause.operation == "execute_action" {
            return Err(denied());
        }
        let submission = if let FreezeTrack {
            request_plugin_hosts,
            ..
        } = &cmd
        {
            Some(cause.freeze_submission(*request_plugin_hosts)?)
        } else {
            None
        };
        // Resolve permissions on the leaf, including transactions produced by
        // actions. Never refresh a script's epoch when it queues an export.
        if cause.operation == "execute_action"
            || matches!(cmd, Consolidate { .. } | FreezeTrack { .. })
        {
            cause.check_command(self.draft_epoch(), || {
                self.check_participant(self.desktop_connection.ok_or_else(denied)?, &cmd)
            })?;
        }
        self.export.check_realtime_origin(
            &cmd,
            cause.source,
            cause.operation == "execute_action",
        )?;
        // A script launched from the desktop still carries its caller's origin.
        if cause.operation == "execute_action"
            && matches!(
                &cmd,
                ListPluginTrust {}
                    | RevokePluginTrust { .. }
                    | ControlPluginHost { .. }
                    | ControlPluginEditor { .. }
                    | EditAraClip { .. }
            )
        {
            return Err(("denied", "Request native plug-in access directly.".into()));
        }
        if cause.operation == "execute_action"
            && (matches!(&cmd,QueueExports(b) if b.request_plugin_hosts)
                || matches!(&cmd,RetryExport{job,..} if self.export.needs_hosts(*job)))
        {
            return Err((
                "denied",
                "Request plugin export approval directly from the local GUI or CLI.".into(),
            ));
        }
        let before = self.before_change();
        let synchronous_export = matches!(
            cmd,
            ExportMidi { .. } | ExportMusicXml { .. } | ExportScorePrint { .. }
        );
        let export = match &cmd {
            ExportWav { .. } => Some(json!({"format":"wav", "bit_depth":16})),
            Consolidate { .. } | FreezeTrack { .. } => {
                Some(json!({"format":"wav", "bit_depth":32}))
            }
            QueueExports(batch) => Some(export_metadata(
                json!({"format":batch.format, "bit_depth":batch.bit_depth}),
                batch.realtime,
                batch.realtime_input.as_deref(),
                batch.loudness,
            )),
            RetryExport { job, .. } => Some(
                self.state
                    .exports
                    .iter()
                    .find(|j| j.id == *job)
                    .map_or_else(
                        || json!({}),
                        |j| {
                            export_metadata(
                                json!({"format":j.format, "bit_depth":j.bit_depth}),
                                j.realtime,
                                j.realtime_input.as_deref(),
                                j.loudness,
                            )
                        },
                    ),
            ),
            ExportMidi { .. } => Some(json!({"format":"midi"})),
            ExportMusicXml { .. } => Some(json!({"format":"musicxml"})),
            ExportScorePrint { .. } => Some(json!({"format":"html"})),
            _ => None,
        };
        let settings = matches!(
            cmd,
            SetSettings { .. } | SetKeymap(_) | ConfigureAudio { .. }
        );
        let transport = matches!(
            cmd,
            Play {}
                | Stop {}
                | StopSounds { .. }
                | Pause {}
                | Loop { .. }
                | SetTransport { .. }
                | ResetLevels { .. }
                | Seek { .. }
        );
        let select = matches!(cmd, Select { .. });
        let is_export = export.is_some();
        if is_export && !synchronous_export {
            self.automation.submitting = Some(submission.unwrap_or_else(|| cause.clone()));
        }
        let result = self.execute_from(cmd, cause.source);
        self.automation.submitting = None;
        let revision = self.doc.revision;
        if let Some(mut data) = export
            && (result.is_err() || synchronous_export)
        {
            let state = if result.is_err() {
                "failed"
            } else {
                "completed"
            };
            data["revision"] = json!(revision);
            data["state"] = json!(state);
            self.automation.record(cause, "export", data);
        }
        let mut value = result?;
        if select {
            self.stop_following_on_select();
        }
        if before.0 != revision || is_export {
            value["change_id"] = json!(cause.id);
        }
        self.publish(cause, before);
        if transport {
            self.automation.record(
                cause,
                "transport",
                json!({"revision":revision,
                "beat":self.state.beat,"playing":self.state.playing,"looping":self.state.looping}),
            );
        }
        if settings {
            self.automation
                .record(cause, "settings", json!({"revision":revision}));
        }
        Ok(value)
    }

    fn before_change(&self) -> (u64, Option<String>, Option<String>) {
        (
            self.doc.revision,
            self.state.track.clone(),
            self.state.clip.clone(),
        )
    }

    pub(in crate::session) fn check_export_authority(
        &self,
        job: &crate::model::ExportJob,
    ) -> Outcome<()> {
        self.automation
            .check_replacement(job, self.draft_epoch(), |cmd| {
                self.check_participant(self.desktop_connection.ok_or_else(denied)?, cmd)
            })
    }

    pub(in crate::session) fn commit_export_edits(
        &mut self,
        id: u64,
        revision: u64,
        edits: Vec<Value>,
        freeze: Option<crate::session::transaction::Publication<'_>>,
    ) -> Outcome<String> {
        let cause = self
            .automation
            .exports
            .get(&id)
            .cloned()
            .ok_or_else(|| invalid("Missing export submission."))?;
        self.with_deferred_client_context(cause.context_connection, |session| {
            let before = session.before_change();
            session.transaction_with_publication(revision, edits, false, freeze)?;
            session.publish(&cause, before);
            Ok(session
                .state
                .clip
                .clone()
                .expect("Consolidation selected a clip"))
        })
    }

    pub(in crate::session) fn external_change(&mut self, update: Result<String, String>) {
        let before = self.before_change();
        self.external(update);
        self.publish(&self.automation.cause("external", "reload"), before);
    }

    pub(in crate::session) fn save_plugin_change(
        &mut self,
        source: String,
        change: crate::session::Change,
    ) -> Outcome<()> {
        let before = self.before_change();
        self.save(source, change)?;
        self.publish(&self.automation.cause("engine", "plugin_state"), before);
        Ok(())
    }

    fn publish(
        &mut self,
        cause: &Cause,
        (previous, track, clip): (u64, Option<String>, Option<String>),
    ) {
        let revision = self.doc.revision;
        if previous != revision {
            let state = if self.read_error.is_some() {
                "unreadable"
            } else if self.doc.error.is_some() {
                "invalid"
            } else {
                "valid"
            };
            self.automation
                .record(cause, "project", json!({"revision":revision,"state":state}));
            if self.doc.error.is_none() {
                for (topic, mut data) in std::mem::take(&mut self.automation.delta) {
                    data["revision"] = revision.into();
                    self.automation.record(cause, topic, data);
                }
            }
        }
        if self.contexts.connection().is_none()
            && (track != self.state.track || clip != self.state.clip)
        {
            self.automation.record(
                cause,
                "selection",
                json!({"revision":revision,
                "track":self.state.track,"clip":self.state.clip}),
            );
        }
    }
}

impl Runtime {
    fn check_replacement(
        &self,
        job: &crate::model::ExportJob,
        current: Option<u64>,
        authorize: impl FnOnce(&Command) -> Outcome<()>,
    ) -> Outcome<()> {
        let cause = self.exports.get(&job.id).ok_or_else(denied)?;
        cause.check_command(current, || {
            // The outer operation may have been execute_action. Recover the
            // actual command from the frozen job, never from its origin label.
            let selection = job.consolidation.as_ref().ok_or_else(denied)?;
            let command = if let Some(track) = &selection.freeze_track {
                Command::FreezeTrack {
                    revision: job.revision,
                    track: track.clone(),
                    sample_rate: Some(job.sample_rate),
                    request_plugin_hosts: cause.freeze_plugin_request,
                }
            } else {
                Command::Consolidate {
                    revision: job.revision,
                    clips: selection.clips.clone(),
                    start: job.start,
                    end: job.end,
                    path: job.path.clone(),
                    sample_rate: Some(job.sample_rate),
                }
            };
            authorize(&command)
        })
    }

    pub(in crate::session) fn export_event(&mut self, job: &crate::model::ExportJob) {
        // Keep the request's origin until this attempt reaches a terminal state.
        // Filenames, project paths and error details stay out of the event stream.
        let cause = if job.state.finished() {
            let Some(cause) = self.exports.remove(&job.id) else {
                return;
            };
            cause
        } else {
            let cause = self
                .submitting
                .clone()
                .unwrap_or_else(|| self.cause("engine", "queue_exports"));
            self.exports.insert(job.id, cause.clone());
            cause
        };
        self.record(
            &cause,
            "export",
            export_metadata(json!({
                "revision":job.revision, "format":job.format, "bit_depth":job.bit_depth, "id":job.id,
                "attempt":job.attempt, "state":job.state
            }), job.realtime, job.realtime_input.as_deref(), job.loudness),
        );
    }
}
