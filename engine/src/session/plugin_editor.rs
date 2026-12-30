//! Native views are owned by the host process. An open request can only consume
//! a fresh local decision for the same running instance, never a persisted grant.
use super::{Outcome, Session, invalid};
use crate::model::plugins::PluginFormat;
use crate::{
    api::PluginEditorAction,
    i18n::Lang,
    plugins::host::{EditorActivity, EditorPlacement, LocalDecision, SaveMode},
};
use serde_json::{Value, json};
use std::thread;
use velto_protocol::editor_surface::EditorSurface;
#[path = "plugin_editor/bindings.rs"]
mod bindings;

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

fn view(row: &Value, revision: u64, generation: u64) -> Option<(Target, bool)> {
    if row["editor_supported"] != true {
        return None;
    }
    Some((
        Target {
            format: serde_json::from_value(row["format"].clone()).ok()?,
            revision,
            instance: row["instance"].as_str()?.into(),
            generation,
            module_id: row["module_id"].as_str()?.into(),
            class_id: row["class_id"].as_str()?.into(),
            fingerprint: row["fingerprint"].as_str()?.into(),
        },
        row["editor_open"].as_bool()?,
    ))
}

fn target(list: &Value, instance: &str, generation: u64) -> Option<(Target, bool)> {
    if list["available"] != true {
        return None;
    }
    for host in list["hosts"].as_array()? {
        if host["generation"] != generation {
            continue;
        }
        for row in host["instances"].as_array()? {
            if row["instance"] != instance {
                continue;
            }
            return view(row, list["revision"].as_u64()?, generation);
        }
    }
    None
}

struct Approval {
    target: Target,
    action: PluginEditorAction,
    result: LocalDecision<Option<Grant>>,
    cancelled: bool,
}

#[derive(Debug, PartialEq)]
enum Grant {
    Open { shortcuts: bool },
    AutoSave,
}

// Approval has been consumed and the native worker now owns the open.
// An unrelated project edit can change revision while this call is in flight.
// The instance and host generation still identify the exact same window.
struct Opening {
    target: Target,
    shortcuts: bool,
    cancelled: bool,
}

impl Opening {
    fn matches(&self, t: &Target) -> bool {
        self.target.generation == t.generation && self.target.instance == t.instance
    }
}

#[derive(Default)]
pub(super) struct Editors {
    #[cfg(test)]
    prompt: Option<Prompt>,
    pending: Option<Approval>,
    opening: Option<Opening>,
    failure: Option<(Target, String)>,
    pub(super) history: std::collections::VecDeque<Value>,
    desktop: Option<bindings::Desktop>,
    desktop_process: std::sync::Weak<std::sync::Mutex<std::process::Child>>,
    approved: Vec<Target>,
    pub(super) grants: super::plugin_host::NativeGrants,
}

impl Editors {
    fn expire_requests(&mut self, epoch: Option<u64>) {
        // Cancel even while the dialog or the native constructor is busy.
        // The eventual reply must still be drained, never applied later.
        if let Some(p) = &mut self.pending {
            p.cancelled |= !self.grants.allows(p.target.generation, epoch);
        }
        if let Some(o) = &mut self.opening {
            o.cancelled |= !self.grants.allows(o.target.generation, epoch);
        }
        self.approved
            .retain(|t| self.grants.allows(t.generation, epoch));
    }

    fn pending(&self, target: &Target) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| !p.cancelled && p.target == *target)
            || self.opening.as_ref().is_some_and(|o| o.matches(target))
    }

    fn begin(
        &mut self,
        target: Target,
        action: PluginEditorAction,
        lang: Lang,
        trusted_desktop: bool,
    ) -> Outcome<()> {
        if self.pending.is_some() || self.opening.is_some() {
            return Err(("busy", "An editor request is already pending.".into()));
        }
        let desktop = self.desktop.is_some();
        let result = if trusted_desktop && action == PluginEditorAction::Open {
            LocalDecision::TrustedDesktop(Some(Grant::Open {
                shortcuts: desktop && target.format == PluginFormat::Vst3,
            }))
        } else {
            let display = target.clone();
            let prompt: Prompt = confirm;
            #[cfg(test)]
            let prompt = self.prompt.unwrap_or(prompt);
            let handle = thread::Builder::new()
                .name("plugin-editor-approval".into())
                .spawn(move || prompt(lang, &display, action, desktop))
                .map_err(super::io_error)?;
            LocalDecision::Prompt(handle)
        };
        self.failure = None;
        self.pending = Some(Approval {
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
        trusted_desktop: bool,
    ) -> Outcome<Option<&'static str>> {
        use PluginEditorAction::*;
        match action {
            Open if !open => self.begin(identity.clone(), action, lang, trusted_desktop)?,
            EnableAutoSave | Focus if !open => return Err(invalid("The plugin editor is closed.")),
            EnableAutoSave => self.begin(identity.clone(), action, lang, trusted_desktop)?,
            Close | DisableAutoSave => {
                if let Some(p) = &mut self.pending
                    && p.target == *identity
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
                    return Ok(Some("close"));
                }
            }
            Focus => return Ok(Some("focus")),
            Open => {}
        }
        Ok(None)
    }

    fn finish(&mut self) -> Option<(Target, Grant)> {
        if !self.pending.as_ref()?.result.is_finished() {
            return None;
        }
        let p = self.pending.take()?;
        let approved = p.result.resolve().ok().flatten();
        if p.cancelled {
            return None;
        }
        let Some(grant) = approved else {
            self.failure = Some((p.target, "Editor request declined.".into()));
            return None;
        };
        Some((p.target, grant))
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
        if !self.trusted_desktop() || self.connection != self.desktop_connection {
            return Err(denied());
        }
        let desktop = self.editor_desktop()?.ok_or_else(denied)?;
        self.check(revision)?;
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
            target(&self.hosts.list(revision), instance, generation).ok_or_else(denied)?;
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
        client: &str,
    ) -> Outcome<Value> {
        use PluginEditorAction::*;
        // A client label can suppress a prompt. It can never approve one.
        if !matches!(client, "gui" | "cli") {
            return Err(denied());
        }
        let trusted_desktop = client == "gui" && self.trusted_desktop();
        let (identity, open) = self.editor_target(revision, instance, generation)?;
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
        if (action == Open && !open) || action == EnableAutoSave {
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
            trusted_desktop,
        )? {
            if action == Close && self.hosts.auto_save_enabled(instance, generation) {
                self.save_host_state(instance, generation, SaveMode::Close)?;
            }
            self.hosts
                .editor(instance, generation, command)
                .map_err(invalid)?;
        }
        Ok(
            json!({"revision":self.doc.revision,"instance":instance,"generation":generation,"pending":self.editors.pending(&identity),
                "auto_save":self.hosts.auto_save_enabled(instance,generation)}),
        )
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
        self.poll_editor_preview();
    }

    fn poll_editor_requests(&mut self) {
        self.editors.expire_requests(self.draft_epoch());
        if let Some(opening) = self.editors.opening.as_ref() {
            let t = &opening.target;
            if self.hosts.opening_editor(&t.instance, t.generation) {
                return;
            }
            let Opening {
                mut target,
                shortcuts,
                cancelled,
            } = self.editors.opening.take().unwrap();
            let cancelled = cancelled
                || self
                    .check_native_save(&target.instance, target.generation)
                    .is_err();
            target.revision = self.doc.revision;
            if !self.hosts.contains(&target.instance, target.generation) {
                return;
            }
            let open = self
                .hosts
                .editor_info(&target.instance, target.generation)
                .is_some();
            if cancelled && open {
                if let Err(e) = self
                    .hosts
                    .editor(&target.instance, target.generation, "close")
                {
                    self.editors.failure = Some((target, e));
                }
            } else if !cancelled && !open {
                self.editors.failure = Some((target, "Plugin editor unavailable".into()));
            } else if !cancelled && shortcuts {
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
        let Some((t, grant)) = self.editors.finish() else {
            return;
        };
        let mut request = || -> Outcome<()> {
            self.check_native_save(&t.instance, t.generation)?;
            let (current, open) = self.editor_target(t.revision, &t.instance, t.generation)?;
            if current != t {
                return Err(denied());
            }
            self.verify_source()?;
            match grant {
                Grant::AutoSave if open => self
                    .hosts
                    .set_auto_save(&t.instance, t.generation, true)
                    .map_err(invalid),
                Grant::Open { .. } if !open => self
                    .hosts
                    .begin_open_editor(&t.instance, t.generation)
                    .map_err(invalid),
                _ => Err(denied()),
            }
        };
        if let Err((_, error)) = request() {
            self.editors.failure = Some((t, error));
        } else if let Grant::Open { shortcuts } = grant {
            self.editors.opening = Some(Opening {
                target: t,
                shortcuts,
                cancelled: false,
            });
        }
    }

    pub(in crate::session) fn editor_status(&self) -> Value {
        let list = self.hosts.list(self.doc.revision);
        let mut views = serde_json::Map::new();
        if list["available"] != true || list["revision"] != self.doc.revision {
            return Value::Object(views);
        }
        let Ok(project) = self.project() else {
            return Value::Object(views);
        };
        let devices: std::collections::HashMap<_, _> = project
            .plugin_devices()
            .map(|(_, _, _, d)| (d.instance_id.as_str(), d))
            .collect();
        for host in list["hosts"].as_array().into_iter().flatten() {
            let Some(generation) = host["generation"].as_u64() else {
                continue;
            };
            for row in host["instances"].as_array().into_iter().flatten() {
                let Some(id) = row["instance"].as_str() else {
                    continue;
                };
                let Some((t, open)) = view(row, self.doc.revision, generation) else {
                    continue;
                };
                if !self.hosts.contains(id, generation)
                    || !devices.get(id).is_some_and(|d| t.matches(d))
                {
                    continue;
                }
                let error = self
                    .editors
                    .failure
                    .as_ref()
                    .filter(|(who, _)| *who == t)
                    .map(|(_, e)| e);
                views.insert(id.into(),json!({"generation":generation,"editor_open":open,
                    "editor_metrics":row["editor_metrics"],
                    "placement_pending":self.hosts.placement_pending(id, generation),
                    "placement_error":self.hosts.placement_error(id, generation),
                    "editor_focused":row["editor_focused"] == true,"text_input":row["text_input"] != false,
                    "can_auto_save":row["can_auto_save"],"auto_save":row["auto_save"],"auto_save_error":row["auto_save_error"],
                    "auto_save_pending":self.editors.pending(&t) && self.editors.pending.as_ref().is_some_and(|p|p.action == PluginEditorAction::EnableAutoSave),
                    "pending":self.editors.pending(&t),"error":error}));
            }
        }
        Value::Object(views)
    }
}

type Prompt = fn(Lang, &Target, PluginEditorAction, bool) -> Option<Grant>;

#[cfg(all(windows, target_arch = "x86_64", not(test)))]
fn confirm(lang: Lang, t: &Target, action: PluginEditorAction, desktop: bool) -> Option<Grant> {
    if action == PluginEditorAction::EnableAutoSave {
        return ask(lang, t, "Automatically save plug-in state changes when this editor loses focus or you close it from Velto? Each save adds an undo step. Approval ends when the view closes.").then_some(Grant::AutoSave);
    }
    if !ask(
        lang,
        t,
        "Open this running plug-in's native editor once? The separate host runs with your Windows account privileges. Closing the view ends this approval.",
    ) {
        return None;
    }
    Some(Grant::Open {
        shortcuts: desktop
            && t.format == PluginFormat::Vst3
            && ask(
                lang,
                t,
                "Allow desktop Undo and Redo shortcuts in this window's Velto frame until it closes? These use your project undo history. Plug-in controls keep their keys.",
            ),
    })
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

#[cfg(any(test, not(all(windows, target_arch = "x86_64"))))]
fn confirm(_: Lang, _: &Target, _: PluginEditorAction, _: bool) -> Option<Grant> {
    None
}
