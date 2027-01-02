//! Native views are owned by the host process. A fresh decision always binds
//! to the same running instance, even when local trust replaces the prompt.
use super::{Outcome, Session, invalid};
use crate::model::plugins::PluginFormat;
use crate::plugins::trust::{Identity, Permit};
use crate::{
    api::PluginEditorAction,
    i18n::Lang,
    plugins::host::{EditorActivity, EditorPlacement, EditorView, Hosts, LocalDecision, SaveMode},
};
use serde_json::{Value, json};
use std::thread;
use velto_protocol::editor_surface::EditorSurface;
#[path = "plugin_editor/bindings.rs"]
mod bindings;
#[path = "plugin_editor/events.rs"]
mod events;
#[path = "plugin_editor/reconnect.rs"]
mod reconnect;
#[path = "plugin_editor/trust.rs"]
mod trust;
pub(super) use reconnect::EditorOrigin;
use reconnect::Reopen;

#[cfg(test)]
#[path = "plugin_editor/tests.rs"]
mod tests;

fn denied() -> (&'static str, String) {
    (
        "denied",
        "A running instance and an authorized local editor request are required.".into(),
    )
}

#[derive(Clone, Debug, PartialEq)]
struct Target {
    format: PluginFormat,
    revision: u64,
    instance: String,
    generation: u64,
    module_id: String,
    class_id: String,
    fingerprint: String,
}

impl Target {
    fn matches(&self, device: &crate::model::plugins::PluginDevice) -> bool {
        device.format == self.format
            && device.instance_id == self.instance
            && match self.format {
                PluginFormat::Auv2 | PluginFormat::Auv3 => false,
                PluginFormat::Clap => device.class_id == self.class_id,
                PluginFormat::Vst2 | PluginFormat::Vst3 => {
                    device.class_id.eq_ignore_ascii_case(&self.class_id)
                }
            }
            && device
                .fingerprint
                .as_ref()
                .is_none_or(|hash| hash == &self.fingerprint)
    }
}

fn view(row: EditorView<'_>, revision: u64) -> Option<Target> {
    (row.supported && !row.format.is_audio_unit()).then(|| Target {
        format: row.format,
        revision,
        instance: row.instance.into(),
        generation: row.generation,
        module_id: row.module_id.into(),
        class_id: row.class_id.into(),
        fingerprint: row.fingerprint.into(),
    })
}

fn target<'a>(
    mut rows: impl Iterator<Item = EditorView<'a>>,
    revision: u64,
    instance: &str,
    generation: u64,
) -> Option<(Target, bool)> {
    let row = rows.find(|r| r.generation == generation && r.instance == instance)?;
    Some((view(row, revision)?, row.open))
}

struct Approval {
    reopen: Option<Reopen>,
    target: Target,
    action: PluginEditorAction,
    result: LocalDecision<Option<(Grant, Permit)>>,
    cancelled: bool,
}

#[derive(Debug, PartialEq)]
enum Grant {
    Open { shortcuts: bool },
    Reopen(Reopen),
    AutoSave,
}

#[derive(Clone, Copy)]
enum Requester<'a> {
    Local(Option<&'a trust::Request>),
    Desktop,
    Reconnected(Reopen),
}

// Approval has been consumed and the native worker now owns the open.
// An unrelated project edit can change revision while this call is in flight.
// The instance and host generation still identify the exact same window.
struct Opening {
    target: Target,
    grant: Grant,
    cancelled: bool,
}

impl Opening {
    fn matches(&self, t: &Target) -> bool {
        self.target.generation == t.generation && self.target.instance == t.instance
    }
}

pub(super) enum OpenTicket {
    Embedded(u64),
    External(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Ticket {
    external: bool,
    connection: u64,
    id: u64,
}

impl Ticket {
    fn parse(
        action: PluginEditorAction,
        connection: Option<u64>,
        request: Option<OpenTicket>,
    ) -> Outcome<Option<Self>> {
        let (id, external) = match request {
            Some(OpenTicket::Embedded(id)) => (id, false),
            Some(OpenTicket::External(id)) => (id, true),
            None => return Ok(None),
        };
        if id == 0 || !matches!(action, PluginEditorAction::Open | PluginEditorAction::Close) {
            return Err(denied());
        }
        Ok(Some(Self {
            external,
            connection: connection.ok_or_else(denied)?,
            id,
        }))
    }
}

// Only a request that started a new view may cancel it by ticket. The
// desktop takes over its lifetime when it submits the first placement.
struct Launch {
    instance: String,
    generation: u64,
    ticket: Ticket,
    embedded: bool,
    desktop: bool,
    cancelled: bool,
}

impl Launch {
    fn matches(&self, target: &Target) -> bool {
        self.generation == target.generation && self.instance == target.instance
    }
}

#[derive(Default)]
pub(super) struct Editors {
    #[cfg(test)]
    prompt: Option<Prompt>,
    pending: Option<Approval>,
    opening: Option<Opening>,
    launches: Vec<Launch>,
    events: events::Events,
    failure: Option<(Target, String)>,
    pub(super) history: std::collections::VecDeque<Value>,
    desktop: Option<bindings::Desktop>,
    pub(super) desktop_process: std::sync::Weak<std::sync::Mutex<std::process::Child>>,
    approved: Vec<Target>,
    pub(super) grants: super::plugin_host::NativeGrants,
}

impl Editors {
    fn deferred(&self, target: &Target) -> bool {
        self.launches
            .iter()
            .any(|l| l.matches(target) && l.embedded)
    }

    fn release(&mut self, instance: &str, generation: u64) {
        self.launches
            .retain(|l| l.instance != instance || l.generation != generation);
    }

    fn defer_close(&mut self, target: &Target, ticket: Option<Ticket>) -> bool {
        let Some(launch) = self
            .launches
            .iter_mut()
            .find(|l| l.matches(target) && Some(l.ticket) == ticket)
        else {
            return false;
        };
        launch.cancelled = true;
        true
    }

    fn busy(&self, instance: &str, generation: u64) -> bool {
        self.opening
            .as_ref()
            .is_some_and(|o| o.target.instance == instance && o.target.generation == generation)
            || self
                .launches
                .iter()
                .any(|l| l.cancelled && l.instance == instance && l.generation == generation)
    }

    fn poll_launches(&mut self, desktop: Option<u64>, hosts: &mut Hosts) {
        self.launches.retain_mut(|launch| {
            let lost =
                launch.cancelled || (launch.desktop && desktop != Some(launch.ticket.connection));
            if let Some(p) = &mut self.pending
                && p.action == PluginEditorAction::Open
                && launch.matches(&p.target)
            {
                p.cancelled |= lost;
                return !p.cancelled;
            }
            if let Some(o) = &mut self.opening
                && launch.matches(&o.target)
            {
                o.cancelled |= lost;
                return !o.cancelled;
            }
            let (id, generation) = (&launch.instance, launch.generation);
            if hosts.editor_info(id, generation).is_none() {
                return false;
            }
            // A sibling may still be inside its native constructor. Never
            // wait on it or let a disconnected desktop strand a hidden view.
            launch.cancelled |= lost;
            if launch.cancelled && hosts.can_open_editor(id, generation) {
                return hosts.editor(id, generation, "destroy").is_err();
            }
            true
        });
    }

    fn expire_requests(&mut self, epoch: Option<u64>) {
        if epoch.is_none() {
            for launch in &mut self.launches {
                launch.cancelled = true;
            }
        }
        // Cancel even while the dialog or the native constructor is busy.
        // The eventual reply must still be drained, never applied later.
        if let Some(p) = &mut self.pending {
            p.cancelled |= match p.reopen {
                Some(r) => Some(r.epoch) != epoch,
                _ => !self.grants.allows(p.target.generation, epoch),
            };
        }
        if let Some(o) = &mut self.opening {
            o.cancelled |= match o.grant {
                Grant::Reopen(r) => Some(r.epoch) != epoch,
                _ => !self.grants.allows(o.target.generation, epoch),
            };
        }
        self.approved
            .retain(|t| self.grants.allows(t.generation, epoch));
    }

    fn pending(&self, target: &Target) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| !p.cancelled && p.target == *target)
            || self.busy(&target.instance, target.generation)
    }

    fn begin(
        &mut self,
        target: Target,
        action: PluginEditorAction,
        lang: Lang,
        requester: Requester<'_>,
    ) -> Outcome<()> {
        if self.pending.is_some() || self.opening.is_some() {
            return Err(("busy", "An editor request is already pending.".into()));
        }
        let desktop = self.desktop.is_some();
        let reopen = match requester {
            Requester::Reconnected(r) if action == PluginEditorAction::Open => Some(r),
            Requester::Reconnected(_) => return Err(denied()),
            _ => None,
        };
        // Neither a valid desktop challenge nor a reconnect proof grants
        // permission to create a Cocoa view. VST3 remains gated separately.
        let cocoa = cfg!(target_os = "macos")
            && matches!(target.format, PluginFormat::Clap | PluginFormat::Vst2);
        let result = if !cocoa && let Some(request) = reopen {
            LocalDecision::TrustedDesktop(Some((Grant::Reopen(request), Permit::once())))
        } else if !cocoa
            && matches!(requester, Requester::Desktop)
            && action == PluginEditorAction::Open
        {
            LocalDecision::TrustedDesktop(Some((
                Grant::Open {
                    shortcuts: desktop && target.format == PluginFormat::Vst3,
                },
                Permit::once(),
            )))
        } else {
            let display = target.clone();
            let local = match requester {
                Requester::Local(request) => request.cloned(),
                _ => None,
            };
            #[cfg(test)]
            let prompt = self.prompt;
            let handle = thread::Builder::new()
                .name("plugin-editor-approval".into())
                .spawn(move || {
                    #[cfg(test)]
                    let (grant, permit) = match prompt {
                        Some(prompt) => (prompt(lang, &display, action, desktop)?, Permit::once()),
                        None => confirm(lang, &display, action, desktop, local)?,
                    };
                    #[cfg(not(test))]
                    let (grant, permit) = confirm(lang, &display, action, desktop, local)?;
                    match (reopen, grant) {
                        (Some(r), Grant::Open { .. }) => Some((Grant::Reopen(r), permit)),
                        (None, grant) => Some((grant, permit)),
                        _ => None,
                    }
                })
                .map_err(super::io_error)?;
            LocalDecision::Prompt(handle)
        };
        self.failure = None;
        self.pending = Some(Approval {
            reopen,
            target,
            action,
            result,
            cancelled: false,
        });
        Ok(())
    }

    fn request(
        &mut self,
        identity: &Target,
        open: bool,
        action: PluginEditorAction,
        lang: Lang,
        requester: Requester<'_>,
        ticket: Option<Ticket>,
    ) -> Outcome<Option<&'static str>> {
        use PluginEditorAction::*;
        match action {
            Open if !open => {
                self.begin(identity.clone(), action, lang, requester)?;
                self.release(&identity.instance, identity.generation);
                if let Some(ticket) = ticket {
                    self.launches.push(Launch {
                        instance: identity.instance.clone(),
                        generation: identity.generation,
                        ticket,
                        embedded: !ticket.external && !matches!(requester, Requester::Local(_)),
                        desktop: !matches!(requester, Requester::Local(_)),
                        cancelled: false,
                    });
                }
            }
            Close
                if ticket.is_some_and(|ticket| {
                    !self.launches.iter().any(|l| {
                        l.matches(identity)
                            && l.ticket == ticket
                            && l.desktop == !matches!(requester, Requester::Local(_))
                    })
                }) =>
            {
                return Ok(None);
            }
            EnableAutoSave | Focus if !open => return Err(invalid("The plugin editor is closed.")),
            EnableAutoSave => self.begin(identity.clone(), action, lang, requester)?,
            Close | DisableAutoSave => {
                if let Some(p) = &mut self.pending
                    && (p.target == *identity
                        || (ticket.is_some()
                            && p.target.instance == identity.instance
                            && p.target.generation == identity.generation))
                    && (action == Close || p.action == EnableAutoSave)
                {
                    p.cancelled = true;
                }
                if action == Close
                    && let Some(o) = &mut self.opening
                    && o.matches(identity)
                {
                    // A plug-in may be inside its OS view constructor. Consume that
                    // exact reply, then close the view before arming shortcuts.
                    o.cancelled = true;
                    return Ok(None);
                }
                if action == Close && open {
                    return Ok(Some(if ticket.is_some() { "destroy" } else { "close" }));
                }
            }
            Focus => return Ok(Some("focus")),
            Open => {}
        }
        Ok(None)
    }

    fn finish(&mut self) -> Option<(Target, Grant, Permit)> {
        if !self.pending.as_ref()?.result.is_finished() {
            return None;
        }
        let p = self.pending.take()?;
        let approved = p.result.resolve().ok().flatten();
        if p.cancelled {
            return None;
        }
        let Some((grant, permit)) = approved else {
            self.failure = Some((p.target, "Editor request declined.".into()));
            return None;
        };
        Some((p.target, grant, permit))
    }
}

impl Session {
    pub(super) fn place_plugin_editor(
        &mut self,
        revision: u64,
        instance: &str,
        generation: u64,
        surface: Option<EditorSurface>,
    ) -> Outcome<Value> {
        if instance.contains(':') {
            return self.place_ara_editor(revision, instance, generation, surface);
        }
        if !self.trusted_desktop() || self.connection != self.desktop_connection {
            return Err(denied());
        }
        let desktop = self.editor_desktop()?.ok_or_else(denied)?;
        self.check(revision)?;
        if self.editors.busy(instance, generation)
            || self.editors.launches.iter().any(|l| {
                l.desktop
                    && l.instance == instance
                    && l.generation == generation
                    && l.ticket.connection != desktop.connection
            })
        {
            return Err(denied());
        }
        if self.doc.error.is_some() && surface.is_some_and(|s| s.visible) {
            return Err(invalid("Fix the source before placing a plugin editor."));
        }
        let project = self.doc.project.as_ref().ok_or_else(denied)?;
        self.hosts
            .place_editor(
                project,
                &self.plugins.index,
                instance,
                generation,
                EditorPlacement {
                    desktop,
                    revision,
                    surface,
                },
            )
            .map_err(invalid)?;
        self.editors.release(instance, generation);
        Ok(json!({"revision":revision,"instance":instance,"generation":generation,"pending":true}))
    }

    fn editor_target(
        &self,
        revision: u64,
        instance: &str,
        generation: u64,
    ) -> Outcome<(Target, bool)> {
        self.check(revision)?;
        if !self
            .hosts
            .editor_supported(instance, generation)
            .ok_or_else(denied)?
        {
            return Err((
                "unsupported",
                "This plug-in has no supported native editor. Use the parameter inspector.".into(),
            ));
        }
        let (identity, open) =
            target(self.hosts.editor_views(), revision, instance, generation).ok_or_else(denied)?;
        if identity.revision != revision
            || !self
                .project()?
                .plugin_devices()
                .any(|(_, _, _, device)| identity.matches(device))
        {
            return Err(denied());
        }
        Ok((identity, open))
    }

    pub(super) fn control_plugin_editor(
        &mut self,
        revision: u64,
        instance: &str,
        generation: u64,
        action: PluginEditorAction,
        request_ticket: Option<OpenTicket>,
        client: &str,
    ) -> Outcome<Value> {
        use PluginEditorAction::*;
        // A client label can suppress a prompt. It can never approve one.
        if !matches!(client, "gui" | "cli") {
            return Err(denied());
        }
        let trusted_desktop = client == "gui" && self.trusted_desktop();
        let ticket = Ticket::parse(action, self.connection, request_ticket)?;
        let reconnect = trusted_desktop
            && action == Open
            && !self.editors.grants.allows(generation, self.draft_epoch());
        let (identity, open) = match self.editor_target(revision, instance, generation) {
            Err(("denied", _)) if reconnect => return Err(reconnect::denied()),
            result => result?,
        };
        if !matches!(action, Close | DisableAutoSave) {
            self.verify_source()?;
        }
        if action == EnableAutoSave && open && !self.hosts.can_auto_save(instance, generation) {
            return Err((
                "unsupported",
                "Automatic saving requires an approved open VST3 editor with verified state."
                    .into(),
            ));
        }
        let local;
        let requester = if reconnect {
            Requester::Reconnected(self.request_reopen(&identity)?)
        } else if trusted_desktop {
            Requester::Desktop
        } else {
            local = if action == Open && !open {
                Some(trust::Request {
                    settings: self.plugin_trust_settings().map(std::path::Path::to_owned),
                    identity: self
                        .hosts
                        .editor_identity(instance, generation)
                        .ok_or_else(denied)?,
                })
            } else {
                None
            };
            Requester::Local(local.as_ref())
        };
        if action == Open && !open && !reconnect {
            self.check_native_save(instance, generation)?;
            if ticket.is_some_and(|t| !t.external)
                && trusted_desktop
                && (self.connection != self.desktop_connection || self.editor_desktop()?.is_none())
            {
                return Err(denied());
            }
        } else if action == EnableAutoSave {
            self.check_native_save(instance, generation)?;
        }
        if action == DisableAutoSave {
            self.hosts
                .set_auto_save(instance, generation, false)
                .map_err(invalid)?;
        }
        if let Some(command) = self.editors.request(
            &identity,
            open,
            action,
            self.settings.language(),
            requester,
            ticket,
        )? {
            if command == "close" && self.hosts.auto_save_enabled(instance, generation) {
                self.save_host_state(instance, generation, SaveMode::Close)?;
            }
            let deferred = action == Close
                && !self.hosts.can_open_editor(instance, generation)
                && self.editors.defer_close(&identity, ticket);
            if !deferred {
                self.hosts
                    .editor(instance, generation, command)
                    .map_err(invalid)?;
                if action == Close {
                    self.editors.release(instance, generation);
                }
            }
        }
        let mut result = json!({"revision":self.doc.revision,"instance":instance,"generation":generation,
            "pending":self.editors.pending(&identity),"auto_save":self.hosts.auto_save_enabled(instance,generation)});
        if action == Open && !open && trusted_desktop {
            self.watch_plugin_editor(instance, generation, ticket, &mut result);
        }
        Ok(result)
    }

    fn poll_editor_preview(&mut self) {
        let Some(project) = &self.doc.project else {
            return;
        };
        let activity = self
            .hosts
            .take_editor_activity(project, &self.plugins.index);
        if activity == EditorActivity::Idle
            || self.state.playing
            || self.doc.error.is_some()
            || (activity == EditorActivity::Renew && self.audio.is_none())
            || !self.realtime.can_auto_connect()
        {
            return;
        }
        // A press may acquire the normal output lease. A captured hold or
        // release must never retry a failed open or undo an explicit handoff.
        if self.ensure_live_output(false).is_ok()
            && let Some(audio) = self.audio.as_ref()
        {
            audio.wake_editor();
        }
    }

    pub(super) fn poll_plugin_editor(&mut self) {
        self.poll_editor_requests();
        self.publish_plugin_editor_events();
        self.poll_editor_preview();
    }

    fn poll_editor_requests(&mut self) {
        self.editors.expire_requests(self.draft_epoch());
        self.editors
            .poll_launches(self.desktop_connection, &mut self.hosts);
        if let Some(opening) = self.editors.opening.as_ref() {
            let t = &opening.target;
            if self.hosts.opening_editor(&t.instance, t.generation) {
                return;
            }
            let Opening {
                mut target,
                grant,
                mut cancelled,
            } = self.editors.opening.take().unwrap();
            target.revision = self.doc.revision;
            if !self.hosts.contains(&target.instance, target.generation) {
                return;
            }
            let open = self
                .hosts
                .editor_info(&target.instance, target.generation)
                .is_some();
            if !cancelled && let Err((_, error)) = self.check_editor_grant(&target, &grant) {
                self.editors.failure = Some((target.clone(), error));
                cancelled = true;
            }
            if cancelled && open {
                if let Err(e) = self
                    .hosts
                    .editor(&target.instance, target.generation, "destroy")
                {
                    self.editors.failure = Some((target, e));
                }
            } else if !cancelled && !open {
                let detail = self
                    .hosts
                    .editor_failure(&target.instance, target.generation)
                    .unwrap_or_else(|| "Plugin editor unavailable".into());
                self.editors.failure = Some((target, detail));
            } else if !cancelled && matches!(grant, Grant::Open { shortcuts: true }) {
                self.editors.approved.push(target);
            }
            return;
        }
        if let Some(p) = &mut self.editors.pending
            && !p.cancelled
            && (p.target.revision != self.doc.revision
                || !self.hosts.contains(&p.target.instance, p.target.generation))
        {
            p.cancelled = true;
            if p.action == PluginEditorAction::EnableAutoSave {
                self.editors.failure = Some((
                    Target {
                        revision: self.doc.revision,
                        ..p.target.clone()
                    },
                    "Automatic saving was not enabled because the project or host changed.".into(),
                ));
            }
        }
        // Never synchronously drain an in-flight heartbeat in order to open.
        if let Some(p) = &self.editors.pending
            && !p.cancelled
            && p.action == PluginEditorAction::Open
            && !self
                .hosts
                .can_open_editor(&p.target.instance, p.target.generation)
        {
            return;
        }
        let Some((t, grant, permit)) = self.editors.finish() else {
            return;
        };
        let request = || -> Outcome<()> {
            self.check_editor_grant(&t, &grant)?;
            let (current, open) = self.editor_target(t.revision, &t.instance, t.generation)?;
            if current != t {
                return Err(denied());
            }
            if !matches!(grant, Grant::Reopen(_)) {
                self.verify_source()?;
            }
            match grant {
                Grant::AutoSave if open => self
                    .hosts
                    .set_auto_save(&t.instance, t.generation, true)
                    .map_err(invalid),
                Grant::Open { .. } | Grant::Reopen(_) if !open => {
                    let _lease = permit.commit().map_err(invalid)?;
                    use velto_protocol::editor_timeline::{Stage, Trace};
                    let trace = self
                        .editors
                        .launches
                        .iter()
                        .find(|l| l.matches(&t) && l.embedded && !l.cancelled)
                        .filter(|_| !cfg!(test))
                        .map(|l| Trace::engine(t.generation).request(l.ticket.id))
                        .unwrap_or_default();
                    trace.mark(if matches!(grant, Grant::Reopen(_)) {
                        Stage::ReuseGrant
                    } else {
                        Stage::OpenGrant
                    });
                    trace
                        .scope(|| {
                            self.hosts.begin_open_editor(
                                &t.instance,
                                t.generation,
                                self.editors.deferred(&t),
                            )
                        })
                        .map_err(invalid)
                }
                _ => Err(denied()),
            }
        };
        if let Err((_, error)) = request() {
            self.editors.failure = Some((t, error));
        } else if grant != Grant::AutoSave {
            self.editors.opening = Some(Opening {
                target: t,
                grant,
                cancelled: false,
            });
        }
    }

    pub(super) fn list_plugin_editors(&self) -> Outcome<Value> {
        let project = self.project()?;
        let mut result = json!({
            "revision": self.doc.revision, "project_id": project.id, "busy": self.hosts.busy()
        });
        result["editors"] = self.editor_status();
        Ok(result)
    }

    pub(in crate::session) fn editor_status(&self) -> Value {
        let mut views = serde_json::Map::new();
        let Ok(project) = self.project() else {
            return Value::Object(views);
        };
        let devices: std::collections::HashMap<_, _> = project
            .plugin_devices()
            .map(|(_, _, _, d)| (d.instance_id.as_str(), d))
            .collect();
        for row in self.hosts.editor_views() {
            let Some(t) = view(row, self.doc.revision) else {
                continue;
            };
            if !self.hosts.contains(row.instance, row.generation)
                || !devices.get(row.instance).is_some_and(|d| t.matches(d))
            {
                continue;
            }
            let error = self
                .editors
                .failure
                .as_ref()
                .filter(|(who, _)| *who == t)
                .map(|(_, e)| e);
            let pending = self.editors.pending(&t);
            let saving = pending
                && self
                    .editors
                    .pending
                    .as_ref()
                    .is_some_and(|p| p.action == PluginEditorAction::EnableAutoSave);
            views.insert(
                t.instance,
                json!({
                    "generation":row.generation, "editor_open":row.open,
                    "editor_metrics":row.metrics, "placement_pending":row.placement_pending,
                    "placement_error":row.placement_error, "editor_focused":row.focused,
                    "text_input":row.text_input, "can_auto_save":row.can_auto_save,
                    "auto_save":row.auto_save, "auto_save_error":row.auto_save_error,
                    "auto_save_pending":saving, "pending":pending, "error":error
                }),
            );
        }
        Value::Object(views)
    }
}

#[cfg(test)]
type Prompt = fn(Lang, &Target, PluginEditorAction, bool) -> Option<Grant>;

pub(super) fn confirm_ara(
    lang: Lang,
    revision: u64,
    instance: &str,
    generation: u64,
    binding: &crate::model::media::AraBinding,
    desktop: bool,
    settings: Option<std::path::PathBuf>,
    identity: Identity,
) -> Option<(bool, Permit)> {
    let target = Target {
        format: PluginFormat::Vst3,
        revision,
        instance: instance.into(),
        generation,
        module_id: binding.module_id.clone(),
        class_id: binding.class_id.clone(),
        fingerprint: binding.fingerprint.clone(),
    };
    let request = trust::Request { settings, identity };
    match confirm(
        lang,
        &target,
        PluginEditorAction::Open,
        desktop,
        Some(request),
    )? {
        (Grant::Open { shortcuts }, permit) => Some((shortcuts, permit)),
        _ => None,
    }
}

#[cfg(all(windows, target_arch = "x86_64", not(test)))]
fn confirm(
    lang: Lang,
    t: &Target,
    action: PluginEditorAction,
    desktop: bool,
    local: Option<trust::Request>,
) -> Option<(Grant, Permit)> {
    if action == PluginEditorAction::EnableAutoSave {
        return ask(lang, t, "Automatically save plug-in state changes when this editor loses focus or you close it from Velto? Each save adds an undo step. Approval ends when the view closes.").then(|| (Grant::AutoSave, Permit::once()));
    }
    if action != PluginEditorAction::Open {
        return None;
    }
    let permit = local?.confirm(lang, t)?;
    let grant = Grant::Open {
        shortcuts: desktop
            && t.format == PluginFormat::Vst3
            && ask(
                lang,
                t,
                "Allow desktop Undo and Redo shortcuts in this window's Velto frame until it closes? These use your project undo history. Plug-in controls keep their keys.",
            ),
    };
    Some((grant, permit))
}

#[cfg(all(windows, target_arch = "x86_64", not(test)))]
fn ask(lang: Lang, t: &Target, key: &str) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let table: Value =
        serde_json::from_str(include_str!("../../../assets/locales/plugins.zh-CN.json"))
            .unwrap_or_default();
    let question = if lang == Lang::Zh {
        table[key].as_str().unwrap_or(key)
    } else {
        key
    };
    let message = format!(
        "{question}\n\n{} · #{}\n{}\n{}\nSHA-256\n{}",
        t.instance.escape_debug(),
        t.generation,
        t.module_id.escape_debug(),
        t.class_id.escape_debug(),
        t.fingerprint.escape_debug()
    );
    let text = message.encode_utf16().chain([0]).collect::<Vec<_>>();
    // SAFETY: both strings remain NUL-terminated and live for the synchronous dialog.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            windows_sys::w!("Velto · Plug-in editor"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING | MB_SETFOREGROUND,
        ) == IDYES
    }
}

#[cfg(all(target_os = "macos", target_arch = "aarch64", not(test)))]
fn confirm(
    lang: Lang,
    t: &Target,
    action: PluginEditorAction,
    _: bool,
    _: Option<trust::Request>,
) -> Option<(Grant, Permit)> {
    if action != PluginEditorAction::Open
        || !matches!(t.format, PluginFormat::Clap | PluginFormat::Vst2)
    {
        return None;
    }
    let key = "Open this running plug-in’s Cocoa editor once? The worker runs with your macOS account privileges. Closing the view ends this approval.";
    let table: Value =
        serde_json::from_str(include_str!("../../../assets/locales/plugins.zh-CN.json")).ok()?;
    let question = if lang == Lang::Zh {
        table[key].as_str()?
    } else {
        key
    };
    let message = format!(
        "{question}\n\n{} · #{}\n{}\n{}\nSHA-256\n{}",
        t.instance.escape_debug(),
        t.generation,
        t.module_id.escape_debug(),
        t.class_id.escape_debug(),
        t.fingerprint.escape_debug()
    );
    crate::plugins::host::confirm_cocoa_editor(lang, &message)
        .then(|| (Grant::Open { shortcuts: false }, Permit::once()))
}

#[cfg(any(
    test,
    not(any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))
))]
fn confirm(
    _: Lang,
    _: &Target,
    _: PluginEditorAction,
    _: bool,
    _: Option<trust::Request>,
) -> Option<(Grant, Permit)> {
    None
}
