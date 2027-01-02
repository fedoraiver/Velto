//! One-shot, window-local intents. Project snapshots can invalidate an intent,
//! but only a matching placement reply or an explicit double-click creates one.
use self::recovery::Recovery;
use crate::{Desktop, Document, Panel, Remote, Studio, tr, wrapper::loading::Window};
use egui::{Context, Id};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    time::{Duration, Instant},
};
use velto_protocol::{
    editor_timeline::{Stage, Trace},
    plugins::{PluginDevice, PluginFormat},
};

pub(super) mod events;
mod loading;
mod recovery;
#[cfg(test)]
mod tests;
mod timeline;

pub(crate) const POLL: Duration = Duration::from_millis(200);
const FIRST_POLL: Duration = Duration::from_millis(16);
// Allow one full engine deadline per phase plus a status round trip.
const TIMEOUT: Duration =
    velto_protocol::plugins::PLUGIN_LOAD_TIMEOUT.saturating_add(Duration::from_secs(10));
const FAILED: &str = "Host failed. Reload the plug-in in Inspector → Plug-in devices.";
const EDITOR_BUSY: &str =
    "An editor request is already pending. Wait for it to finish before trying again.";
pub(super) const EDITOR_FAILED: &str = "The editor request failed. Check the plug-in in Inspector.";
#[cfg(all(windows, target_arch = "x86_64"))]
const NOT_FOUND: &str = "The saved plug-in was not found. Check the folders in Settings → Plug-ins and choose Discover plug-ins. Scan a trusted module only if needed.";
#[cfg(not(all(windows, target_arch = "x86_64")))]
const NOT_FOUND: &str =
    "The saved plug-in was not found. Check the folders and scan its factory in Settings.";
const NO_EDITOR: &str = "No native editor is available. Use the parameter controls in Inspector.";
const TIMED_OUT: &str = "Plug-in request timed out. Check the host in Inspector → Plug-in devices.";

#[derive(Default)]
pub(super) struct Launches {
    panel_edit: Option<Value>,
    serial: u64,
    edits: BTreeMap<u64, Placement>,
    jobs: VecDeque<Job>,
    failed: Vec<(Job, String)>,
    ready: Vec<Job>,
    cancellations: VecDeque<Cancel>,
    monitor: Option<(u64, u64)>,
    next_check: Option<Instant>,
    reported: HashSet<(u64, String)>,
}

struct Placement {
    trace: Trace,
    request: Value,
    window: Option<Window>,
    state: PlacementState,
}

enum PlacementState {
    Pending(Instant),
    Rejected(String),
    Unconfirmed,
    Check,
    Checking(u64, Instant),
    Retry,
}

struct Job {
    traced_start: bool,
    trace: Trace,
    file: String,
    project: String,
    revision: u64,
    device: PluginDevice,
    window: Option<Window>,
    external: bool,
    generation: Option<u64>,
    open_ticket: Option<u64>,
    catalog: CatalogCheck,
    #[cfg(all(windows, target_arch = "x86_64"))]
    startup: Value,
    recovery: Recovery,
    step: Step,
    ticket: Option<u64>,
    watch: Option<events::Watch>,
    due: Instant,
    backoff: Duration,
    deadline: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CatalogCheck {
    Placed,
    Refresh,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Inspect,
    Catalog,
    Discover,
    Discovering,
    Start,
    Waiting { started: bool },
    Starting,
    Show { generation: u64 },
    Opening { generation: u64 },
    Preparing { generation: u64 },
    LostEditor,
    CheckRestart,
    Restart { generation: u64 },
    Restarting,
}

struct Cancel {
    file: String,
    project: String,
    instance: String,
    generation: u64,
    open_ticket: u64,
    external: bool,
}

#[derive(Debug)]
enum Progress {
    Ignored,
    Next(Step),
    Done,
    Running,
    Focus {
        instance: String,
        generation: u64,
    },
    Open {
        instance: String,
        generation: u64,
        native: bool,
    },
}

impl Studio {
    pub(super) fn send_ui_command(
        &mut self,
        remote: &Remote,
        cmd: Value,
        preview: Option<u64>,
    ) -> Result<(), String> {
        use crate::remote::CommandTicket;
        let launches = &mut self.plugin_launches;
        let placement = launches.track(&cmd, &self.desktop);
        let ticket = (preview.is_some() || placement.is_some())
            .then_some(CommandTicket { placement, preview });
        let matrix_selection = self.canvas.session_view.selection.take().as_ref() == Some(&cmd);
        let sent = remote.send_from(cmd, Some(self.notifications.command_origin), ticket);
        if sent.is_ok() {
            if let Some(ticket) = placement {
                launches.placement_queued(ticket);
            }
            if matrix_selection {
                self.canvas.clear_note_selection();
            }
            self.grid_history.sent();
        } else if let (Some(ticket), Err(error)) = (placement, &sent) {
            launches.reject_placement(ticket, error.clone());
        }
        sent
    }

    pub(super) fn open_plugin_from_panel(&mut self, ctx: &Context, doc: &Document) {
        let intent = ctx.data_mut(|d| {
            let manual = d.remove_temp::<(u64, String)>(Id::new("velto-open-plugin"));
            let separate = d.remove_temp::<(u64, String)>(Id::new("velto-external-plugin"));
            manual
                .map(|target| (target, false))
                .or_else(|| separate.map(|target| (target, true)))
        });
        if self.offline.is_none()
            && let Some(((revision, id), external)) = intent
            && revision == doc.revision
            && let Some(device) = device(doc, &id)
        {
            if device.bypassed {
                self.fail(tr(
                    self.settings.zh,
                    "Enable the plug-in before opening its editor.",
                ));
            } else if device.fingerprint.is_none() {
                self.fail(tr(
                    self.settings.zh,
                    "Choose an installed plug-in to replace this offline placeholder.",
                ));
            } else if !self
                .wrapper
                .focus_existing(doc, &self.settings.plugins, &id)
            {
                self.plugin_launches.manual(doc, device.clone(), external);
                ctx.request_repaint();
            }
        }
    }

    pub(super) fn poll_plugin_launches(&mut self, remote: &Remote) {
        let Some(doc) = self.doc.as_deref() else {
            return;
        };
        let now = Instant::now();
        let launches = &mut self.plugin_launches;
        if let Some(command) = launches.cancellation(doc) {
            // Never lose a cancellation to temporary queue pressure. A later open
            // must follow this close on the same connection.
            launches.serial += 1;
            if remote.plugin_status(command, Some(launches.serial)).is_ok() {
                launches.cancellations.pop_front();
            }
        } else if let Some(ticket) = launches.check_placement(now) {
            if let Err(error) =
                remote.plugin_status(json!({"op":"list_plugin_devices"}), Some(ticket))
            {
                launches.placement_checked(ticket, doc, &Value::Null);
                self.fail(error);
            }
        } else if let Some((ticket, request)) = launches.retry_placement(doc, now) {
            match remote.send_from(
                request,
                Some(self.notifications.command_origin),
                Some(crate::remote::CommandTicket {
                    placement: Some(ticket),
                    preview: None,
                }),
            ) {
                Ok(()) => {
                    launches.placement_queued(ticket);
                    self.grid_history.sent();
                }
                Err(error) => launches.reject_placement(ticket, error),
            }
        } else if launches.expired(now) {
            let error = tr(self.settings.zh, TIMED_OUT);
            launches.fail_front(&error, None);
            self.fail(error);
        } else if let Some((ticket, request)) = launches.next(doc, now) {
            if let Err(error) = remote.plugin_status(request, Some(ticket)) {
                launches.fail_front(&error, None);
                self.fail(error);
            } else if let Some(job) = launches.jobs.front_mut() {
                job.queued(ticket);
            }
        } else if let Some(ticket) = launches.monitor_request(doc, now)
            && let Err(error) =
                remote.plugin_status(json!({"op":"list_plugin_hosts"}), Some(ticket))
        {
            launches.monitor = None;
            self.fail(error);
        }
    }

    pub(super) fn plugin_launch_reply(&mut self, ticket: u64, op: &str, reply: &Value) {
        if op == "list_plugin_devices"
            && let Some(doc) = self.doc.as_deref()
            && self.plugin_launches.placement_checked(ticket, doc, reply)
        {
            return;
        }
        if op == "list_plugin_hosts"
            && let Some((watch, revision)) = self.plugin_launches.monitor
            && ticket == watch
        {
            self.plugin_launches.monitor = None;
            if let Some(doc) = self
                .doc
                .as_deref()
                .filter(|d| d.revision == revision && d.error.is_none())
                && reply["result"]["revision"] == revision
            {
                self.settings.plugins.observe_wrapper_hosts(reply);
                if let Some(problem) =
                    self.plugin_launches
                        .new_failures(doc, reply, self.settings.zh)
                {
                    self.fail(format!("{problem} · {}", tr(self.settings.zh, FAILED)));
                }
            }
            return;
        }
        let progress = self
            .plugin_launches
            .receive(ticket, op, reply, self.settings.zh);
        if matches!(progress, Ok(Progress::Ignored)) {
            return;
        }
        let current = self
            .doc
            .as_deref()
            .filter(|doc| doc.error.is_none() && reply["result"]["revision"] == doc.revision);
        let plugins = &mut self.settings.plugins;
        match op {
            "list_plugin_hosts" if current.is_some() => plugins.observe_wrapper_hosts(reply),
            "list_plugin_editors" => {
                // Only the launch being handed off owns this observation.
                // Other windows may already have newer placements in flight.
                if let Ok(Progress::Open { instance, .. }) = &progress
                    && let Some(doc) = current
                    && doc
                        .project
                        .as_ref()
                        .is_some_and(|project| reply["result"]["project_id"] == project.id)
                {
                    let row = &reply["result"]["editors"][instance];
                    plugins.observe_wrapper_editors(&json!({"ok":true,"result":{
                        "revision":doc.revision,"editors":{(instance):row}
                    }}));
                }
            }
            "control_plugin_host" if current.is_some() => plugins.receive(op, reply),
            "control_plugin_editor" | "list_plugins" | "discover_plugins" if progress.is_ok() => {
                #[cfg(all(windows, target_arch = "x86_64"))]
                if matches!(progress, Ok(Progress::Next(Step::Discover)))
                    && plugins.device_should_poll()
                    && let Some(job) = self.plugin_launches.jobs.front_mut()
                {
                    job.step = Step::Discovering;
                }
                plugins.receive(op, reply);
            }
            _ => {}
        }
        match progress {
            Ok(Progress::Running) if current.is_some() => {
                self.notice = tr(
                    self.settings.zh,
                    "The plug-in is running. Open its editor again.",
                );
                self.error = false;
                self.notifications.post(&self.notice, false, None);
            }
            Ok(Progress::Focus {
                instance,
                generation,
            }) => {
                if let Some(doc) = current
                    && plugins
                        .wrapper_host(doc.revision, &instance)
                        .is_some_and(|(group, row)| {
                            group["generation"] == generation && row["editor_open"] == true
                        })
                {
                    // Only the wrapper knows whether its native surface is visible.
                    self.wrapper.focus(&instance, generation, doc.revision);
                }
            }
            Ok(Progress::Open {
                instance,
                generation,
                native: false,
            }) if current.is_some_and(|doc| {
                !plugins.wrapper_hosts_known(doc.revision)
                    || plugins
                        .wrapper_host(doc.revision, &instance)
                        .is_some_and(|(group, _)| group["generation"] == generation)
            }) =>
            {
                self.wrapper.open(&instance, generation, false);
            }
            Err(error) => self.fail(error),
            _ => {}
        }
    }
}

fn device<'a>(doc: &'a Document, id: &str) -> Option<&'a PluginDevice> {
    doc.project
        .as_ref()
        .filter(|_| doc.error.is_none())?
        .plugin_devices()
        .map(|(_, _, _, d)| d)
        .find(|d| d.instance_id == id)
}

fn group_failure(device: &PluginDevice, result: &Value, group: &Value, zh: bool) -> String {
    let mut message = crate::plugins::diagnostic::detail(
        &result["diagnostics"],
        &device.instance_id,
        group["generation"].as_u64(),
        &device.class_id,
        device.fingerprint.as_deref(),
        zh,
    )
    .unwrap_or_else(|| device.instance_id.clone());
    if let Some(cause) = group["error"].as_str() {
        message.push_str(" · ");
        message.push_str(&tr(zh, cause));
    }
    message
}

impl Launches {
    pub(super) fn cancel_editor(&mut self, instance: &str) {
        self.discard(|j| j.device.instance_id == instance);
    }

    pub(super) fn clear(&mut self) {
        self.panel_edit = None;
        self.edits.clear();
        self.jobs.clear();
        self.failed.clear();
        self.ready.clear();
        self.cancellations.clear();
        self.monitor = None;
        self.next_check = None;
        self.reported.clear();
    }

    // The Inspector can be closed while a worker is running. Only read status,
    // and never retry a failed generation or open a view as a side effect.
    fn monitor_request(&mut self, doc: &Document, now: Instant) -> Option<u64> {
        if self.monitor.is_some()
            || !self.jobs.is_empty()
            || self
                .edits
                .values()
                .any(|e| !matches!(e.state, PlacementState::Rejected(_)))
            || self.next_check.is_some_and(|due| due > now)
            || doc.error.is_some()
        {
            return None;
        }
        self.next_check = Some(now + Duration::from_secs(3));
        if !doc
            .project
            .as_ref()?
            .plugin_devices()
            .any(|(_, _, _, d)| !d.bypassed)
        {
            return None;
        }
        self.serial += 1;
        self.monitor = Some((self.serial, doc.revision));
        Some(self.serial)
    }

    fn new_failures(&mut self, doc: &Document, reply: &Value, zh: bool) -> Option<String> {
        let result = &reply["result"];
        if reply["ok"] != true || result["revision"] != doc.revision {
            return None;
        }
        let mut current = HashSet::new();
        let mut names = Vec::new();
        for group in result["failed"].as_array()? {
            let Some(generation) = group["generation"].as_u64() else {
                continue;
            };
            for id in group["instances"]
                .as_array()?
                .iter()
                .filter_map(Value::as_str)
            {
                if let Some(d) = device(doc, id) {
                    let key = (generation, id.to_owned());
                    if !self.reported.contains(&key) {
                        names.push(group_failure(d, result, group, zh));
                    }
                    current.insert(key);
                }
            }
        }
        self.reported = current;
        (!names.is_empty()).then(|| names.join(", "))
    }

    // A confirmed placement dialog returns directly to Studio without a panel.
    // Identical JSON entered in Actions is not a placement gesture.
    pub(super) fn panel_request(&mut self, panel: Option<Panel>, request: Option<&Value>) {
        self.panel_edit = request
            .filter(|cmd| {
                matches!(
                    panel,
                    None | Some(
                        Panel::Inspector | Panel::Arrangement | Panel::Mixer | Panel::Browser
                    )
                ) && cmd["op"] == "edit_plugin_device"
                    && matches!(cmd["action"].as_str(), Some("add" | "replace"))
                    && cmd["fingerprint"].is_string()
            })
            .cloned();
    }

    fn track(&mut self, cmd: &Value, desktop: &Desktop) -> Option<u64> {
        // Let an explicit window or host command supersede a pending automatic one.
        if matches!(
            cmd["op"].as_str(),
            Some("undo" | "redo" | "new_from_template")
        ) {
            self.panel_edit = None;
            self.edits.clear();
            self.discard(|_| true);
            self.monitor = None;
        } else if matches!(
            cmd["op"].as_str(),
            Some("control_plugin_host" | "control_plugin_editor" | "edit_plugin_device")
        ) {
            self.discard(|j| cmd["instance"] == j.device.instance_id);
        }
        let request = self.panel_edit.take()?;
        if !desktop.auto_start_plugins || request != *cmd {
            return None;
        }
        self.serial += 1;
        self.edits.insert(
            self.serial,
            Placement {
                trace: timeline::intent(
                    desktop.auto_open_plugin_editors && request["action"] == "add",
                    Stage::AddIntent,
                ),
                request,
                window: desktop
                    .auto_open_plugin_editors
                    .then(|| Window::new(self.serial)),
                state: PlacementState::Pending(Instant::now()),
            },
        );
        Some(self.serial)
    }

    pub(super) fn edited(&mut self, ticket: u64, doc: Option<&Document>, reply: &Value) {
        let Some(edit) = self.edits.get(&ticket) else {
            return;
        };
        if matches!(
            edit.state,
            PlacementState::Rejected(_) | PlacementState::Retry
        ) {
            return;
        }
        if reply["ok"] == false
            && edit.window.is_some()
            && doc.is_some_and(|d| {
                d.error.is_none() && d.project.is_some() && edit.request["revision"] == d.revision
            })
        {
            self.reject_placement(
                ticket,
                reply["error"].as_str().unwrap_or_default().to_owned(),
            );
            return;
        }
        let Placement {
            trace,
            request,
            mut window,
            ..
        } = self.edits.remove(&ticket).unwrap();
        let result = &reply["result"];
        let (Some(doc), Some(id), Some(revision)) = (
            doc,
            result["instance_id"].as_str(),
            result["revision"].as_u64(),
        ) else {
            return;
        };
        // The network worker delivers the command reply before its next sync.
        // Replace allocates a fresh ID too. Never infer it from a slot or a diff.
        if reply["ok"] != true
            || result["changed"] != true
            || result["preview"] != false
            || doc.error.is_some()
            || doc.project.is_none()
            || request["revision"] != doc.revision
            || doc.revision.checked_add(1) != Some(revision)
            || request["new_instance"].as_str().is_some_and(|s| s != id)
            || device(doc, id).is_some()
        {
            return;
        }
        let Some(format) = request["format"]
            .as_str()
            .map_or(Some(PluginFormat::default()), PluginFormat::from_key)
        else {
            return;
        };
        if let Ok(added) = PluginDevice::new(
            format,
            id.to_owned(),
            request["class_id"].as_str().unwrap_or_default(),
            request["fingerprint"].as_str(),
            false,
        ) {
            // The reply can beat the first frame and the changed snapshot.
            if let Some(window) = &mut window {
                window.remember_track(doc, &request);
            }
            // A restart decision belongs to one revision, including while its
            // status check or command is in flight. Never clear and reuse its ticket.
            self.discard(|j| j.revision == doc.revision && j.recovery != Recovery::Retry);
            // Only our own adjacent successful placement may carry an earlier
            // intent forward. The following snapshot must still match its
            // file, project and full device identity. Discard old read tickets.
            for pending in self
                .jobs
                .iter_mut()
                .chain(self.failed.iter_mut().map(|(j, _)| j))
                .chain(&mut self.ready)
            {
                if pending.revision == doc.revision
                    && device(doc, &pending.device.instance_id) == Some(&pending.device)
                {
                    pending.revision = revision;
                    if pending.ticket.is_some() && matches!(pending.step, Step::Discover) {
                        pending.step = Step::Discovering;
                    }
                    pending.step = match pending.step {
                        Step::Waiting { started: true } => Step::Starting,
                        Step::Waiting { started: false } => Step::Inspect,
                        Step::Start if pending.ticket.is_some() => Step::Starting,
                        Step::Start
                        | Step::Show { .. }
                        | Step::Opening { .. }
                        | Step::Preparing { .. } => Step::Inspect,
                        step => step,
                    };
                    pending.ticket = None;
                    pending.watch = None;
                }
            }
            self.enqueue(doc, revision, added, window, false, trace);
        }
    }

    fn manual(&mut self, doc: &Document, device: PluginDevice, external: bool) {
        if self.failed.iter().any(|(j, _)| j.device == device)
            || self.ready.iter().any(|j| j.device == device)
        {
            return;
        }
        self.serial += 1;
        self.enqueue(
            doc,
            doc.revision,
            device,
            Some(Window::new(self.serial)),
            external,
            timeline::intent(!external, Stage::OpenIntent),
        );
    }

    fn enqueue(
        &mut self,
        doc: &Document,
        revision: u64,
        device: PluginDevice,
        window: Option<Window>,
        external: bool,
        trace: Trace,
    ) {
        let Some(project) = &doc.project else { return };
        if let Some(job) = self
            .jobs
            .iter_mut()
            .find(|j| j.revision == revision && j.device == device)
        {
            if job.window.is_none() {
                job.window = window;
                job.external = external;
                job.traced_start = false;
                job.trace = trace;
                job.trace.mark(Stage::JobQueued);
            } else {
                trace.mark(Stage::Cancelled);
            }
            return;
        }
        let now = Instant::now();
        trace.mark(Stage::JobQueued);
        self.jobs.push_back(Job {
            traced_start: false,
            trace,
            file: doc.file.clone(),
            project: project.id.clone(),
            revision,
            device,
            window,
            external,
            generation: None,
            open_ticket: None,
            #[cfg(all(windows, target_arch = "x86_64"))]
            startup: Value::Null,
            recovery: Recovery::Retry,
            catalog: if revision == doc.revision {
                CatalogCheck::Manual
            } else {
                CatalogCheck::Placed
            },
            step: Step::Inspect,
            ticket: None,
            watch: None,
            due: now,
            backoff: Duration::ZERO,
            deadline: None,
        });
    }

    pub(super) fn snapshot(&mut self, doc: &Document) {
        // A successful edit's response precedes the changed document on this
        // connection. Any unanswered edit still refers to the previous document.
        self.edits.clear();
        self.discard(|j| !j.matches(doc));
    }

    fn next(&mut self, doc: &Document, now: Instant) -> Option<(u64, Value)> {
        let job = self.jobs.front_mut()?;
        if job.revision != doc.revision || job.ticket.is_some() || now < job.due {
            return None;
        }
        if job.step.recovering() && !job.matches(doc) {
            job.trace.mark(Stage::Cancelled);
            self.jobs.pop_front();
            return None;
        }
        self.serial += 1;
        job.deadline.get_or_insert(now + TIMEOUT);
        job.ticket = Some(self.serial);
        if matches!(job.step, Step::Show { .. }) {
            job.open_ticket = Some(self.serial);
        }
        let request = job.request();
        if matches!(job.step, Step::Start | Step::Show { .. }) {
            job.watch = events::Watch::request(&request, now);
        }
        Some((self.serial, request))
    }

    fn expired(&self, now: Instant) -> bool {
        self.jobs
            .front()
            .and_then(|j| j.deadline)
            .is_some_and(|end| now >= end)
    }

    fn receive(
        &mut self,
        ticket: u64,
        op: &str,
        reply: &Value,
        zh: bool,
    ) -> Result<Progress, String> {
        self.receive_at(ticket, op, reply, zh, Instant::now())
    }

    fn receive_at(
        &mut self,
        ticket: u64,
        op: &str,
        reply: &Value,
        zh: bool,
        now: Instant,
    ) -> Result<Progress, String> {
        let Some(job) = self
            .jobs
            .front()
            .filter(|j| j.ticket == Some(ticket) && j.step.op() == op)
        else {
            return Ok(Progress::Ignored);
        };
        if self.expired(now) {
            let error = tr(zh, TIMED_OUT);
            self.fail_front(&error, None);
            return Err(error);
        }
        let progress = job.advance(reply, zh);
        if let Ok(Progress::Next(step)) = progress {
            let job = self.jobs.front_mut().unwrap();
            #[cfg(all(windows, target_arch = "x86_64"))]
            if step == Step::Discover {
                // Bind this ticket to the verified list that authorized the lookup.
                let Some(request) = crate::plugins::device_startup(reply) else {
                    let message = format!("{} · {}", job.device.instance_id, tr(zh, NOT_FOUND));
                    self.fail_front(&message, Some(reply));
                    return Err(message);
                };
                job.startup = request;
            }
            job.ticket = None;
            // A busy start was never admitted. Reuse a concurrent host first,
            // then recheck the pin without initiating discovery for a placement.
            if matches!(
                (job.step, step),
                (Step::Start, Step::Waiting { started: false })
            ) && job.catalog == CatalogCheck::Placed
            {
                job.catalog = CatalogCheck::Refresh;
            }
            if job.traced_start
                && matches!(job.step, Step::Start)
                && matches!(step, Step::Waiting { started: true } | Step::Show { .. })
            {
                job.trace.mark(Stage::StartAccepted);
            }
            // Only a real phase transition starts a new budget. Repeated status
            // replies must never keep an unresponsive operation alive forever.
            if matches!(
                (job.step, step),
                (Step::Start, Step::Waiting { started: true })
                    | (Step::Restart { .. }, Step::Restarting)
                    | (Step::Show { .. }, Step::Opening { .. })
                    | (Step::Opening { .. }, Step::Preparing { .. })
            ) {
                job.deadline = None;
            }
            if let Step::Show { generation } = step {
                job.generation = Some(generation);
            }
            job.backoff = step.delay(job.step, job.backoff);
            job.due = now + job.backoff;
            job.update_watch(step, reply, now);
            job.step = step;
        } else if let Err(error) = &progress {
            self.fail_front(error, Some(reply));
        } else if matches!(progress, Ok(Progress::Open { native: true, .. })) {
            job.trace.mark(Stage::EditorReady);
            // Launch polling runs before Wrapper placement on the same
            // connection. Keep an overdue background host page behind it.
            self.next_check = self.next_check.max(Some(now + POLL));
            self.ready.push(self.jobs.pop_front().unwrap());
        } else if let Some(job) = self.jobs.pop_front() {
            job.trace.mark(Stage::Cancelled);
            if matches!(progress, Ok(Progress::Done)) {
                self.cancellations.extend(job.cancel());
            }
        }
        progress
    }
}

impl Step {
    // Short operations often finish in one frame. Back off while a vendor
    // constructor is busy, and start fresh when the next phase begins.
    fn delay(self, previous: Self, last: Duration) -> Duration {
        let (first, limit) = match self {
            Self::Waiting { .. } | Self::Opening { .. } | Self::Preparing { .. } => {
                (FIRST_POLL, Duration::from_millis(100))
            }
            Self::Discovering | Self::Restarting => (Duration::from_millis(64), POLL),
            _ => return Duration::ZERO,
        };
        if self == previous {
            last.saturating_mul(2).clamp(first, limit)
        } else {
            first
        }
    }

    fn op(self) -> &'static str {
        match self {
            Self::Inspect
            | Self::Starting
            | Self::LostEditor
            | Self::CheckRestart
            | Self::Restarting => "list_plugin_hosts",
            Self::Catalog | Self::Discovering => "list_plugins",
            Self::Discover => "discover_plugins",
            Self::Start | Self::Restart { .. } => "control_plugin_host",
            Self::Show { .. } => "control_plugin_editor",
            Self::Waiting { .. } | Self::Opening { .. } | Self::Preparing { .. } => {
                "list_plugin_editors"
            }
        }
    }
}

impl Job {
    fn request(&self) -> Value {
        let op = self.step.op();
        let id = &self.device.instance_id;
        match self.step {
            #[cfg(all(windows, target_arch = "x86_64"))]
            Step::Discover => self.startup.clone(),
            // An ordinary chain start could also run unrelated adjacent devices.
            Step::Start => {
                json!({"op":op,"action":"start","instance":id,"revision":self.revision,"isolated":true})
            }
            Step::Restart { generation } => {
                json!({"op":op,"action":"restart","instance":id,"revision":self.revision,"generation":generation})
            }
            Step::Show { generation } => {
                let mut command = json!({"op":op,"action":"open",
                "instance":id,"revision":self.revision,"generation":generation});
                if let Some(ticket) = self.open_ticket {
                    command[if self.external {
                        "external_ticket"
                    } else {
                        "embed_ticket"
                    }] = json!(ticket);
                }
                command
            }
            _ => json!({"op":op}),
        }
    }

    fn advance(&self, reply: &Value, zh: bool) -> Result<Progress, String> {
        use Progress::{Done, Next};
        let id = self.device.instance_id.as_str();
        let result = &reply["result"];
        let open = |generation, native| Progress::Open {
            instance: id.to_owned(),
            generation,
            native,
        };
        let error = |key: &str, detail: &Value| {
            let mut message = format!("{id} · {}", tr(zh, key));
            if let Some(reason) = detail.as_str() {
                message.push_str(&format!(" {}", tr(zh, reason)));
            }
            message
        };
        if !self.device.format.can_add() {
            return Err(error(
                "Audio Units are available only on macOS arm64. This device is preserved offline.",
                &Value::Null,
            ));
        }
        // An explicit open can request one catalog restore. Polls only read it.
        if matches!(
            self.step,
            Step::Catalog | Step::Discover | Step::Discovering
        ) {
            let missing = if self.device.format.is_audio_unit() {
                crate::plugins::AU_SCAN
            } else {
                NOT_FOUND
            };
            if reply["code"] == "busy" || (reply["ok"] == true && result["busy"] == true) {
                return Ok(Next(Step::Discovering));
            }
            if reply["ok"] != true {
                return Err(error(missing, &reply["error"]));
            }
            if matches!(self.step, Step::Catalog)
                && result["discovered"] == false
                && result["error"].is_null()
            {
                return Ok(Next(Step::Discover));
            }
            if result["discovered"] != true || result["error"].is_string() {
                return Err(error(missing, &result["error"]));
            }
            // A duplicate class may be hidden from the picker. The engine
            // rechecks the exact original module and class before launch.
            let mut module_error = None;
            for m in result["modules"].as_array().into_iter().flatten() {
                if m["format"] != self.device.format.key()
                    || m["fingerprint"] != self.device.fingerprint.as_deref().unwrap_or_default()
                {
                    continue;
                }
                if self.device.format.is_audio_unit()
                    && (!matches!(m["source"].as_str(), Some("factory" | "cache"))
                        || m["scan"]["outcome"] != "success"
                        || !m["error"].is_null())
                {
                    return Err(error(crate::plugins::AU_SCAN, &m["error"]));
                }
                if !m["error"].is_null() {
                    module_error = module_error.or_else(|| m["error"].as_str());
                    continue;
                }
                if m["classes"]
                    .as_array()
                    .is_some_and(|classes| classes.iter().any(|c| c["cid"] == self.device.class_id))
                    || m["duplicates"]
                        .as_array()
                        .is_some_and(|ids| ids.iter().any(|c| c == &self.device.class_id))
                {
                    return Ok(Next(Step::Start));
                }
            }
            return Err(error(module_error.unwrap_or(missing), &Value::Null));
        }
        if reply["ok"] != true {
            if matches!(self.step, Step::Restart { .. }) {
                return Err(error("Could not restart the plug-in.", &reply["error"]));
            }
            if matches!(
                self.step,
                Step::LostEditor | Step::CheckRestart | Step::Restarting
            ) {
                return Err(error(FAILED, &reply["error"]));
            }
            if matches!(self.step, Step::Start) && reply["code"] == "busy" {
                return Ok(Next(Step::Waiting { started: false }));
            }
            if reply["code"] == "conflict" {
                return Ok(Done);
            }
            let reason = if self.generation.is_some() {
                match reply["code"].as_str() {
                    Some("busy") => EDITOR_BUSY,
                    Some("unsupported") => NO_EDITOR,
                    _ => EDITOR_FAILED,
                }
            } else {
                FAILED
            };
            return Err(error(reason, &reply["error"]));
        }
        if result["revision"] != self.revision {
            return Ok(Done);
        }
        match self.step {
            Step::Restart { .. } => return Ok(Next(Step::Restarting)),
            Step::Restarting if result["busy"] == true => return Ok(Next(self.step)),
            Step::Waiting { started } => {
                // Busy is only a wake-up signal. Always re-read the host to
                // verify the instance, fingerprint, generation and capability.
                if result["project_id"] != self.project || !result["busy"].is_boolean() {
                    return Ok(Done);
                }
                if result["busy"] == true && result["editors"][id].is_null() {
                    return Ok(Next(self.step));
                }
                return Ok(Next(if started {
                    Step::Starting
                } else {
                    Step::Inspect
                }));
            }
            Step::Show { generation } => {
                if result["instance"] != id
                    || result["generation"] != generation
                    || !result["pending"].is_boolean()
                {
                    return Ok(Done);
                }
                // An open acknowledgement alone does not prove the view exists.
                return Ok(Next(Step::Opening { generation }));
            }
            Step::Opening { generation } | Step::Preparing { generation } => {
                let view = &result["editors"][id];
                if result["project_id"] != self.project {
                    return Ok(Done);
                }
                if view.is_null() {
                    // The small editor page omits failed groups. Read their
                    // retained cause once, without opening a replacement.
                    return Ok(Next(Step::LostEditor));
                }
                if view["generation"] != generation {
                    return Ok(Done);
                }
                if view["error"].is_string() {
                    return Err(error(EDITOR_FAILED, &view["error"]));
                }
                if view["pending"] == true {
                    return Ok(Next(self.step));
                }
                if view["pending"] != false || view["editor_open"] != true {
                    return Err(error(EDITOR_FAILED, &Value::Null));
                }
                if !self.external && !crate::wrapper::loading::measured(view) {
                    return Ok(Next(Step::Preparing { generation }));
                }
                return Ok(open(generation, true));
            }
            _ => {}
        }
        if self.step == Step::CheckRestart
            && let Recovery::Restart { generation, .. } = self.recovery
            && self.recovery == self.host_recovery(result)
        {
            return Ok(Next(Step::Restart { generation }));
        }
        if let Some(group) = self.failed_group(result) {
            let cause = group_failure(&self.device, result, group, zh);
            if self.step == Step::Restarting && result["error_kind"] == "approval_denied" {
                return Err(format!(
                    "{} · {cause}",
                    tr(zh, "Local plugin permission was not granted")
                ));
            }
            let hint = match self.host_recovery(result) {
                Recovery::Restart { .. } | Recovery::Check(_) if self.window.is_some() => {
                    if self.step == Step::Restarting {
                        "Could not restart the plug-in."
                    } else {
                        "Could not open the plug-in."
                    }
                }
                _ => FAILED,
            };
            return Err(format!("{cause} · {}", tr(zh, hint)));
        }
        if self.stopping(result) {
            return Err(error(recovery::WAIT, &Value::Null));
        }
        if self.step == Step::CheckRestart {
            return Err(error(
                "The host changed. Check its status before restarting.",
                &Value::Null,
            ));
        }
        if self.step == Step::LostEditor {
            return Err(error(FAILED, &Value::Null));
        }
        for host in result["hosts"].as_array().into_iter().flatten() {
            let Some((slot, row)) = host["instances"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
                .find(|(_, row)| row["instance"] == id)
            else {
                continue;
            };
            if self.window.is_none()
                || result["available"] != true
                || row["format"] != self.device.format.key()
                || row["class_id"] != self.device.class_id
                || row["fingerprint"] != self.device.fingerprint.as_deref().unwrap_or_default()
            {
                return Ok(Done);
            }
            let (Some(generation), Some(supported), Some(focus)) = (
                host["generation"].as_u64(),
                row["editor_supported"].as_bool(),
                row["editor_open"].as_bool(),
            ) else {
                return Ok(Done);
            };
            // Restart acknowledges a request, with no replacement generation
            // bound to it. A status page can inform the user, never open it.
            if self.step == Step::Restarting {
                if result["busy"] == false
                    && Some(generation) != self.generation
                    && let Recovery::Restart { track, .. } = &self.recovery
                    && host["track"] == *track
                {
                    return Ok(Progress::Running);
                }
                return Ok(Done);
            }
            if self
                .generation
                .is_some_and(|expected| expected != generation)
            {
                return Ok(Done);
            }
            if self.open_ticket.is_some() {
                // A second placement changed the revision during this open.
                // Refresh the host cache and resume observing our original ticket.
                return Ok(Next(Step::Opening { generation }));
            }
            return Ok(
                match (supported && !self.device.format.is_audio_unit(), focus) {
                    (true, true) => Progress::Focus {
                        instance: id.to_owned(),
                        generation,
                    },
                    (true, false) => {
                        let stage = if row["state_version"].is_u64() {
                            Stage::SavedHostReady
                        } else {
                            Stage::HostReady
                        };
                        self.trace.slot(slot).value(stage, generation);
                        Next(Step::Show { generation })
                    }
                    (false, false) => open(generation, false),
                    (false, true) => Done,
                },
            );
        }
        if result["busy"] == true {
            return Ok(Next(Step::Waiting {
                started: !matches!(self.step, Step::Inspect),
            }));
        }
        if result["busy"] != false || !result["hosts"].is_array() || !result["failed"].is_array() {
            return Err(error(FAILED, &result["error"]));
        }
        if self.generation.is_some() || !matches!(self.step, Step::Inspect) {
            if self.device.format.key() == "vst3"
                && let Some(detail) = crate::plugins::diagnostic::detail(
                    &result["diagnostics"],
                    id,
                    self.generation,
                    &self.device.class_id,
                    self.device.fingerprint.as_deref(),
                    zh,
                )
            {
                return Err(detail);
            }
            // A known generation cannot inherit a later group's global error.
            return Err(error(
                FAILED,
                if self.generation.is_some() {
                    &Value::Null
                } else {
                    &result["error"]
                },
            ));
        }
        let format = self.device.format.key();
        if result["available"] != true || result["formats"][format] != true {
            let reason = if self.device.format.is_audio_unit() {
                "Audio Units require the macOS arm64 host."
            } else if format == "vst3" {
                "VST3 host unavailable. Check the Windows x64 bridge."
            } else {
                "Plug-in host unavailable."
            };
            return Err(error(reason, &result["format_diagnostics"][format]));
        }
        Ok(Next(match self.catalog {
            CatalogCheck::Placed if self.device.format.is_audio_unit() => Step::Catalog,
            CatalogCheck::Placed => Step::Start,
            CatalogCheck::Refresh => Step::Discovering,
            CatalogCheck::Manual => Step::Catalog,
        }))
    }
}
