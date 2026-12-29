use crate::tr;
use egui::{Button, TextEdit, Ui};
use serde_json::{Value, json};
use std::path::Path;
use velto_protocol::Document;

#[derive(Default)]
pub(crate) struct PackageControls {
    package: Value,
    path: String,
    source: String,
    #[cfg(windows)]
    association: association::Controls,
}

impl PackageControls {
    pub(crate) fn sync(&mut self, package: &Value) {
        if self.package["path"] != package["path"]
            || self.package["media_mode"] != package["media_mode"]
        {
            self.path.clear();
            self.source.clear();
        }
        if self.package != *package {
            self.package.clone_from(package);
        }
    }

    fn relink(&self, revision: u64) -> Result<Value, &'static str> {
        if !self.package["path"].is_string() || self.package["media_mode"] != "symlink" {
            return Err("Open a package with symbolic links to repair media links.");
        }
        let path = self.path.trim();
        let source = self.source.trim();
        if !path.strip_prefix("Media/").is_some_and(|name| {
            !matches!(name, "" | "." | "..")
                && !name.contains(['/', '\\', ':'])
                && !name.chars().any(char::is_control)
        }) {
            return Err("Enter the relative link path, for example Media/0001-voice.wav.");
        }
        if !Path::new(source).is_absolute() || source.chars().any(char::is_control) {
            return Err("Enter the absolute path to the original file.");
        }
        Ok(json!({"op":"relink_media_link","revision":revision,"path":path,"source":source}))
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let t = |key: &str| tr(zh, key);
        #[cfg(windows)]
        {
            self.association.show(ui, zh);
            ui.separator();
        }

        ui.strong(t("Current package"));
        if let Some(error) = self.package["error"].as_str() {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let Some(file) = self.package["path"].as_str() else {
            ui.label(t("No project package is open."));
            return None;
        };
        ui.label(file);
        if self.package["dirty"] == true {
            ui.colored_label(ui.visuals().warn_fg_color, t("Unsaved package changes"));
        }
        if self.package["media_mode"] != "symlink" {
            ui.label(t("Direct copy"));
            return None;
        }
        ui.label(t("Symbolic links"));
        ui.separator();
        ui.strong(t("Repair a media link"));
        ui.label(t("Use an authorized file with exactly the same bytes. Relinking leaves the original intact and adds no undo step."));
        let links = &self.package["links"];
        if let Some(error) = links["error"].as_str().or_else(|| links.as_str()) {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if let Some(files) = links.as_array().or_else(|| links["files"].as_array())
            && !files.is_empty()
        {
            ui.collapsing(t("Package media links"), |ui| {
                for file in files {
                    if let Some(path) = file["path"].as_str().or_else(|| file.as_str())
                        && ui.selectable_label(self.path == path, path).clicked()
                    {
                        self.path = path.to_owned();
                        self.source.clear();
                    }
                    if let Some(error) = file["error"].as_str() {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                }
            });
        }
        ui.label(t("Link path in package"));
        ui.add(
            TextEdit::singleline(&mut self.path)
                .hint_text("Media/0001-voice.wav")
                .desired_width(f32::INFINITY),
        );
        ui.label(t("Absolute path to the original"));
        ui.add(TextEdit::singleline(&mut self.source).desired_width(f32::INFINITY));
        let request = self.relink(doc.revision);
        if let Err(message) = request
            && (!self.path.is_empty() || !self.source.is_empty())
        {
            ui.colored_label(ui.visuals().warn_fg_color, t(message));
        }
        if ui
            .add_enabled(request.is_ok(), Button::new(t("Relink original")))
            .clicked()
        {
            return request.ok();
        }
        None
    }
}

#[cfg(any(windows, test))]
mod association {
    use serde::Deserialize;
    use serde_json::Value;
    use std::path::{Path, PathBuf};

    #[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
    #[serde(rename_all = "lowercase")]
    enum State {
        Absent,
        Installed,
        Conflict,
    }

    #[derive(Deserialize)]
    struct Status {
        state: State,
        owned: bool,
        ready: bool,
        error: Option<String>,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Action {
        Status,
        Install,
        Remove,
    }

    impl Action {
        fn authorized(self, status: Option<&Status>, confirmation: Option<Self>) -> bool {
            self == Self::Status
                || (confirmation == Some(self) && status.is_some_and(|s| s.allows(self)))
        }
    }

    impl Status {
        fn allows(&self, action: Action) -> bool {
            match action {
                Action::Status => true,
                Action::Install => {
                    self.error.is_none()
                        && (self.state == State::Absent
                            || (self.state == State::Installed && self.owned && !self.ready))
                }
                // An incomplete or conflicting registration can still have owned entries.
                Action::Remove => self.owned,
            }
        }
    }

    fn parse(success: bool, stdout: &[u8], stderr: &[u8]) -> Result<Status, String> {
        let reply = serde_json::from_slice::<Value>(stdout).unwrap_or_default();
        if !success || reply["ok"] != true {
            let detail = String::from_utf8_lossy(stderr);
            let message = reply["error"].as_str().unwrap_or(detail.trim());
            return Err(if message.is_empty() {
                "Could not check the file association.".into()
            } else {
                message.to_owned()
            });
        }
        serde_json::from_value(reply["result"].clone())
            .map_err(|e| format!("Invalid association status: {e}"))
    }

    fn script_path(exe: &Path) -> Option<PathBuf> {
        let dir = exe.parent()?;
        let target = dir.parent()?;
        if !matches!(dir.file_name()?.to_str()?, "use" | "debug")
            || target.file_name()? != "target"
            || !exe.file_name()?.eq_ignore_ascii_case("velto-ui.exe")
        {
            return None;
        }
        Some(
            target
                .parent()?
                .join("tools")
                .join("Velto-FileAssociation.ps1"),
        )
    }

    #[cfg(windows)]
    fn run(action: Action) -> Result<Status, String> {
        use std::{env, os::windows::process::CommandExt, process::Command};

        let exe = env::current_exe().map_err(|e| e.to_string())?;
        let script = script_path(&exe).ok_or("Run Velto from target/use or target/debug.")?;
        let windows = env::var_os("SystemRoot")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or("Could not locate Windows PowerShell.")?;
        let output = Command::new(windows.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
            .args(["-NoProfile", "-NonInteractive", "-File"])
            .arg(script)
            .arg("-Action")
            .arg(match action {
                Action::Status => "Status",
                Action::Install => "Install",
                Action::Remove => "Remove",
            })
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .output()
            .map_err(|e| e.to_string())?;
        parse(output.status.success(), &output.stdout, &output.stderr)
    }

    #[cfg(windows)]
    #[derive(Default)]
    pub(super) struct Controls {
        status: Option<Result<Status, String>>,
        confirm: Option<Action>,
        pending: Option<std::sync::mpsc::Receiver<Result<Status, String>>>,
    }

    #[cfg(windows)]
    impl Controls {
        fn start(&mut self, action: Action, ctx: &egui::Context) {
            let status = self.status.as_ref().and_then(|result| result.as_ref().ok());
            if self.pending.is_some() || !action.authorized(status, self.confirm) {
                return;
            }
            self.confirm = None;
            self.status = None;
            let (tx, rx) = std::sync::mpsc::channel();
            let ctx = ctx.clone();
            match std::thread::Builder::new()
                .name("package-association".into())
                .spawn(move || {
                    let _ = tx.send(run(action));
                    ctx.request_repaint();
                }) {
                Ok(_) => self.pending = Some(rx),
                Err(e) => self.status = Some(Err(e.to_string())),
            }
        }

        pub(super) fn show(&mut self, ui: &mut egui::Ui, zh: bool) {
            use std::sync::mpsc::TryRecvError;
            let t = |key: &str| crate::tr(zh, key);
            ui.strong(t("Windows file association (.veltopack)"));
            if let Some(rx) = &self.pending {
                self.status = Some(match rx.try_recv() {
                    Ok(reply) => reply,
                    Err(TryRecvError::Empty) => {
                        ui.spinner();
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(250));
                        return;
                    }
                    Err(TryRecvError::Disconnected) => {
                        Err("File association worker stopped.".into())
                    }
                });
                self.pending = None;
            }
            if ui.button(t("Check association")).clicked() {
                self.start(Action::Status, ui.ctx());
                return;
            }
            let status = match &self.status {
                Some(Ok(status)) => status,
                Some(Err(error)) => {
                    ui.colored_label(ui.visuals().error_fg_color, t(error));
                    return;
                }
                None => return,
            };
            ui.label(t(match status.state {
                State::Absent => "Association not installed or incomplete",
                State::Installed if status.ready => "Association installed",
                State::Installed => "Association installed but the helper or engine is missing.",
                State::Conflict => "Association conflict. Existing values will be preserved.",
            }));
            if let Some(error) = &status.error {
                ui.colored_label(ui.visuals().warn_fg_color, error);
            }
            if let Some(action) = self.confirm {
                let (prompt, confirm) = if action == Action::Install {
                    (
                        "Register Velto to open .veltopack files for this Windows account?",
                        "Confirm installation",
                    )
                } else {
                    (
                        "Remove only this installation’s file association entries for this Windows account?",
                        "Confirm removal",
                    )
                };
                ui.label(t(prompt));
                ui.horizontal_wrapped(|ui| {
                    if ui.button(t("Cancel")).clicked() {
                        self.confirm = None;
                    } else if ui.button(t(confirm)).clicked() {
                        self.start(action, ui.ctx());
                    }
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    if status.allows(Action::Install)
                        && ui.button(t("Install association")).clicked()
                    {
                        self.confirm = Some(Action::Install);
                    }
                    if status.allows(Action::Remove) && ui.button(t("Remove association")).clicked()
                    {
                        self.confirm = Some(Action::Remove);
                    }
                });
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn ownership_and_conflicts_are_independent() {
            for (state, owned, ready, install, remove) in [
                ("absent", false, false, true, false),
                ("absent", true, true, true, true),
                ("installed", true, true, false, true),
                ("installed", true, false, true, true),
                ("conflict", false, true, false, false),
                ("conflict", true, true, false, true),
            ] {
                let reply = serde_json::json!({"ok":true, "result":{
                    "state":state, "owned":owned, "ready":ready, "error":null
                }});
                let status = parse(true, reply.to_string().as_bytes(), b"").unwrap();
                assert!(Action::Status.authorized(None, None));
                for (action, expected) in [(Action::Install, install), (Action::Remove, remove)] {
                    assert!(!action.authorized(None, Some(action)));
                    assert!(!action.authorized(Some(&status), None));
                    assert_eq!(action.authorized(Some(&status), Some(action)), expected);
                }
                assert!(!Action::Remove.authorized(Some(&status), Some(Action::Install)));
            }
        }

        #[test]
        fn failed_or_incomplete_results_do_not_enable_actions() {
            assert_eq!(
                parse(false, br#"{"ok":false,"error":"conflict"}"#, b"")
                    .err()
                    .as_deref(),
                Some("conflict")
            );
            assert!(parse(true, br#"{"ok":true,"result":{"state":"absent"}}"#, b"").is_err());
            assert!(
                parse(
                    false,
                    br#"{"ok":true,"result":{"state":"installed","owned":true,"ready":true}}"#,
                    b""
                )
                .is_err()
            );
        }

        #[test]
        fn resolves_only_supported_installation_layouts() {
            let root = Path::new("Velto & tools");
            for dir in ["use", "debug"] {
                let exe = root.join("target").join(dir).join("velto-ui.exe");
                assert_eq!(
                    script_path(&exe),
                    Some(root.join("tools/Velto-FileAssociation.ps1"))
                );
            }
            assert!(script_path(Path::new("other/debug/velto-ui.exe")).is_none());
            assert!(script_path(Path::new("target/release/velto-ui.exe")).is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relink_uses_the_current_revision_and_forgets_paths_on_switch() {
        let mut controls = PackageControls::default();
        let mut package = json!({"path":"A.veltopack","media_mode":"symlink","links":null});
        controls.sync(&package);
        controls.path = "Media/0001-voice.wav".into();
        controls.source = if cfg!(windows) {
            r"C:\My files\voice.wav"
        } else {
            "/My files/voice.wav"
        }
        .into();
        package["error"] = json!("Original missing");
        controls.sync(&package);
        assert_eq!(
            controls.relink(18).unwrap(),
            json!({
                "op":"relink_media_link","revision":18,"path":"Media/0001-voice.wav","source":controls.source
            })
        );
        package["path"] = json!("B.veltopack");
        controls.sync(&package);
        assert!(controls.path.is_empty() && controls.source.is_empty());
        controls.sync(&Value::Null);
        assert!(controls.relink(19).is_err());
    }

    #[test]
    fn rejects_traversal_relative_originals_and_copied_media() {
        let mut controls = PackageControls::default();
        controls.sync(&json!({"path":"A.veltopack","media_mode":"symlink"}));
        controls.source = if cfg!(windows) {
            r"C:\voice.wav"
        } else {
            "/voice.wav"
        }
        .into();
        for path in [
            "voice.wav",
            "Media/../voice.wav",
            r"Media/..\voice.wav",
            "Media/",
        ] {
            controls.path = path.into();
            assert!(controls.relink(5).is_err());
        }
        controls.path = "Media/0001-voice.wav".into();
        controls.source = "voice.wav".into();
        assert!(controls.relink(5).is_err());
        controls.sync(&json!({"path":"A.veltopack","media_mode":"copy"}));
        assert!(controls.relink(5).is_err());
    }
}
