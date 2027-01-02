//! Once committed, retry always begins with a host read. Never infer the
//! instance allocated by a placement from its slot or a snapshot diff.
use super::*;
use crate::wrapper::loading::{Action, Feedback, Status};
use egui::{Rect, Ui};

impl Job {
    pub(super) fn matches(&self, doc: &Document) -> bool {
        self.revision == doc.revision
            && self.file == doc.file
            && doc.project.as_ref().is_some_and(|p| p.id == self.project)
            && device(doc, &self.device.instance_id) == Some(&self.device)
            && self.same_track(doc)
    }

    fn same_track(&self, doc: &Document) -> bool {
        let Recovery::Restart { track, .. } = &self.recovery else {
            return true;
        };
        doc.project.as_ref().is_some_and(|p| {
            p.plugin_devices()
                .any(|(t, _, _, d)| t.id == *track && *d == self.device)
        })
    }

    pub(super) fn cancel(&self) -> Option<Cancel> {
        let open_ticket = self.open_ticket?;
        Some(Cancel {
            file: self.file.clone(),
            project: self.project.clone(),
            instance: self.device.instance_id.clone(),
            generation: self.generation?,
            open_ticket,
            external: self.external,
        })
    }

    fn stage(&self) -> &'static str {
        match self.step {
            Step::Inspect
            | Step::Catalog
            | Step::Discover
            | Step::Discovering
            | Step::LostEditor => "Waiting for the plug-in…",
            Step::Start | Step::Waiting { .. } | Step::Starting => "Starting plug-in host…",
            Step::CheckRestart => "Checking the failed host…",
            Step::Restart { .. } | Step::Restarting => "Restarting plug-in host…",
            Step::Show { .. } | Step::Opening { .. } => "Opening plug-in editor…",
            Step::Preparing { .. } => "Preparing the plug-in interface…",
        }
    }
}

impl Launches {
    pub(super) fn discard(&mut self, mut remove: impl FnMut(&Job) -> bool) {
        let mut keep = |job: &Job| {
            if remove(job) {
                job.trace.mark(Stage::Cancelled);
                self.cancellations.extend(job.cancel());
                false
            } else {
                true
            }
        };
        self.jobs.retain(&mut keep);
        self.ready.retain(&mut keep);
        self.failed.retain(|(j, _)| keep(j));
    }

    pub(super) fn cancellation(&mut self, doc: &Document) -> Option<Value> {
        while let Some(cancel) = self.cancellations.front() {
            if cancel.file == doc.file
                && doc.project.as_ref().is_some_and(|p| p.id == cancel.project)
            {
                let mut command = json!({
                    "op":"control_plugin_editor", "action":"close", "instance":cancel.instance,
                    "revision":doc.revision, "generation":cancel.generation,
                });
                command[if cancel.external {
                    "external_ticket"
                } else {
                    "embed_ticket"
                }] = json!(cancel.open_ticket);
                return Some(command);
            }
            self.cancellations.pop_front();
        }
        None
    }

    pub(super) fn reject_placement(&mut self, ticket: u64, error: String) {
        if let Some(edit) = self.edits.get_mut(&ticket) {
            edit.trace.mark(Stage::Failed);
            if edit.window.is_some() {
                edit.state = PlacementState::Rejected(error);
            } else {
                self.edits.remove(&ticket);
            }
        }
    }

    pub(super) fn check_placement(&mut self, now: Instant) -> Option<u64> {
        let edit = self
            .edits
            .values_mut()
            .find(|e| matches!(e.state, PlacementState::Check))?;
        self.serial += 1;
        edit.state = PlacementState::Checking(self.serial, now);
        Some(self.serial)
    }

    // The read follows the original edit on the same connection. A successful
    // placement necessarily advanced revision. A retry still uses the original
    // revision precondition to guard against edits after this check.
    pub(super) fn placement_checked(&mut self, ticket: u64, doc: &Document, reply: &Value) -> bool {
        let Some(edit) = self
            .edits
            .values_mut()
            .find(|e| matches!(e.state, PlacementState::Checking(sent, _) if sent == ticket))
        else {
            return false;
        };
        let result = &reply["result"];
        edit.state = if reply["ok"] == true
            && doc.error.is_none()
            && result["revision"] == doc.revision
            && edit.request["revision"] == doc.revision
            && doc
                .project
                .as_ref()
                .is_some_and(|p| result["project_id"] == p.id)
        {
            PlacementState::Retry
        } else {
            PlacementState::Unconfirmed
        };
        true
    }

    pub(super) fn retry_placement(&mut self, doc: &Document, now: Instant) -> Option<(u64, Value)> {
        let (&ticket, _) = self
            .edits
            .iter()
            .find(|(_, edit)| matches!(edit.state, PlacementState::Retry))?;
        let mut edit = self.edits.remove(&ticket)?;
        if doc.error.is_some() || doc.project.is_none() || edit.request["revision"] != doc.revision
        {
            return None;
        }
        self.serial += 1;
        edit.state = PlacementState::Pending(now);
        edit.trace = timeline::retry(edit.trace, Stage::AddIntent);
        let request = edit.request.clone();
        self.edits.insert(self.serial, edit);
        Some((self.serial, request))
    }

    pub(super) fn fail_front(&mut self, error: &str, reply: Option<&Value>) {
        if let Some(mut job) = self.jobs.pop_front()
            && job.window.is_some()
        {
            job.trace.mark(Stage::Failed);
            self.cancellations.extend(job.cancel());
            job.open_ticket = None;
            job.ticket = None;
            job.deadline = None;
            job.watch = None;
            job.record_failure(reply);
            self.failed.push((job, error.to_owned()));
        }
    }

    pub(crate) fn act(&mut self, ticket: u64, action: Action, doc: &Document) {
        let owns = |window: &Option<Window>| window.as_ref().is_some_and(|w| w.ticket == ticket);
        if let Some((&id, edit)) = self.edits.iter_mut().find(|(_, e)| owns(&e.window)) {
            match action {
                Action::Restart(_) => {}
                Action::Close
                    if matches!(
                        edit.state,
                        PlacementState::Rejected(_) | PlacementState::Retry
                    ) =>
                {
                    self.edits.remove(&id);
                }
                Action::Close => {
                    std::mem::take(&mut edit.trace).mark(Stage::Cancelled);
                    edit.window = None;
                    edit.state = PlacementState::Pending(Instant::now());
                }
                Action::Retry => match edit.state {
                    PlacementState::Rejected(_) => edit.state = PlacementState::Retry,
                    PlacementState::Unconfirmed => edit.state = PlacementState::Check,
                    PlacementState::Pending(sent) | PlacementState::Checking(_, sent)
                        if sent.elapsed() >= TIMEOUT =>
                    {
                        edit.state = PlacementState::Check
                    }
                    _ => {}
                },
            }
            return;
        }
        if let Some(index) = self.failed.iter().position(|(job, _)| owns(&job.window)) {
            let job = &self.failed[index].0;
            let step = match (&job.recovery, action) {
                (_, Action::Close) => {
                    self.failed.remove(index);
                    return;
                }
                (Recovery::Restart { generation, .. }, Action::Restart(target))
                    if *generation == target =>
                {
                    Step::CheckRestart
                }
                (Recovery::Check(_), Action::Retry) => Step::CheckRestart,
                (Recovery::Retry, Action::Retry) => Step::Inspect,
                _ => return,
            };
            let (mut job, _) = self.failed.remove(index);
            if job.matches(doc) {
                job.traced_start = false;
                if step == Step::Inspect {
                    job.trace = timeline::retry(job.trace, Stage::OpenIntent);
                    job.trace.mark(Stage::JobQueued);
                } else {
                    job.trace = Trace::default();
                    job.deadline = Some(Instant::now() + TIMEOUT);
                }
                // The committed placement can outlive the catalog that supplied
                // its pin. Retry is an explicit open of that same device.
                job.catalog = CatalogCheck::Manual;
                job.step = step;
                job.due = Instant::now();
                self.jobs.push_back(job);
            }
            return;
        }
        if action == Action::Close {
            // Automatic startup is independent of the window preference. Keep
            // it even when the user closes the shell before the host is ready.
            if let Some(job) = self.jobs.iter_mut().find(|job| owns(&job.window))
                && job.catalog != CatalogCheck::Manual
                && job.generation.is_none()
            {
                std::mem::take(&mut job.trace).mark(Stage::Cancelled);
                job.window = None;
            } else {
                self.discard(|job| owns(&job.window));
            }
        }
    }

    fn draw(&mut self, feedback: &mut Feedback<'_>, doc: &Document) {
        let mut actions = Vec::new();
        for (index, job) in self.jobs.iter_mut().enumerate() {
            let stage = if index == 0 {
                job.stage()
            } else {
                "Waiting for the plug-in…"
            };
            if let Some(window) = &mut job.window
                && let Some(action) = feedback.device(window, &job.device, Status::Working(stage))
            {
                actions.push((window.ticket, action));
            }
        }
        for (job, error) in &mut self.failed {
            let status = match &job.recovery {
                Recovery::Retry => Status::Failed(error),
                Recovery::Restart { generation, .. } if job.matches(doc) => Status::Recovery {
                    detail: error,
                    guidance: "Restarting can discard unsaved plug-in changes.",
                    action: Some(Action::Restart(*generation)),
                },
                Recovery::Check(guidance) => Status::Recovery {
                    detail: error,
                    guidance,
                    action: Some(Action::Retry),
                },
                Recovery::Inspector(guidance) => Status::Recovery {
                    detail: error,
                    guidance,
                    action: None,
                },
                Recovery::Restart { .. } => Status::Recovery {
                    detail: error,
                    guidance: recovery::INSPECT,
                    action: None,
                },
            };
            if let Some(window) = &mut job.window
                && let Some(action) = feedback.device(window, &job.device, status)
            {
                actions.push((window.ticket, action));
            }
        }
        for edit in self.edits.values_mut() {
            let Some(window) = &mut edit.window else {
                continue;
            };
            let status = match &edit.state {
                PlacementState::Rejected(error) => Status::Rejected(error),
                PlacementState::Unconfirmed => Status::Unconfirmed,
                PlacementState::Pending(sent) | PlacementState::Checking(_, sent)
                    if sent.elapsed() >= TIMEOUT =>
                {
                    Status::Unconfirmed
                }
                _ => Status::Working("Waiting for placement…"),
            };
            if let Some(action) = feedback.placement(window, &edit.request, status) {
                actions.push((window.ticket, action));
            }
        }
        for (id, action) in actions {
            self.act(id, action, doc);
        }
    }
}

impl Studio {
    pub(crate) fn show_plugin_loading(&mut self, ui: &Ui, work: Rect, doc: &Document) {
        if !work.is_positive()
            || !work.is_finite()
            || ui.input(|i| i.viewport().minimized == Some(true))
        {
            return;
        }
        let launches = &mut self.plugin_launches;
        let mut feedback = Feedback::new(ui.ctx(), work, doc, &self.desktop, self.settings.zh);
        // Resolve on the paint pass so a press on the shell that coincides with
        // the final reply can still drag it or cancel this exact open.
        for mut job in std::mem::take(&mut launches.ready) {
            let Some(generation) = job.generation else {
                continue;
            };
            if doc.revision.checked_add(1) == Some(job.revision) {
                job.ticket = None;
                job.step = Step::Inspect;
                launches.jobs.push_back(job);
                continue;
            }
            if !job.matches(doc) {
                job.trace.mark(Stage::Cancelled);
                launches.cancellations.extend(job.cancel());
                continue;
            }
            let Some(window) = &mut job.window else {
                continue;
            };
            if window.interacting(ui.ctx())
                || window.rect.is_none()
                || self
                    .detached
                    .floating
                    .awaiting_loading_input(ui.ctx(), window.ticket)
            {
                if feedback.device(
                    window,
                    &job.device,
                    Status::Working("Preparing the plug-in interface…"),
                ) == Some(Action::Close)
                {
                    job.trace.mark(Stage::Cancelled);
                    launches.cancellations.extend(job.cancel());
                } else {
                    if !window.folded {
                        ui.ctx().request_repaint();
                    }
                    launches.ready.push(job);
                }
                continue;
            }
            let id = &job.device.instance_id;
            let plugins = &self.settings.plugins;
            if !plugins.wrapper_hosts_known(doc.revision) {
                job.step = Step::Inspect;
            } else if let Some((group, row)) = plugins.wrapper_host(doc.revision, id)
                && group["generation"] == generation
            {
                if self
                    .wrapper
                    .finish_loading(id, generation, row, window, job.external)
                {
                    job.trace.mark(Stage::Handoff);
                    #[cfg(all(windows, target_arch = "x86_64"))]
                    if job.trace.enabled() && !job.external {
                        self.wrapper.trace_open(id, generation, job.trace);
                    }
                    continue;
                }
                job.step = Step::Preparing { generation };
            } else {
                job.trace.mark(Stage::Cancelled);
                launches.cancellations.extend(job.cancel());
                continue;
            }
            job.ticket = None;
            job.due = Instant::now();
            launches.jobs.push_back(job);
            ui.ctx().request_repaint();
        }
        launches.draw(&mut feedback, doc);
        if let Some(job) = launches.jobs.front()
            && job.window.is_some()
        {
            // The network thread delivers replies through the frame queue.
            // Wake for the next probe even when animated spinners are off.
            let now = Instant::now();
            if job.due > now {
                ui.ctx().request_repaint_after(job.due - now);
            } else if now.duration_since(job.due) < POLL {
                ui.ctx().request_repaint_after(FIRST_POLL);
            }
        }
    }
}
