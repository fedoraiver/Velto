//! Native views are owned by the host process. An open request can only consume
//! a fresh local decision for the same running instance, never a persisted grant.
use super::{Outcome, Session, invalid};
use crate::model::plugins::PluginFormat;
use crate::{api::PluginEditorAction, i18n::Lang};
use serde_json::{Value, json};
use std::thread::{self, JoinHandle};
#[path = "plugin_editor/bindings.rs"]
mod bindings;

#[cfg(test)]
#[path = "plugin_editor/tests.rs"]
mod tests;

fn denied() -> (&'static str, String) {
    (
        "denied",
        "A running instance and separate local editor approval are required.".into(),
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
                PluginFormat::Vst3 => device.class_id.eq_ignore_ascii_case(&self.class_id),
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
    result: JoinHandle<Option<bool>>,
    cancelled: bool,
}

#[derive(Default)]
pub(super) struct Editors {
    pending: Option<Approval>,
    failure: Option<(Target, String)>,
    desktop: Option<bindings::Desktop>,
    approved: Vec<Target>,
}

impl Editors {
    fn pending(&self, target: &Target) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| !p.cancelled && p.target == *target)
    }

    fn begin(
        &mut self,
        target: Target,
        lang: Lang,
        prompt: fn(Lang, &Target, bool) -> Option<bool>,
    ) -> Outcome<()> {
        if self.pending.is_some() {
            return Err(("busy", "An editor confirmation is already pending.".into()));
        }
        let display = target.clone();
        let desktop = self.desktop.is_some();
        let result = thread::Builder::new()
            .name("plugin-editor-approval".into())
            .spawn(move || prompt(lang, &display, desktop))
            .map_err(super::io_error)?;
        self.failure = None;
        self.pending = Some(Approval {
            target,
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
        prompt: fn(Lang, &Target, bool) -> Option<bool>,
    ) -> Outcome<Option<&'static str>> {
        use PluginEditorAction::*;
        match action {
            Open if !open => self.begin(identity.clone(), lang, prompt)?,
            Close => {
                if let Some(p) = &mut self.pending
                    && p.target == *identity
                {
                    p.cancelled = true;
                }
                if open {
                    return Ok(Some("close"));
                }
            }
            Focus if !open => return Err(invalid("The plugin editor is closed.")),
            Focus => return Ok(Some("focus")),
            Open => {}
        }
        Ok(None)
    }

    fn finish(&mut self) -> Option<(Target, bool)> {
        if !self.pending.as_ref()?.result.is_finished() {
            return None;
        }
        let p = self.pending.take()?;
        let approved = p.result.join().ok().flatten();
        if p.cancelled {
            return None;
        }
        let Some(shortcuts) = approved else {
            self.failure = Some((p.target, "Editor request declined.".into()));
            return None;
        };
        Some((p.target, shortcuts))
    }
}

impl Session {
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
        // A client label can suppress a prompt. It can never approve one.
        if !matches!(client, "gui" | "cli") {
            return Err(denied());
        }
        let (identity, open) = self.editor_target(revision, instance, generation)?;
        if action != PluginEditorAction::Close {
            self.verify_source()?;
        }
        if let Some(command) =
            self.editors
                .request(&identity, open, action, self.settings.language(), confirm)?
        {
            self.hosts
                .editor(instance, generation, command)
                .map_err(invalid)?;
        }
        Ok(
            json!({"revision":revision,"instance":instance,"generation":generation,"pending":self.editors.pending(&identity)}),
        )
    }

    pub(super) fn poll_plugin_editor(&mut self) {
        if let Some(p) = &mut self.editors.pending
            && (p.target.revision != self.doc.revision
                || !self.hosts.contains(&p.target.instance, p.target.generation))
        {
            p.cancelled = true;
        }
        let Some((t, shortcuts)) = self.editors.finish() else {
            return;
        };
        let mut request = || -> Outcome<()> {
            let current = self.editor_target(t.revision, &t.instance, t.generation)?;
            if current.0 != t || current.1 {
                return Err(denied());
            }
            self.verify_source()?;
            self.hosts
                .editor(&t.instance, t.generation, "open")
                .map_err(invalid)
        };
        if let Err((_, error)) = request() {
            self.editors.failure = Some((t, error));
        } else if shortcuts {
            self.editors.approved.push(t);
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
                    "editor_focused":row["editor_focused"] == true,"text_input":row["text_input"] != false,
                    "pending":self.editors.pending(&t),"error":error}));
            }
        }
        Value::Object(views)
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn confirm(lang: Lang, t: &Target, desktop: bool) -> Option<bool> {
    if !ask(
        lang,
        t,
        "Open this running plug-in's native editor once? The separate host runs with your Windows account privileges. Closing the view ends this approval.",
    ) {
        return None;
    }
    Some(
        desktop
            && t.format == PluginFormat::Vst3
            && ask(
                lang,
                t,
                "Allow desktop Undo and Redo shortcuts in this window's Velto frame until it closes? These affect shared project history. Plug-in controls keep their keys.",
            ),
    )
}

#[cfg(all(windows, target_arch = "x86_64"))]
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

#[cfg(not(all(windows, target_arch = "x86_64")))]
fn confirm(_: Lang, _: &Target, _: bool) -> Option<bool> {
    None
}
