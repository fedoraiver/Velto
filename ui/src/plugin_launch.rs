//! One-shot, window-local intents. Project snapshots can invalidate an intent,
//! but only a matching placement reply or an explicit double-click creates one.
use crate::{Desktop, Document, Panel, Remote, Studio, tr};
use egui::{Context, Id};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};
use velto_protocol::plugins::{PluginDevice, PluginFormat};

#[cfg(test)]
mod tests;

const POLL: Duration = Duration::from_millis(200);
const TIMEOUT: Duration = Duration::from_secs(60);
const FAILED: &str = "Host failed. Reload the plug-in in Inspector → Plug-in devices.";
const NO_EDITOR: &str = "No native editor is available. Use the parameter controls in Inspector.";

#[derive(Default)]
pub(super) struct Launches {
    panel_edit: Option<Value>,
    serial: u64,
    edits: HashMap<u64, Placement>,
    jobs: VecDeque<Job>,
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
    step: Step,
    ticket: Option<u64>,
    due: Instant,
    deadline: Instant,
}

#[derive(Clone, Copy)]
enum Step {
    Inspect,
    Start,
    Starting,
    Show { generation: u64, focus: bool },
    Opening { generation: u64 },
}

impl Studio {
    pub(super) fn send_ui_command(&mut self, remote: &Remote, cmd: Value) -> Result<(), String> {
        let launches = &mut self.plugin_launches;
        if let Some(ticket) = launches.track(&cmd, &self.desktop) {
            if let Err(error) = remote.plugin_status(cmd, Some(ticket)) {
                launches.edits.remove(&ticket);
                return Err(error);
            }
            return Ok(());
        }
        remote.send(cmd)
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
        if launches.jobs.front().is_some_and(|j| now >= j.deadline) {
            launches.jobs.pop_front();
            self.fail(tr(
                self.settings.zh,
                "Plug-in request timed out. Check the host in Inspector → Plug-in devices.",
            ));
        } else if let Some((ticket, request)) = launches.next(doc, now)
            && let Err(error) = remote.plugin_status(request, Some(ticket))
        {
            launches.jobs.pop_front();
            self.fail(error);
        }
    }

    pub(super) fn plugin_launch_reply(&mut self, ticket: u64, op: &str, reply: &Value) {
        match self
            .plugin_launches
            .receive(ticket, op, reply, self.settings.zh)
        {
            Ok(true) if matches!(op, "control_plugin_host" | "control_plugin_editor") => {
                self.settings.plugins.receive(op, reply);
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
    pub(super) fn clear(&mut self) {
        self.panel_edit = None;
        self.edits.clear();
        self.jobs.clear();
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
            Some("undo" | "redo" | "open_project" | "new_project" | "new_from_template")
        ) {
            self.clear();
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
        let format = match request["format"].as_str() {
            Some("vst3") | None => PluginFormat::Vst3,
            Some("clap") => PluginFormat::Clap,
            _ => return,
        };
        if let Ok(device) = PluginDevice::new(
            format,
            id.to_owned(),
            request["class_id"].as_str().unwrap_or_default(),
            request["fingerprint"].as_str(),
            false,
        ) {
            self.enqueue(doc, revision, device, open);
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
            step: Step::Inspect,
            ticket: None,
            due: now,
            deadline: now + TIMEOUT,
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
        job.ticket = Some(self.serial);
        Some((self.serial, job.request()))
    }

    fn receive(&mut self, ticket: u64, op: &str, reply: &Value, zh: bool) -> Result<bool, String> {
        let Some(job) = self
            .jobs
            .front()
            .filter(|j| j.ticket == Some(ticket) && j.step.op() == op)
        else {
            return Ok(false);
        };
        let step = job.advance(reply, zh);
        if let Ok(Some(step)) = step {
            let job = self.jobs.front_mut().unwrap();
            job.ticket = None;
            job.step = step;
            job.due = Instant::now()
                + match step {
                    Step::Inspect | Step::Starting | Step::Opening { .. } => POLL,
                    _ => Duration::ZERO,
                };
        } else {
            self.jobs.pop_front();
        }
        step.map(|_| true)
    }
}

impl Step {
    fn op(self) -> &'static str {
        match self {
            Self::Inspect | Self::Starting => "list_plugin_hosts",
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
            Step::Show { generation, focus } => {
                json!({"op":op,"action":if focus {"focus"} else {"open"},
                "instance":id,"revision":self.revision,"generation":generation})
            }
            _ => json!({"op":op}),
        }
    }

    fn advance(&self, reply: &Value, zh: bool) -> Result<Option<Step>, String> {
        let id = self.device.instance_id.as_str();
        let result = &reply["result"];
        let error = |key: &str, detail: &Value| {
            let mut message = format!("{id} · {}", tr(zh, key));
            if let Some(reason) = detail.as_str() {
                message.push_str(&format!(" {reason}"));
            }
            message
        };
        if reply["ok"] != true {
            if matches!(self.step, Step::Start) && reply["code"] == "busy" {
                return Ok(Some(Step::Inspect));
            }
            let editor = matches!(self.step, Step::Show { .. } | Step::Opening { .. });
            return Err(error(
                if editor { NO_EDITOR } else { FAILED },
                &reply["error"],
            ));
        }
        if result["revision"] != self.revision {
            return Ok(None);
        }
        match self.step {
            Step::Show { generation, .. } => {
                return Ok((result["instance"] == id
                    && result["generation"] == generation
                    && result["pending"] == true)
                    .then_some(Step::Opening { generation }));
            }
            Step::Opening { generation } => {
                let view = &result["editors"][id];
                if result["project_id"] != self.project {
                    return Ok(None);
                }
                if view.is_null() {
                    return Err(error(FAILED, &Value::Null));
                }
                if view["generation"] != generation {
                    return Ok(None);
                }
                if view["error"].is_string() {
                    return Err(error(NO_EDITOR, &view["error"]));
                }
                return Ok((view["pending"] == true).then_some(self.step));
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
                || row["format"] != self.device.format.key()
                || row["class_id"] != self.device.class_id
                || row["fingerprint"] != self.device.fingerprint.as_deref().unwrap_or_default()
            {
                return Ok(None);
            }
            if row["editor_supported"] != true {
                return Err(error(NO_EDITOR, &Value::Null));
            }
            return Ok(host["generation"].as_u64().map(|generation| Step::Show {
                generation,
                focus: row["editor_open"] == true,
            }));
        }
        if result["busy"] == true {
            return Ok(Some(if matches!(self.step, Step::Inspect) {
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
        Ok(Some(Step::Start))
    }
}
