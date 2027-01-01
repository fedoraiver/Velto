//! Each connection syncs its view before discovering the desktop catalog.
//! No file handles, optimistic mutations or command replay in the view.
use crate::notifications::Origin;
use crate::plugin_launch::events::Watch;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, Weak,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use velto_protocol::{
    Client, Document, Status,
    media::{PeakPage, TransientPage},
    midi_ports::MidiPorts,
};

pub(crate) const DRAFT_CHANGED: &str =
    "The project or your draft changed. Review it before closing.";

pub(crate) struct CommandTicket {
    pub placement: Option<u64>,
    pub preview: Option<u64>,
}

pub enum Event {
    Preferences {
        tools: Option<Vec<Value>>,
        build: Value,
        zh: bool,
        desktop: Value,
        settings_version: String,
        backups: velto_protocol::BackupSettings,
        backup_error: Option<String>,
        recent: Vec<String>,
        file: String,
        error: Option<String>,
    },
    Automation(Value),
    EditorHistory(Value),
    MidiPorts(MidiPorts),
    RetrospectiveMidi(Option<velto_protocol::retrospective::Status>),
    MidiPortReply(Value),
    MidiRead(Instant, Value),
    ProjectSession(Option<String>, Value),
    Snapshot(Instant, Option<Box<Document>>, Box<Status>, Option<u64>),
    Response(String, Value, Option<Origin>, Option<CommandTicket>),
    DraftClose(u64, Value),
    CurveTransfer(Instant, Value),
    MediaPreview(u64, Value),
    MediaRelink(u64, String, Value),
    MediaRelinkSync(Option<String>),
    Separation(u64, Value),
    MediaQuery(Value),
    Wrapper(u64, Value),
    MediaPeaks(Instant, Option<PeakPage>),
    MediaTransients(u64, Option<TransientPage>),
    Resources(u64, Value),
    SourceLanguage(u64, Value),
    PluginParameters(Instant, Value),
    PluginStatus(Option<u64>, String, Value),
    PluginEditorEvents(Value),
    DeskSaved(Value),
    Offline(String),
}

// Keep local routing out of the wire protocol. The Actions editor can issue
// the same operation while the Resource Manager is waiting for a reply.
enum Destination {
    Command {
        origin: Option<Origin>,
        ticket: Option<CommandTicket>,
    },
    DraftClose {
        ticket: u64,
        path: String,
        dirty: bool,
    },
    Desktop,
    MediaPreview(u64),
    MediaRelink(u64),
    Separation(u64),
    MediaQuery,
    Wrapper(u64),
    Placement(Arc<Placement>),
    MediaPeaks(Instant),
    MediaTransients(u64),
    Resources(u64),
    SourceLanguage(u64),
    PluginParameters(Instant),
    PluginStatus(Option<u64>),
    MidiRead(Instant),
    MidiPort,
    CurveTransfer(Instant),
}

// The bounded request channel owns the only strong reference while queued.
// Discarding requests on disconnect also discards their replaceable packets.
type Placement = Mutex<Option<(u64, Value)>>;
const PLACEMENT_BURST: usize = 4;

pub struct Remote {
    pub port: u16,
    views: Arc<Mutex<Value>>,
    placements: Mutex<BTreeMap<String, Weak<Placement>>>,
    tx: SyncSender<(Value, Destination)>,
    rx: Mutex<Receiver<Event>>,
}

impl Remote {
    #[cfg(test)]
    pub fn start(port: u16) -> Self {
        Self::start_with_desktop(port, false, None)
    }
    pub fn start_with_desktop(port: u16, private: bool, ctx: Option<egui::Context>) -> Self {
        let (tx, requests) = mpsc::sync_channel(16);
        let (events, rx) = mpsc::sync_channel(16);
        let views = Arc::new(Mutex::new(json!({"window":"main"})));
        let shared = views.clone();
        thread::spawn(move || {
            let mut cleanup = crate::preferences::SettingsCleanup::default();
            while let Err(e) = connected(
                port,
                private,
                &requests,
                &events,
                &shared,
                &mut cleanup,
                ctx.as_ref(),
            ) {
                if events.send(Event::Offline(e)).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(750));
                // A lost connection can leave a request in an unknown state. Never replay it.
                while requests.try_recv().is_ok() {}
            }
        });
        Self {
            port,
            views,
            placements: Mutex::default(),
            tx,
            rx: Mutex::new(rx),
        }
    }
    pub fn publish(&self, views: &[Value]) {
        if !views.is_empty()
            && let Ok(mut v) = self.views.try_lock()
        {
            *v = json!({"windows":views});
        }
    }
    pub fn send(&self, request: Value) -> Result<(), String> {
        self.send_from(request, None, None)
    }
    pub fn send_from(
        &self,
        request: Value,
        origin: Option<Origin>,
        ticket: Option<CommandTicket>,
    ) -> Result<(), String> {
        self.tx
            .try_send((request, Destination::Command { origin, ticket }))
            .map_err(|_| "Request queue unavailable".to_string())
    }
    pub fn resources(&self, ticket: u64, request: Value) -> Result<(), String> {
        self.tx
            .try_send((request, Destination::Resources(ticket)))
            .map_err(|_| "Request queue unavailable".to_string())
    }
    pub fn draft_close(
        &self,
        ticket: u64,
        path: &str,
        dirty: bool,
        request: Value,
    ) -> Result<(), String> {
        let destination = Destination::DraftClose {
            ticket,
            path: path.to_owned(),
            dirty,
        };
        self.tx
            .try_send((request, destination))
            .map_err(|_| "Request queue unavailable".to_owned())
    }
    pub fn source_language(&self, version: u64, request: Value) -> Result<(), String> {
        self.tx
            .try_send((request, Destination::SourceLanguage(version)))
            .map_err(|_| "Request queue unavailable".to_owned())
    }
    pub fn plugin_parameters(&self, ticket: Instant, request: Value) -> Result<(), String> {
        self.tx
            .try_send((request, Destination::PluginParameters(ticket)))
            .map_err(|_| "Request queue unavailable".to_string())
    }
    pub fn plugin_status(&self, request: Value, ticket: Option<u64>) -> Result<(), String> {
        self.tx
            .try_send((request, Destination::PluginStatus(ticket)))
            .map_err(|_| "Request queue unavailable".to_string())
    }
    pub fn curve_request(&self, request: Value, ticket: Instant) -> Result<(), String> {
        self.tx
            .try_send((request, Destination::CurveTransfer(ticket)))
            .map_err(|_| "Request queue unavailable".to_string())
    }
    pub fn media_relink(&self, ticket: u64, request: Value) -> Result<(), String> {
        self.tx
            .try_send((request, Destination::MediaRelink(ticket)))
            .map_err(|e| e.to_string())
    }

    pub fn separation(&self, ticket: u64, request: Value) -> Result<(), String> {
        self.tx
            .try_send((request, Destination::Separation(ticket)))
            .map_err(|_| "Request queue unavailable".to_owned())
    }
    pub fn media_preview(&self, ticket: u64, request: Value) -> Result<(), String> {
        self.tx
            .try_send((request, Destination::MediaPreview(ticket)))
            .map_err(|_| "Request queue unavailable".to_string())
    }
    pub fn media_query(&self, request: Value) -> Result<(), String> {
        self.tx
            .try_send((request, Destination::MediaQuery))
            .map_err(|_| "Request queue unavailable".to_string())
    }
    pub fn wrapper(&self, ticket: u64, request: Value) -> Result<(), String> {
        if request["op"] == "place_plugin_editor"
            && let Some(instance) = request["instance"].as_str()
        {
            let mut placements = self
                .placements
                .try_lock()
                .map_err(|_| "Request queue unavailable".to_string())?;
            if let Some(slot) = placements.get(instance).and_then(Weak::upgrade)
                && let Ok(mut pending) = slot.try_lock()
                && let Some((previous, packet)) = pending.as_mut()
            {
                if ticket <= *previous {
                    return Err("Stale editor placement".into());
                }
                *previous = ticket;
                *packet = request;
                return Ok(());
            }
            // A taken packet is already in flight. Reserve at most one new
            // channel entry for this instance. Never hold a lock across I/O.
            placements.retain(|_, slot| slot.strong_count() != 0);
            let instance = instance.to_owned();
            let slot = Arc::new(Mutex::new(Some((ticket, request))));
            let queued = Arc::downgrade(&slot);
            self.tx
                .try_send((Value::Null, Destination::Placement(slot)))
                .map_err(|_| "Request queue unavailable".to_string())?;
            placements.insert(instance, queued);
            return Ok(());
        }
        self.tx
            .try_send((request, Destination::Wrapper(ticket)))
            .map_err(|_| "Request queue unavailable".to_string())
    }
    pub fn media_peaks(&self, ticket: Instant, request: Value) -> bool {
        self.tx
            .try_send((request, Destination::MediaPeaks(ticket)))
            .is_ok()
    }
    pub fn media_transients(&self, ticket: u64, request: Value) -> bool {
        self.tx
            .try_send((request, Destination::MediaTransients(ticket)))
            .is_ok()
    }
    pub fn read_midi(&self, since: Option<u64>, at: Instant) -> bool {
        let request = json!({"op":"read_midi_events","since":since.unwrap_or_default(),
            "limit":if since.is_some() { 256 } else { 1 }});
        self.tx
            .try_send((request, Destination::MidiRead(at)))
            .is_ok()
    }
    pub fn midi_port(&self, request: Value) -> bool {
        self.tx.try_send((request, Destination::MidiPort)).is_ok()
    }
    pub fn save_desktop(
        &self,
        desktop: &crate::preferences::Desktop,
        version: &str,
    ) -> Result<(), String> {
        self.tx
            .try_send((
                json!({"op":"set_settings","desktop":desktop,"settings_version":version}),
                Destination::Desktop,
            ))
            .map_err(|_| "Request queue unavailable".to_string())
    }
    pub fn receive(&self) -> Option<Event> {
        self.rx.lock().unwrap().try_recv().ok()
    }
}

fn connected(
    port: u16,
    private: bool,
    requests: &Receiver<(Value, Destination)>,
    events: &SyncSender<Event>,
    views: &Mutex<Value>,
    cleanup: &mut crate::preferences::SettingsCleanup,
    ctx: Option<&egui::Context>,
) -> Result<(), String> {
    let (mut client, challenge) = if private {
        Client::connect_desktop(port)?
    } else {
        (Client::connect(port)?, None)
    };
    if let Some(challenge) = challenge {
        crate::plugins::editor_keys::identify(challenge);
    }
    run_connection(
        |packet| client.request(packet),
        challenge.is_some(),
        requests,
        events,
        views,
        cleanup,
        ctx,
    )
}

const IDENTIFY_RETRIES: usize = 5;

fn run_connection(
    mut exchange: impl FnMut(Value) -> Result<Value, String>,
    challenged: bool,
    requests: &Receiver<(Value, Destination)>,
    events: &SyncSender<Event>,
    views: &Mutex<Value>,
    cleanup: &mut crate::preferences::SettingsCleanup,
    ctx: Option<&egui::Context>,
) -> Result<(), String> {
    let mut revision = None;
    let mut workspace = None;
    let mut relink = None;
    let mut close_reply: Option<(u64, String, Value)> = None;
    let mut first_sync = true;
    let mut retries = if challenged { IDENTIFY_RETRIES } else { 0 };
    let mut last_preferences = None;
    let mut last_ports = None;
    let mut last_recall = None;
    let (mut cursor, mut generation) = (None::<u64>, None::<u64>);
    let mut buffered = None;
    let mut editor_watch: Option<Watch> = None;
    loop {
        let view = views.lock().unwrap().clone();
        let mut reply = exchange(
            json!({"op":"sync","since":revision,"view":view,"cursor":cursor,"catalog":generation}),
        )?;
        let received = Instant::now();
        if reply["ok"] != true {
            // The private pipe can lag behind the socket. A managed engine
            // denies view publication until it has matched this challenge.
            if first_sync && retries > 0 && reply["code"] == "denied" {
                retries -= 1;
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            return Err(reply["error"]
                .as_str()
                .unwrap_or("Invalid sync response")
                .into());
        }
        // An earlier describe can succeed with only the participant tools.
        let tools = if first_sync {
            first_sync = false;
            let mut manifest = exchange(json!({"op":"describe"}))?;
            Some(std::mem::take(
                manifest["result"]["tools"]
                    .as_array_mut()
                    .ok_or("Missing operation catalog")?,
            ))
        } else {
            None
        };
        let mut meta = reply["result"]["automation"].take();
        let changed = meta["events"].as_array().is_some_and(|v| !v.is_empty());
        let initial = generation != meta["catalog"].as_u64();
        cursor = meta["cursor"].as_u64();
        generation = meta["catalog"].as_u64();
        if (changed
            || meta["actions"]
                .as_array()
                .is_some_and(|v| v.iter().any(|a| a["kind"] == "script")))
            && let Ok(mut status) = exchange(json!({"op":"get_actions_status"}))
        {
            meta["tasks"] = status["result"]["tasks"].take();
        }
        let result = &mut reply["result"];
        cleanup.apply(result, &mut exchange)?;
        let zh = result["settings"]["language"] == "zh";
        let error = result["settings_error"].as_str().map(str::to_string);
        let desktop = result["settings"]["desktop"].take();
        let settings_version = result["settings_version"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let backups =
            serde_json::from_value(result["settings"]["backups"].take()).unwrap_or_default();
        let backup_error = result["backup_error"].as_str().map(str::to_string);
        let recent: Vec<String> =
            serde_json::from_value(result["settings"]["recent"].take()).unwrap_or_default();
        let prefs = (
            settings_version.clone(),
            zh,
            error.clone(),
            desktop.clone(),
            recent.clone(),
            backups,
            backup_error.clone(),
        );
        if last_preferences.as_ref() != Some(&prefs) {
            let file = result["settings_file"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            last_preferences = Some(prefs);
            if events
                .send(Event::Preferences {
                    tools,
                    build: result["build"].take(),
                    settings_version,
                    zh,
                    desktop,
                    backups,
                    backup_error,
                    recent,
                    file,
                    error,
                })
                .is_err()
            {
                return Ok(());
            }
        }
        // Publish a changed settings version before a MIDI save releases the
        // desktop writer, even if the UI drains events midway through sync.
        let recall = serde_json::from_value(result["retrospective_midi"].take()).ok();
        if last_recall != recall {
            last_recall = recall;
            if events.send(Event::RetrospectiveMidi(recall)).is_err() {
                return Ok(());
            }
        }
        let ports: MidiPorts =
            serde_json::from_value(result["midi_ports"].take()).unwrap_or_default();
        if last_ports.as_ref() != Some(&ports) {
            last_ports = Some(ports.clone());
            if events.send(Event::MidiPorts(ports)).is_err() {
                return Ok(());
            }
        }
        let status: Box<Status> =
            serde_json::from_value(result["status"].take()).map_err(|e| e.to_string())?;
        if result["package"].is_object() && result["draft"].is_object() {
            result["package"]["draft"] = result["draft"].clone();
        }
        let active = result["media_relink_preview_id"]
            .as_str()
            .map(str::to_owned);
        if active != relink {
            if events.send(Event::MediaRelinkSync(active.clone())).is_err() {
                return Ok(());
            }
            relink = active;
        }
        let state = (
            result["session_id"].as_str().map(str::to_owned),
            result["package"].take(),
        );
        if workspace.as_ref() != Some(&state) {
            if events
                .send(Event::ProjectSession(state.0.clone(), state.1.clone()))
                .is_err()
            {
                return Ok(());
            }
            workspace = Some(state);
        }
        let document: Option<Box<Document>> =
            serde_json::from_value(result["document"].take()).map_err(|e| e.to_string())?;
        revision = result["revision"].as_u64();
        let mut delay = if status.playing { 33 } else { 100 };
        if events
            .send(Event::Snapshot(
                received,
                document,
                status,
                result["media_generation"].as_u64(),
            ))
            .is_err()
        {
            return Ok(());
        }
        // Deliver hints only after the matching snapshot. The launch still
        // owns its outstanding read and must recheck the current document.
        if let Some(watch) = &mut editor_watch {
            if let Some(changes) = result.get_mut("plugin_editor_events")
                && watch.accept(changes, revision, received)
            {
                if events
                    .send(Event::PluginEditorEvents(changes.take()))
                    .is_err()
                {
                    return Ok(());
                }
                if let Some(ctx) = ctx {
                    ctx.request_repaint();
                }
            }
            if watch.current(revision, received) {
                delay = watch.delay_ms(received, delay);
            } else {
                editor_watch = None;
            }
        }
        if let Some(items) = result["editor_history"].as_array_mut() {
            for feedback in std::mem::take(items) {
                if events.send(Event::EditorHistory(feedback)).is_err() {
                    return Ok(());
                }
            }
        }
        // A single action can save a new layer and activate it. Install
        // the matching settings and revision before applying UI requests.
        if (initial || changed) && events.send(Event::Automation(meta)).is_err() {
            return Ok(());
        }
        let matches_view = |path: &str, expected: &Value| {
            revision.is_some()
                && expected["revision"].as_u64() == revision
                && workspace.as_ref().is_some_and(|(_, package)| {
                    package["path"] == path
                        && package["dirty"].is_boolean()
                        && package["dirty"] == result["draft"]["dirty"]
                })
        };
        let stale = |ticket| Event::DraftClose(ticket, json!({"ok":false,"error":DRAFT_CHANGED}));
        // A successful close operation may change the caller's revision and draft.
        // Deliver the next sync first, even when the UI drains events mid-update.
        if let Some((ticket, path, reply)) = close_reply.take() {
            let event = if matches_view(&path, &reply["result"]) {
                Event::DraftClose(ticket, reply)
            } else {
                stale(ticket)
            };
            if events.send(event).is_err() {
                return Ok(());
            }
        }
        match buffered
            .take()
            .map_or_else(|| requests.recv_timeout(Duration::from_millis(delay)), Ok)
        {
            Ok((_, Destination::Placement(mut slot))) => {
                // Keep sync and ordinary commands in their original order, but
                // skip the full snapshot between adjacent placement requests.
                for sent in 1..=PLACEMENT_BURST {
                    let (ticket, packet) = slot.lock().unwrap().take().unwrap();
                    let response = exchange(packet)?;
                    if events.send(Event::Wrapper(ticket, response)).is_err() {
                        return Ok(());
                    }
                    if sent == PLACEMENT_BURST {
                        break;
                    }
                    match requests.try_recv() {
                        Ok((_, Destination::Placement(next))) => slot = next,
                        Ok(other) => {
                            buffered = Some(other);
                            break;
                        }
                        Err(_) => break,
                    }
                }
            }
            Ok((request, destination)) => {
                if let Destination::DraftClose {
                    ticket,
                    path,
                    dirty,
                } = &destination
                    && (!matches_view(path, &request) || result["draft"]["dirty"] != *dirty)
                {
                    if events.send(stale(*ticket)).is_err() {
                        return Ok(());
                    }
                    continue;
                }
                let op = request["op"].as_str().unwrap_or_default().to_owned();
                if editor_watch
                    .as_ref()
                    .is_some_and(|w| w.cancelled_by(&request))
                {
                    editor_watch = None;
                }
                let watch =
                    if challenged && matches!(&destination, Destination::PluginStatus(Some(_))) {
                        Watch::request(&request, Instant::now())
                    } else {
                        None
                    };
                // Only the dedicated panel can attest to a visible one-copy approval.
                let mut response = if op == "separation"
                    && !matches!(destination, Destination::Separation(_))
                {
                    json!({"ok":false,"code":"denied","error":"Use the UVR6 stem separation window."})
                } else {
                    exchange(request)?
                };
                if let Some(watch) = watch {
                    editor_watch = watch.acknowledge(&response);
                }
                // Report even an unchanged empty catalog after discovery. Only
                // sync carries the current desktop and foreground permissions.
                if matches!(&destination, Destination::MidiPort) {
                    last_ports = None;
                }
                let event = match destination {
                    Destination::Desktop => {
                        // The newer snapshot may already have arrived while the
                        // local write was pending. Request it again on conflict.
                        if response["ok"] != true {
                            last_preferences = None;
                        }
                        Event::DeskSaved(response)
                    }
                    Destination::CurveTransfer(ticket) => Event::CurveTransfer(ticket, response),
                    Destination::Command { origin, ticket } => {
                        Event::Response(op, response, origin, ticket)
                    }
                    Destination::DraftClose { ticket, path, .. } => {
                        if response["ok"] == true {
                            close_reply = Some((ticket, path, response));
                            continue;
                        }
                        Event::DraftClose(ticket, response)
                    }
                    Destination::MediaPreview(ticket) => Event::MediaPreview(ticket, response),
                    Destination::MediaRelink(ticket) => {
                        // The next sync must confirm even a preview revoked before its first snapshot.
                        if let Some(id) = response["result"]["preview_id"].as_str() {
                            relink = Some(id.to_owned());
                        }
                        Event::MediaRelink(ticket, op, response)
                    }
                    Destination::Separation(ticket) => Event::Separation(ticket, response),
                    Destination::MediaQuery => Event::MediaQuery(response),
                    Destination::Wrapper(ticket) => Event::Wrapper(ticket, response),
                    Destination::Placement(_) => unreachable!(),
                    Destination::MediaPeaks(ticket) => Event::MediaPeaks(
                        ticket,
                        serde_json::from_value(response["result"].take()).ok(),
                    ),
                    Destination::MediaTransients(ticket) => Event::MediaTransients(
                        ticket,
                        if response["ok"] == true {
                            serde_json::from_value(response["result"].take()).ok()
                        } else {
                            None
                        },
                    ),
                    Destination::Resources(ticket) => Event::Resources(ticket, response),
                    Destination::SourceLanguage(version) => {
                        Event::SourceLanguage(version, response)
                    }
                    Destination::PluginParameters(ticket) => {
                        Event::PluginParameters(ticket, response)
                    }
                    Destination::PluginStatus(ticket) => Event::PluginStatus(ticket, op, response),
                    Destination::MidiRead(at) => Event::MidiRead(at, response),
                    Destination::MidiPort => Event::MidiPortReply(response),
                };
                if events.send(event).is_err() {
                    return Ok(());
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simulate(
        challenged: bool,
        queued: Option<Value>,
        exchange: impl FnMut(Value) -> Result<Value, String>,
    ) -> (Result<(), String>, Vec<Event>) {
        let (tx, requests) = mpsc::sync_channel(1);
        if let Some(packet) = queued {
            tx.try_send((packet, Destination::Desktop)).unwrap();
        }
        drop(tx);
        let (events, rx) = mpsc::sync_channel(16);
        let views = Mutex::new(json!({"window":"main"}));
        let result = run_connection(
            exchange,
            challenged,
            &requests,
            &events,
            &views,
            &mut Default::default(),
            None,
        );
        (result, rx.try_iter().collect())
    }

    fn snapshot() -> Value {
        json!({"ok":true,"result":{"revision":7,"status":Status::default()}})
    }

    fn placement_remote(capacity: usize) -> (Remote, Receiver<(Value, Destination)>) {
        let (tx, requests) = mpsc::sync_channel(capacity);
        let (_, rx) = mpsc::sync_channel(1);
        (
            Remote {
                port: 0,
                views: Arc::new(Mutex::new(json!({}))),
                placements: Default::default(),
                tx,
                rx: Mutex::new(rx),
            },
            requests,
        )
    }

    #[test]
    fn session_view_only_clears_selection_after_the_matching_request_is_queued() {
        let (remote, requests) = placement_remote(1);
        let (doc, state) = crate::arrangement::tests::document();
        let mut studio = crate::Studio::default();
        studio.canvas.select_all(&doc, &state);
        let before = studio.canvas.selection_context(&doc, &state);
        assert!(!before["note_ids"].as_array().unwrap().is_empty());
        let select = json!({"op":"select","track":"other"});
        studio.canvas.session_view.selection = Some(select.clone());
        studio
            .send_ui_command(&remote, json!({"op":"status"}), None)
            .unwrap();
        assert_eq!(studio.canvas.selection_context(&doc, &state), before);
        studio.canvas.session_view.selection = Some(select.clone());
        assert!(
            studio
                .send_ui_command(&remote, select.clone(), None)
                .is_err()
        );
        assert_eq!(studio.canvas.selection_context(&doc, &state), before);
        assert!(studio.canvas.session_view.selection.is_none());
        assert_eq!(requests.try_recv().unwrap().0["op"], "status");
        studio.canvas.session_view.selection = Some(select.clone());
        studio
            .send_ui_command(&remote, select.clone(), None)
            .unwrap();
        assert_eq!(requests.try_recv().unwrap().0, select);
        assert_eq!(
            studio.canvas.selection_context(&doc, &state)["note_ids"],
            json!([])
        );
    }

    fn placement(instance: &str, x: u64) -> Value {
        json!({"op":"place_plugin_editor","revision":7,"generation":3,
            "instance":instance,"surface":{"x":x,"y":1,"width":20,"height":30,
            "visible":true,"scale":1.0}})
    }

    #[test]
    fn placement_burst_replaces_only_unsent_targets_and_preserves_control_order() {
        let (remote, requests) = placement_remote(3);
        remote.wrapper(1, placement("a", 1)).unwrap();
        remote.wrapper(2, placement("b", 2)).unwrap();
        let focus = json!({"op":"control_plugin_editor","action":"focus",
            "revision":7,"instance":"c","generation":3});
        remote.wrapper(3, focus.clone()).unwrap();
        assert!(remote.wrapper(4, placement("c", 4)).is_err());
        for ticket in 5..=4096 {
            remote.wrapper(ticket, placement("a", ticket)).unwrap();
        }
        assert!(remote.wrapper(1, placement("a", 1)).is_err());
        let mut detach = placement("b", 2);
        detach["surface"] = Value::Null;
        remote.wrapper(4097, detach.clone()).unwrap();
        let (events, rx) = mpsc::sync_channel(32);
        let mut seen = Vec::new();
        let mut sender = Some(remote);
        let result = run_connection(
            |packet| {
                match packet["op"].as_str().unwrap() {
                    "sync" => return Ok(snapshot()),
                    "describe" => return Ok(json!({"ok":true,"result":{"tools":[]}})),
                    "place_plugin_editor" if seen.is_empty() => {
                        // The first exchange is still waiting for its reply.
                        let remote = sender.take().unwrap();
                        for ticket in 4098..=8192 {
                            remote.wrapper(ticket, placement("a", ticket)).unwrap();
                        }
                    }
                    "control_plugin_editor" | "place_plugin_editor" => {}
                    _ => panic!("Unexpected packet {packet}"),
                }
                seen.push(packet);
                if seen.len() > 4 {
                    panic!("A superseded packet was sent");
                }
                Ok(json!({"ok":true}))
            },
            false,
            &requests,
            &events,
            &Mutex::new(json!({})),
            &mut Default::default(),
            None,
        );
        result.unwrap();
        assert_eq!(
            seen,
            [placement("a", 4096), detach, focus, placement("a", 8192)]
        );
        let tickets = rx
            .try_iter()
            .filter_map(|e| {
                if let Event::Wrapper(t, _) = e {
                    Some(t)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(tickets, [4096, 4097, 3, 8192]);
    }

    #[test]
    fn placement_burst_yields_to_sync_and_does_not_replay_discarded_slots() {
        let (remote, requests) = placement_remote(PLACEMENT_BURST + 1);
        remote.wrapper(1, placement("lost", 1)).unwrap();
        drop(requests.try_recv().unwrap());
        remote.wrapper(2, placement("lost", 2)).unwrap();
        for i in 0..PLACEMENT_BURST {
            remote
                .wrapper(3 + i as u64, placement(&i.to_string(), 7))
                .unwrap();
        }
        drop(remote);
        let (events, _rx) = mpsc::sync_channel(32);
        let mut count = 0;
        let mut boundaries = Vec::new();
        run_connection(
            |packet| match packet["op"].as_str().unwrap() {
                "sync" => {
                    boundaries.push(count);
                    Ok(snapshot())
                }
                "describe" => Ok(json!({"ok":true,"result":{"tools":[]}})),
                "place_plugin_editor" => {
                    if count == 0 {
                        assert_eq!(packet, placement("lost", 2));
                    }
                    count += 1;
                    Ok(json!({"ok":true}))
                }
                op => panic!("Unexpected operation {op}"),
            },
            false,
            &requests,
            &events,
            &Mutex::new(json!({})),
            &mut Default::default(),
            None,
        )
        .unwrap();
        assert_eq!(count, PLACEMENT_BURST + 1);
        assert_eq!(boundaries[0..2], [0, PLACEMENT_BURST]);
    }

    #[test]
    fn draft_close_checks_the_view_before_sending_and_delivers_success_after_sync() {
        for case in [
            "match",
            "path",
            "revision",
            "dirty",
            "new edit",
            "lost sync",
        ] {
            let (tx, requests) = mpsc::sync_channel(2);
            let packet = json!({"op":"keep_draft","revision":7});
            tx.try_send((
                packet.clone(),
                Destination::Command {
                    origin: None,
                    ticket: None,
                },
            ))
            .unwrap();
            tx.try_send((
                packet.clone(),
                Destination::DraftClose {
                    ticket: 41,
                    path: "A.veltopack".into(),
                    dirty: true,
                },
            ))
            .unwrap();
            drop(tx);
            let (events, rx) = mpsc::sync_channel(24);
            let mut sent = 0;
            let result = run_connection(
                |request| match request["op"].as_str().unwrap() {
                    "sync" => {
                        if sent == 2 && case == "lost sync" {
                            return Err("Disconnected".into());
                        }
                        let mut sync = snapshot();
                        let path = if case == "path" {
                            "B.veltopack"
                        } else {
                            "A.veltopack"
                        };
                        let dirty = case != "dirty";
                        sync["result"]["package"] = json!({"path":path,"dirty":dirty});
                        sync["result"]["draft"] = json!({"dirty":dirty});
                        if case == "revision" || (sent == 2 && case == "new edit") {
                            sync["result"]["revision"] = json!(8);
                        }
                        Ok(sync)
                    }
                    "describe" => Ok(json!({"ok":true,"result":{"tools":[]}})),
                    "keep_draft" => {
                        assert_eq!(request, packet);
                        sent += 1;
                        Ok(json!({"ok":true,"result":{"revision":7}}))
                    }
                    op => panic!("Unexpected operation {op}"),
                },
                false,
                &requests,
                &events,
                &Mutex::new(json!({})),
                &mut Default::default(),
                None,
            );
            assert_eq!(result.is_err(), case == "lost sync");
            assert_eq!(
                sent,
                if matches!(case, "path" | "revision" | "dirty") {
                    1
                } else {
                    2
                }
            );
            let sequence: Vec<_> = rx
                .try_iter()
                .filter_map(|event| match event {
                    Event::Snapshot(..) => Some("sync"),
                    Event::Response(op, ..) if op == "keep_draft" => Some("command"),
                    Event::DraftClose(41, reply) => {
                        assert_eq!(reply["ok"], case == "match");
                        Some("close")
                    }
                    _ => None,
                })
                .collect();
            match case {
                "lost sync" => assert_eq!(sequence, ["sync", "command", "sync"]),
                "match" | "new edit" => {
                    assert_eq!(sequence, ["sync", "command", "sync", "sync", "close"])
                }
                _ => assert_eq!(sequence, ["sync", "command", "sync", "close", "sync"]),
            }
        }
    }

    #[test]
    fn editor_events_follow_the_matching_snapshot_once_on_the_private_socket() {
        for (challenged, ticket, expected) in [
            (true, Some(3), true),
            (true, None, false),
            (false, Some(3), false),
        ] {
            let (tx, requests) = mpsc::sync_channel(2);
            tx.try_send((
                json!({"op":"control_plugin_editor","action":"open","instance":"fx",
                    "revision":7,"generation":9,"embed_ticket":3}),
                Destination::PluginStatus(ticket),
            ))
            .unwrap();
            tx.try_send((
                json!({"op":"list_plugin_editors"}),
                Destination::PluginStatus(Some(4)),
            ))
            .unwrap();
            drop(tx);
            let (events, rx) = mpsc::sync_channel(24);
            run_connection(
                |packet| match packet["op"].as_str().unwrap() {
                    "sync" => {
                        let mut reply = snapshot();
                        // The first copy predates the open. The last is a replay.
                        reply["result"]["plugin_editor_events"] = json!({
                            "watch":11,"instance":"fx","revision":7,"project_id":"project",
                            "generation":9,"embed_ticket":3,"phases":["window_created"]
                        });
                        Ok(reply)
                    }
                    "describe" => Ok(json!({"ok":true,"result":{"tools":[]}})),
                    "control_plugin_editor" => Ok(json!({"ok":true,"result":{
                        "editor_watch":11,"instance":"fx","revision":7,"generation":9,"pending":true
                    }})),
                    "list_plugin_editors" => Ok(json!({"ok":true,"result":{}})),
                    _ => panic!("Unexpected command"),
                },
                challenged,
                &requests,
                &events,
                &Mutex::new(json!({})),
                &mut Default::default(),
                None,
            )
            .unwrap();
            let order: Vec<_> = rx
                .try_iter()
                .filter_map(|event| match event {
                    Event::Snapshot(..) => Some("sync"),
                    Event::PluginStatus(_, op, _) => Some(if op == "control_plugin_editor" {
                        "open"
                    } else {
                        "read"
                    }),
                    Event::PluginEditorEvents(_) => Some("change"),
                    _ => None,
                })
                .collect();
            if expected {
                assert_eq!(order, ["sync", "open", "sync", "change", "read", "sync"]);
            } else {
                assert_eq!(order, ["sync", "open", "sync", "read", "sync"]);
            }
        }
    }

    #[test]
    fn native_history_is_delivered_without_a_catalog_or_event_change() {
        let feedback = json!({"ok":true,"result":{"history":{
            "id":3,"redo":false,"edit":{"operation":"set_tempo","tempo":108.0}
        }}});
        let (result, events) =
            simulate(true, None, |packet| match packet["op"].as_str().unwrap() {
                "sync" => {
                    let mut reply = snapshot();
                    reply["result"]["editor_history"] = json!([feedback]);
                    Ok(reply)
                }
                "describe" => Ok(json!({"ok":true,"result":{"tools":[]}})),
                _ => panic!("Unexpected command"),
            });
        result.unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, Event::EditorHistory(reply) if reply == &feedback))
                .count(),
            1
        );
    }

    #[test]
    fn midi_picker_reply_resyncs_an_unchanged_catalog_after_preferences() {
        let (tx, requests) = mpsc::sync_channel(1);
        tx.try_send((json!({"op":"list_midi_ports"}), Destination::MidiPort))
            .unwrap();
        drop(tx);
        let (events, rx) = mpsc::sync_channel(16);
        let mut refreshed = false;
        run_connection(
            |packet| match packet["op"].as_str().unwrap() {
                "sync" => {
                    let mut reply = snapshot();
                    reply["result"]["settings_version"] =
                        json!(if refreshed { "v2" } else { "v1" });
                    Ok(reply)
                }
                "describe" => Ok(json!({"ok":true,"result":{"tools":[]}})),
                "list_midi_ports" => {
                    refreshed = true;
                    Ok(json!({"ok":true,"result":MidiPorts::default()}))
                }
                op => panic!("Unexpected operation {op}"),
            },
            false,
            &requests,
            &events,
            &Mutex::new(json!({})),
            &mut Default::default(),
            None,
        )
        .unwrap();
        let sequence = rx
            .try_iter()
            .filter_map(|event| match event {
                Event::Preferences {
                    settings_version, ..
                } => Some(settings_version),
                Event::MidiPorts(_) => Some("sync".into()),
                Event::MidiPortReply(_) => Some("reply".into()),
                Event::Response(..) => panic!("Picker reply reached the command palette"),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(sequence, ["v1", "sync", "reply", "v2", "sync"]);
    }

    #[test]
    fn delayed_identity_precedes_catalog_and_never_replays_a_write() {
        let mut packets = Vec::new();
        let write = json!({"op":"set_settings","desktop":{},"settings_version":"v1"});
        let (result, events) = simulate(true, Some(write.clone()), |packet| {
            packets.push(packet.clone());
            match packets.len() {
                1 => Ok(json!({"ok":false,"code":"denied","error":"Pending identity"})),
                2 => Ok(snapshot()),
                3 => Ok(json!({"ok":true,"result":{"tools":[{"name":"list_resources"}]}})),
                4 => Err("Connection lost".into()),
                _ => panic!("Unexpected packet: {packet}"),
            }
        });
        assert_eq!(result.unwrap_err(), "Connection lost");
        let sync = json!({"op":"sync","view":{"window":"main"},"since":null,
            "cursor":null,"catalog":null});
        assert_eq!(
            packets,
            [sync.clone(), sync, json!({"op":"describe"}), write]
        );
        let tools = events.iter().find_map(|event| match event {
            Event::Preferences { tools, .. } => tools.as_ref(),
            _ => None,
        });
        assert_eq!(tools.unwrap()[0]["name"], "list_resources");
        assert!(events.iter().any(|e| matches!(e, Event::Snapshot(..))));
    }

    #[test]
    fn only_pending_identity_retries_and_no_write_is_sent_on_failure() {
        for (challenged, code, attempts) in [
            (true, "denied", IDENTIFY_RETRIES + 1),
            (false, "denied", 1),
            (true, "closing", 1),
        ] {
            let mut calls = 0;
            let (result, events) = simulate(challenged, Some(json!({"op":"set_settings"})), |p| {
                calls += 1;
                assert!(calls <= attempts);
                assert_eq!(p["op"], "sync");
                assert_eq!(p["view"]["window"], "main");
                Ok(json!({"ok":false,"code":code,"error":"Unavailable"}))
            });
            assert_eq!(calls, attempts);
            assert_eq!(result.unwrap_err(), "Unavailable");
            assert!(events.is_empty());
        }
    }

    #[test]
    fn unchallenged_engine_needs_no_identity_or_session_fields() {
        let mut calls = Vec::new();
        let (result, _) = simulate(false, None, |packet| {
            calls.push(packet["op"].clone());
            match packet["op"].as_str() {
                Some("sync") => Ok(snapshot()),
                Some("describe") => Ok(json!({"ok":true,"result":{"tools":[]}})),
                _ => panic!("Unexpected packet: {packet}"),
            }
        });
        result.unwrap();
        assert_eq!(calls, ["sync", "describe"]);
    }
}
