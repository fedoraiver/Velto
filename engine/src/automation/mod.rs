//! Control-thread automation. Workers have no reference to the live session.
mod context;
mod events;
mod input;
mod registry;
mod tap_tempo;

use super::{Command, Outcome, PathBuf, Session, Value, api, invalid, json};
use crate::model::TAP_TEMPO;
use crate::scripts;
use input::Trigger;
use std::{
    collections::{HashMap, VecDeque},
    time::Instant,
};

const TOPICS: &[&str] = &[
    "project",
    "track",
    "note",
    "clip",
    "selection",
    "transport",
    "focus",
    "action",
    "settings",
    "export",
    "registry",
    "ui",
];
const PERMISSIONS: &[&str] = &[
    "project.read",
    "selection.read",
    "project.write",
    "transport.read",
    "transport.write",
    "ui.read",
    "ui.write",
    "graph.read",
    "events.read",
    "actions.invoke",
];

pub(super) fn capabilities() -> Value {
    json!({"version":1,"permissions":PERMISSIONS,"topics":TOPICS,"conditions":crate::model::conditions::KEYS,
    "query":["tracks","clips","patterns","notes","nodes","actions"],"scopes":["instance","pattern"],
    "limits":{"page":500,"edits":8192,"events":512,"concurrent_jobs":4},"workers":["python"]})
}
fn denied() -> (&'static str, String) {
    ("denied", "Action unavailable or permission denied.".into())
}
fn has(info: &Value, permission: &str) -> bool {
    info["permissions"]
        .as_array()
        .is_some_and(|v| v.iter().any(|p| p == permission))
}
pub(super) struct Invocation {
    pub id: String,
    pub input: Option<api::ActionInput>,
    pub arguments: Value,
    pub revision: Option<u64>,
    pub selection: Option<Value>,
    pub window: Option<String>,
    pub ui: Option<Value>,
    pub origin: String,
}
struct Task {
    worker: Option<scripts::Job>,
    status: Value,
    info: Value,
    trigger: Trigger,
    origin: String,
    catalog: u64,
}
pub(super) struct Runtime {
    started: Instant,
    history: input::History,
    registry: registry::Catalog,
    path: Option<PathBuf>,
    stamp: String,
    catalog: u64,
    registry_error: Option<String>,
    reload_at: Instant,
    events: VecDeque<Value>,
    subscriptions: HashMap<u64, events::Subscription>,
    cursor: u64,
    next: u64,
    views: HashMap<String, (Instant, Value)>,
    focus: Option<String>,
    jobs: VecDeque<Task>,
}
impl Default for Runtime {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            history: Default::default(),
            registry: registry::builtin(),
            path: None,
            stamp: String::new(),
            catalog: 1,
            registry_error: None,
            reload_at: Instant::now(),
            events: VecDeque::new(),
            subscriptions: HashMap::new(),
            cursor: 0,
            next: 0,
            views: HashMap::new(),
            focus: None,
            jobs: VecDeque::new(),
        }
    }
}
impl Runtime {
    pub(super) fn tasks(&self, job: Option<u64>, mcp: bool) -> Outcome<Value> {
        let tasks: Vec<_> = self
            .jobs
            .iter()
            .filter(|t| job.is_none_or(|n| t.status["job"] == n) && (!mcp || t.origin == "mcp"))
            .map(|t| &t.status)
            .collect();
        if job.is_some() && tasks.is_empty() {
            return Err(denied());
        }
        Ok(json!({"tasks":tasks}))
    }
    pub(super) fn cancel(&mut self, job: u64, mcp: bool) -> Outcome<Value> {
        let t = self
            .jobs
            .iter_mut()
            .find(|t| t.status["job"] == job && (!mcp || t.origin == "mcp"))
            .ok_or_else(denied)?;
        let mut worker = t
            .worker
            .take()
            .ok_or_else(|| invalid("This job has already finished"))?;
        worker.cancel();
        t.status["state"] = json!("cancelled");
        let status = t.status.clone();
        self.emit("action", "engine", status.clone());
        Ok(status)
    }
    fn reload(&mut self) {
        if self.reload_at.elapsed().as_secs() < 1 {
            return;
        }
        self.reload_at = Instant::now();
        if let Some(path) = self.path.clone()
            && let Err(error) = self.load_manifest(path)
            && self.registry_error.as_ref() != Some(&error)
        {
            self.registry = registry::builtin();
            self.catalog += 1;
            self.registry_error = Some(error);
            self.emit(
                "registry",
                "engine",
                json!({"catalog":self.catalog,"revoked":true}),
            );
        }
    }
}

impl Session {
    pub(crate) fn trust_actions(&mut self, path: PathBuf) -> Result<(), String> {
        self.automation
            .load_manifest(path.canonicalize().map_err(|e| e.to_string())?)
    }
    pub(super) fn invoke(&mut self, input: Invocation) -> Outcome<Value> {
        let Invocation {
            id,
            input,
            arguments,
            revision,
            selection,
            window,
            ui,
            origin,
        } = input;
        let mcp = origin == "mcp";
        let info = self.automation.describe(&id, mcp)?;
        if origin.len() > 128 {
            return Err(invalid("Action origin exceeds 128 bytes"));
        }
        let mut trigger = Trigger::new(window, ui.as_ref(), input, self.automation.started)?;
        if let Some(r) = revision {
            self.check(r)?;
        }
        if id == TAP_TEMPO {
            let fields = ["project", "selection", "transport", "ui", "trigger"].map(String::from);
            let ctx = self.snapshot(
                trigger.window.as_deref(),
                ui,
                selection,
                &origin,
                Some(&fields),
            )?;
            context::condition(&ctx, info["when"].as_str().unwrap())?;
            return self.tap_tempo(&origin, &trigger, &arguments, revision);
        }
        let revision = self.doc.revision;
        if info["kind"] == "builtin" {
            let op = info["handler"].as_str().unwrap();
            let mut request = crate::model::command(op, arguments).map_err(invalid)?;
            if info["inputSchema"]["properties"].get("revision").is_some()
                && request.get("revision").is_none()
            {
                request["revision"] = json!(revision);
            }
            let value = self.run_command(
                serde_json::from_value(request).map_err(|e| invalid(e.to_string()))?,
            )?;
            self.automation
                .emit("action", &origin, json!({"id":id,"state":"completed"}));
            return Ok(value);
        }
        registry::check_args(&info["inputSchema"], &arguments)?;
        let mut ctx = self.snapshot(trigger.window.as_deref(), ui, selection, &origin, None)?;
        context::condition(&ctx, info["when"].as_str().unwrap_or_default())?;
        let entry = &self.automation.registry[&id];
        let Some(source) = &entry.source else {
            if !has(&info, "project.write") {
                return Err(denied());
            }
            let edits = entry.edits.clone();
            let result = self.commit_batch(&id, revision, edits)?;
            self.automation.emit(
                "action",
                &origin,
                json!({"id":id,"state":"completed","revision":self.doc.revision}),
            );
            return Ok(result);
        };
        if self
            .automation
            .jobs
            .iter()
            .filter(|t| t.worker.is_some())
            .count()
            >= 4
        {
            return Err(invalid("All script workers are busy"));
        }
        if trigger.window.is_none() {
            trigger.window = ctx["ui"]["window"].as_str().map(str::to_owned);
        }
        for (field, permission) in [
            ("project", "project.read"),
            ("transport", "transport.read"),
            ("selection", "selection.read"),
            ("ui", "ui.read"),
            ("graph", "graph.read"),
            ("events", "events.read"),
        ] {
            if !has(&info, permission) || ctx[field].is_null() {
                ctx.as_object_mut().unwrap().remove(field);
            }
        }
        if let Some(p) = &self.doc.project
            && has(&info, "project.read")
        {
            ctx["project"]["tracks"] = json!(p.tracks);
        }
        if !has(&info, "ui.read") {
            ctx["trigger"] = json!({"origin":origin});
        } else if let (Some(window), Some(sample)) = (&trigger.window, trigger.sample) {
            let history = self
                .automation
                .history
                .stream(&origin, window, &id, revision);
            input::record(history, sample)?;
            ctx["trigger"]["time_us"] = json!(sample.input.time_us);
            ctx["trigger"]["source"] = json!(sample.input.source);
            ctx["trigger"]["history"] = json!(history);
        }
        if let Some(view) = ctx.get_mut("ui").and_then(Value::as_object_mut) {
            for k in ["track", "clip", "note_ids", "range"] {
                view.remove(k);
            }
        }
        ctx["capabilities"] = info["permissions"].clone();
        ctx["trigger"]["id"] = json!(id);
        let worker =
            scripts::launch(source.clone(), ctx, arguments, entry.timeout).map_err(invalid)?;
        self.automation.next += 1;
        let status =
            json!({"job":self.automation.next,"id":id,"state":"running","revision":revision});
        if self.automation.jobs.len() >= 64
            && let Some(i) = self.automation.jobs.iter().position(|t| t.worker.is_none())
        {
            self.automation.jobs.remove(i);
        }
        self.automation.jobs.push_back(Task {
            worker: Some(worker),
            status: status.clone(),
            origin: origin.clone(),
            trigger,
            info,
            catalog: self.automation.catalog,
        });
        self.automation.emit("action", &origin, status.clone());
        Ok(status)
    }
    fn commit_batch(&mut self, id: &str, revision: u64, edits: Vec<Value>) -> Outcome<Value> {
        let result = self.transaction(revision, edits, false)?;
        if revision != self.doc.revision {
            self.automation
                .emit("project", id, json!({"revision":self.doc.revision}));
        }
        Ok(result)
    }
    fn complete(&mut self, t: &mut Task, reply: &mut Value) -> Outcome<()> {
        let revision = t.status["revision"].as_u64().unwrap();
        self.check(revision)?;
        let id = t.status["id"].as_str().unwrap();
        let mut edits: Vec<Value> =
            serde_json::from_value(reply["edits"].take()).map_err(|e| invalid(e.to_string()))?;
        let calls = reply["actions"].as_array().ok_or_else(denied)?;
        if let Some(call) = calls.iter().find(|call| call["id"] == TAP_TEMPO) {
            if !has(&t.info, "actions.invoke")
                || !has(&t.info, "ui.read")
                || (call["arguments"]["mode"] == "apply" && !has(&t.info, "project.write"))
            {
                return Err(denied());
            }
            if calls.len() != 1 || !edits.is_empty() {
                return Err(invalid(
                    "Invoke tap tempo separately from other edits and actions",
                ));
            }
            t.status["tap_tempo"] = self.invoke(Invocation {
                id: TAP_TEMPO.into(),
                arguments: call["arguments"].clone(),
                input: t.trigger.sample.map(|s| s.input),
                revision: Some(revision),
                selection: None,
                window: t.trigger.window.clone(),
                ui: None,
                origin: t.origin.clone(),
            })?;
            return Ok(());
        }
        let mut ui = Vec::new();
        let mut transport = None;
        for call in calls {
            let action = call["id"].as_str().ok_or_else(denied)?;
            let arguments = &call["arguments"];
            match action {
                "ui.show_panel" | "ui.set_tool" if has(&t.info, "ui.write") => ui.push(call),
                _ => {
                    let target = self.automation.describe(action, t.origin == "mcp")?;
                    let op = target["handler"].as_str().ok_or_else(denied)?;
                    match op {
                        "play" | "stop" | "pause" | "seek" | "loop" | "select"
                        | "set_transport"
                            if has(&t.info, "transport.write") =>
                        {
                            if transport.is_some() {
                                return Err(invalid(
                                    "Only one transport side effect per action is supported",
                                ));
                            }
                            let request =
                                crate::model::command(op, arguments.clone()).map_err(invalid)?;
                            transport = Some(
                                serde_json::from_value(request)
                                    .map_err(|e| invalid(e.to_string()))?,
                            );
                        }
                        "edit_note" | "edit_track" | "edit_clip" | "set_tempo" | "set_track"
                            if has(&t.info, "project.write") =>
                        {
                            edits.push(
                                crate::model::command(op, arguments.clone()).map_err(invalid)?,
                            );
                        }
                        "transaction"
                            if target["kind"] == "macro"
                                && has(&t.info, "actions.invoke")
                                && has(&target, "project.write")
                                && target["when"] == "" =>
                        {
                            registry::check_args(&target["inputSchema"], arguments)?;
                            edits.extend(self.automation.registry[action].edits.clone());
                        }
                        _ => return Err(denied()),
                    }
                }
            }
        }
        if !edits.is_empty() {
            if !has(&t.info, "project.write") {
                return Err(denied());
            }
            if transport.is_some() {
                return Err(invalid(
                    "Separate transport side effects from project edits",
                ));
            }
            self.commit_batch(id, revision, edits)?;
        }
        if let Some(cmd) = transport {
            self.run_command(cmd)?;
        }
        for call in ui {
            self.automation.emit(
                "ui",
                id,
                json!({"window":t.trigger.window,"id":call["id"],"arguments":call["arguments"]}),
            );
        }
        Ok(())
    }
    pub(super) fn poll_automation(&mut self) {
        self.automation.reload();
        for i in 0..self.automation.jobs.len() {
            let task = &mut self.automation.jobs[i];
            let Some(worker) = &mut task.worker else {
                continue;
            };
            let result = if task.catalog != self.automation.catalog {
                worker.cancel();
                Err("Action approval changed.".into())
            } else if let Some(result) = worker.poll() {
                result
            } else {
                continue;
            };
            let mut t = self.automation.jobs.remove(i).unwrap();
            t.worker = None;
            let result = result.map_err(|msg| ("worker", msg)).and_then(|mut reply| {
                t.status["logs"] = reply["logs"].take();
                self.complete(&mut t, &mut reply)?;
                t.status["result"] = reply["result"].take();
                Ok(())
            });
            if let Err((code, msg)) = result {
                t.status["code"] = json!(code);
                t.status["error"] = json!(msg);
                t.status["state"] = json!("failed");
            } else {
                t.status["state"] = json!("completed");
            }
            t.status["revision"] = json!(self.doc.revision);
            self.automation.emit("action",&t.origin,json!({"id":t.status["id"],"state":t.status["state"],"job":t.status["job"],"revision":self.doc.revision}));
            self.automation.jobs.insert(i, t);
        }
    }
}
