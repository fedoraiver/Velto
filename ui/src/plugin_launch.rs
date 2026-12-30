//! One-shot, window-local intents. Project snapshots can invalidate an intent,
//! but only a matching placement reply or an explicit double-click creates one.
use crate::{Desktop, Document, Panel, Remote, Studio, tr};
use egui::{Context, Id};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::{Duration, Instant},
};
use velto_protocol::plugins::{PluginDevice, PluginFormat};

#[cfg(test)]
mod tests;

const POLL: Duration = Duration::from_millis(200);
// Allow one full engine deadline per phase plus a status round trip.
const TIMEOUT: Duration =
    velto_protocol::plugins::PLUGIN_LOAD_TIMEOUT.saturating_add(Duration::from_secs(10));
const FAILED: &str = "Host failed. Reload the plug-in in Inspector → Plug-in devices.";
const EDITOR_BUSY: &str =
    "An editor request is already pending. Wait for it to finish before trying again.";
pub(super) const EDITOR_FAILED: &str = "The editor request failed. Check the plug-in in Inspector.";
const NOT_FOUND: &str =
    "The saved plug-in was not found. Check the folders and scan its factory in Settings.";
const NO_EDITOR: &str = "No native editor is available. Use the parameter controls in Inspector.";

#[derive(Default)]
pub(super) struct Launches {
    panel_edit: Option<Value>,
    serial: u64,
    edits: HashMap<u64, Placement>,
    jobs: VecDeque<Job>,
    monitor: Option<(u64, u64)>,
    next_check: Option<Instant>,
    reported: HashSet<(u64, String)>,
}

struct Placement {
    request: Value,
    open: bool,
}

struct Job {
    file: String,
    project: String,
    revision: u64,
    device: PluginDevice,
    open: bool,
    check_catalog: bool,
    step: Step,
    ticket: Option<u64>,
    due: Instant,
    deadline: Option<Instant>,
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Inspect,
    Catalog,
    Discover,
    Discovering,
    Start,
    Starting,
    Show { generation: u64 },
    Opening { generation: u64 },
}

#[derive(Debug)]
enum Progress {
    Ignored,
    Next(Step),
    Done,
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
        track_drop: Option<u64>,
    ) -> Result<(), String> {
        use crate::remote::CommandTicket;
        let launches = &mut self.plugin_launches;
        let placement = launches.track(&cmd, &self.desktop);
        let ticket = track_drop
            .map(CommandTicket::TrackDrop)
            .or_else(|| placement.map(CommandTicket::Placement));
        let sent = remote.send_from(cmd, Some(self.notifications.command_origin), ticket);
        if sent.is_ok() {
            self.grid_history.sent();
        } else if let Some(ticket) = track_drop {
            self.canvas.reject_track_drop(ticket);
        } else if let Some(ticket) = placement {
            launches.edits.remove(&ticket);
        }
        sent
    }

    pub(super) fn open_plugin_from_panel(&mut self, ctx: &Context, doc: &Document) {
        let intent = ctx.data_mut(|d| d.remove_temp::<(u64, String)>(Id::new("velto-open-plugin")));
        if self.offline.is_none()
            && let Some((revision, id)) = intent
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
            } else {
                self.plugin_launches
                    .enqueue(doc, revision, device.clone(), true);
            }
        }
    }

    pub(super) fn poll_plugin_launches(&mut self, remote: &Remote) {
        let Some(doc) = self.doc.as_deref() else {
            return;
        };
        let now = Instant::now();
        let launches = &mut self.plugin_launches;
        if launches
            .jobs
            .front()
            .and_then(|j| j.deadline)
            .is_some_and(|end| now >= end)
        {
            launches.jobs.pop_front();
            self.fail(tr(
                self.settings.zh,
                "Plug-in request timed out. Check the host in Inspector → Plug-in devices.",
            ));
        } else if let Some((ticket, request)) = launches.next(doc, now) {
            if let Err(error) = remote.plugin_status(request, Some(ticket)) {
                launches.jobs.pop_front();
                self.fail(error);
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
                if let Some(problem) = self.plugin_launches.new_failures(doc, reply) {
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
            "list_plugin_devices"
                if current
                    .and_then(|doc| doc.project.as_ref())
                    .is_some_and(|project| reply["result"]["project_id"] == project.id) =>
            {
                plugins.observe_wrapper_editors(reply);
            }
            "control_plugin_host" if current.is_some() => plugins.receive(op, reply),
            "control_plugin_editor" | "list_plugins" | "discover_plugins" if progress.is_ok() => {
                plugins.receive(op, reply);
            }
            _ => {}
        }
        match progress {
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
                native,
            }) if current.is_some_and(|doc| {
                !plugins.wrapper_hosts_known(doc.revision)
                    || plugins
                        .wrapper_host(doc.revision, &instance)
                        .is_some_and(|(group, _)| group["generation"] == generation)
            }) =>
            {
                self.wrapper.open(&instance, generation, native);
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

impl Launches {
    pub(super) fn cancel_editor(&mut self, instance: &str) {
        self.jobs.retain(|j| j.device.instance_id != instance);
    }

    pub(super) fn clear(&mut self) {
        self.panel_edit = None;
        self.edits.clear();
        self.jobs.clear();
        self.monitor = None;
        self.next_check = None;
        self.reported.clear();
    }

    // The Inspector can be closed while a worker is running. Only read status,
    // and never retry a failed generation or open a view as a side effect.
    fn monitor_request(&mut self, doc: &Document, now: Instant) -> Option<u64> {
        if self.monitor.is_some()
            || !self.jobs.is_empty()
            || !self.edits.is_empty()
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

    fn new_failures(&mut self, doc: &Document, reply: &Value) -> Option<String> {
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
                if device(doc, id).is_some() {
                    let key = (generation, id.to_owned());
                    if !self.reported.contains(&key) {
                        names.push(id);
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
            self.jobs.clear();
            self.monitor = None;
        } else if matches!(
            cmd["op"].as_str(),
            Some("control_plugin_host" | "control_plugin_editor" | "edit_plugin_device")
        ) {
            self.jobs
                .retain(|j| cmd["instance"] != j.device.instance_id);
        }
        let request = self.panel_edit.take()?;
        if !desktop.auto_start_plugins || request != *cmd {
            return None;
        }
        self.serial += 1;
        self.edits.insert(
            self.serial,
            Placement {
                request,
                open: desktop.auto_open_plugin_editors,
            },
        );
        Some(self.serial)
    }

    pub(super) fn edited(&mut self, ticket: u64, doc: Option<&Document>, reply: &Value) {
        let Some(Placement { request, open }) = self.edits.remove(&ticket) else {
            return;
        };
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
            // Only our own adjacent successful placement may carry an earlier
            // intent forward. The following snapshot must still match its
            // file, project and full device identity. Discard old read tickets.
            for pending in &mut self.jobs {
                if pending.revision == doc.revision
                    && device(doc, &pending.device.instance_id) == Some(&pending.device)
                {
                    pending.revision = revision;
                    if pending.ticket.is_some() && matches!(pending.step, Step::Discover) {
                        pending.step = Step::Discovering;
                    }
                    pending.ticket = None;
                    if matches!(pending.step, Step::Start | Step::Show { .. }) {
                        pending.step = Step::Inspect;
                    }
                }
            }
            self.enqueue(doc, revision, added, open);
        }
    }

    fn enqueue(&mut self, doc: &Document, revision: u64, device: PluginDevice, open: bool) {
        let Some(project) = &doc.project else { return };
        if let Some(job) = self
            .jobs
            .iter_mut()
            .find(|j| j.revision == revision && j.device == device)
        {
            job.open |= open;
            return;
        }
        let now = Instant::now();
        self.jobs.push_back(Job {
            file: doc.file.clone(),
            project: project.id.clone(),
            revision,
            device,
            open,
            check_catalog: revision == doc.revision,
            step: Step::Inspect,
            ticket: None,
            due: now,
            deadline: None,
        });
    }

    pub(super) fn snapshot(&mut self, doc: &Document) {
        // A successful edit's response precedes the changed document on this
        // connection. Any unanswered edit still refers to the previous document.
        self.edits.clear();
        self.jobs.retain(|j| {
            j.revision == doc.revision
                && j.file == doc.file
                && doc.project.as_ref().is_some_and(|p| p.id == j.project)
                && device(doc, &j.device.instance_id) == Some(&j.device)
        });
    }

    fn next(&mut self, doc: &Document, now: Instant) -> Option<(u64, Value)> {
        let job = self.jobs.front_mut()?;
        if job.revision != doc.revision || job.ticket.is_some() || now < job.due {
            return None;
        }
        self.serial += 1;
        job.deadline.get_or_insert(now + TIMEOUT);
        job.ticket = Some(self.serial);
        Some((self.serial, job.request()))
    }

    fn receive(
        &mut self,
        ticket: u64,
        op: &str,
        reply: &Value,
        zh: bool,
    ) -> Result<Progress, String> {
        let Some(job) = self
            .jobs
            .front()
            .filter(|j| j.ticket == Some(ticket) && j.step.op() == op)
        else {
            return Ok(Progress::Ignored);
        };
        let progress = job.advance(reply, zh);
        if let Ok(Progress::Next(step)) = progress {
            let job = self.jobs.front_mut().unwrap();
            job.ticket = None;
            // Only a real phase transition starts a new budget. Repeated status
            // replies must never keep an unresponsive operation alive forever.
            if matches!(
                (job.step, step),
                (Step::Start, Step::Starting) | (Step::Show { .. }, Step::Opening { .. })
            ) {
                job.deadline = None;
            }
            job.step = step;
            job.due = Instant::now()
                + match step {
                    Step::Inspect | Step::Discovering | Step::Starting | Step::Opening { .. } => {
                        POLL
                    }
                    _ => Duration::ZERO,
                };
        } else {
            self.jobs.pop_front();
        }
        progress
    }
}

impl Step {
    fn op(self) -> &'static str {
        match self {
            Self::Inspect | Self::Starting => "list_plugin_hosts",
            Self::Catalog | Self::Discovering => "list_plugins",
            Self::Discover => "discover_plugins",
            Self::Start => "control_plugin_host",
            Self::Show { .. } => "control_plugin_editor",
            Self::Opening { .. } => "list_plugin_devices",
        }
    }
}

impl Job {
    fn request(&self) -> Value {
        let op = self.step.op();
        let id = &self.device.instance_id;
        match self.step {
            // An ordinary chain start could also run unrelated adjacent devices.
            Step::Start => {
                json!({"op":op,"action":"start","instance":id,"revision":self.revision,"isolated":true})
            }
            Step::Show { generation } => {
                json!({"op":op,"action":"open",
                "instance":id,"revision":self.revision,"generation":generation})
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
                message.push_str(&format!(" {reason}"));
            }
            message
        };
        // After an engine restart the in-memory catalog is empty. Rebuild it
        // only for an explicit open of a stopped device, never on project load.
        if matches!(
            self.step,
            Step::Catalog | Step::Discover | Step::Discovering
        ) {
            if reply["code"] == "busy" || (reply["ok"] == true && result["busy"] == true) {
                return Ok(Next(Step::Discovering));
            }
            if reply["ok"] != true {
                return Err(error(NOT_FOUND, &reply["error"]));
            }
            if matches!(self.step, Step::Catalog) && result["discovered"] == false {
                return Ok(Next(Step::Discover));
            }
            if result["discovered"] != true || result["error"].is_string() {
                return Err(error(NOT_FOUND, &result["error"]));
            }
            // A duplicate class may be hidden from the picker. The engine
            // rechecks the exact original module and class before launch.
            let matched = result["modules"].as_array().into_iter().flatten().any(|m| {
                m["error"].is_null()
                    && m["format"] == self.device.format.key()
                    && m["fingerprint"] == self.device.fingerprint.as_deref().unwrap_or_default()
                    && (m["classes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|c| c["cid"] == self.device.class_id)
                        || m["duplicates"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .any(|c| c == &self.device.class_id))
            });
            return if matched {
                Ok(Next(Step::Start))
            } else {
                Err(error(NOT_FOUND, &Value::Null))
            };
        }
        if reply["ok"] != true {
            if matches!(self.step, Step::Start) && reply["code"] == "busy" {
                return Ok(Next(Step::Inspect));
            }
            if reply["code"] == "conflict" {
                return Ok(Done);
            }
            let reason = match self.step {
                Step::Show { .. } | Step::Opening { .. } if reply["code"] == "busy" => EDITOR_BUSY,
                Step::Show { .. } | Step::Opening { .. } if reply["code"] == "unsupported" => {
                    NO_EDITOR
                }
                Step::Show { .. } | Step::Opening { .. } => EDITOR_FAILED,
                _ => FAILED,
            };
            return Err(error(reason, &reply["error"]));
        }
        if result["revision"] != self.revision {
            return Ok(Done);
        }
        match self.step {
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
            Step::Opening { generation } => {
                let view = &result["editors"][id];
                if result["project_id"] != self.project {
                    return Ok(Done);
                }
                if view.is_null() {
                    return Err(error(FAILED, &Value::Null));
                }
                if view["generation"] != generation {
                    return Ok(Done);
                }
                if view["error"].is_string() {
                    return Err(error(EDITOR_FAILED, &view["error"]));
                }
                return Ok(if view["pending"] == true {
                    Next(self.step)
                } else if view["pending"] == false && view["editor_open"] == true {
                    open(generation, true)
                } else {
                    Done
                });
            }
            _ => {}
        }
        for host in result["hosts"].as_array().into_iter().flatten() {
            let Some(row) = host["instances"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|row| row["instance"] == id)
            else {
                continue;
            };
            if !self.open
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
            return Ok(match (supported, focus) {
                (true, true) => Progress::Focus {
                    instance: id.to_owned(),
                    generation,
                },
                (true, false) => Next(Step::Show { generation }),
                (false, false) => open(generation, false),
                (false, true) => Done,
            });
        }
        if result["busy"] == true {
            return Ok(Next(if matches!(self.step, Step::Inspect) {
                Step::Inspect
            } else {
                Step::Starting
            }));
        }
        if result["busy"] != false || !result["hosts"].is_array() || !result["failed"].is_array() {
            return Err(error(FAILED, &result["error"]));
        }
        if !matches!(self.step, Step::Inspect)
            || result["failed"].as_array().into_iter().flatten().any(|g| {
                g["instances"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|i| i == id)
            })
        {
            return Err(error(FAILED, &result["error"]));
        }
        let format = self.device.format.key();
        if result["available"] != true || result["formats"][format] != true {
            let reason = if format == "vst3" {
                "VST3 host unavailable. Check the Windows x64 bridge."
            } else {
                "Plug-in host unavailable."
            };
            return Err(error(reason, &result["format_diagnostics"][format]));
        }
        Ok(Next(if self.check_catalog {
            Step::Catalog
        } else {
            Step::Start
        }))
    }
}
