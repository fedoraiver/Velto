use crate::{tr, widgets};
use egui::{Button, Context, TextEdit, Ui};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};

#[derive(Deserialize)]
struct Session {
    session_id: String,
    project: String,
    desktop: bool,
    port: u16,
    pid: u32,
    build: Value,
}

#[derive(Deserialize)]
struct Listing {
    sessions: Vec<Session>,
}

enum Reply {
    Listing(Listing),
    Changed(&'static str),
}

fn run(request: Value) -> Result<Reply, String> {
    let notice = match request["op"].as_str() {
        Some("open_session") => Some("Project opened in its desktop window."),
        Some("show_session") => Some("Desktop window requested."),
        Some("close_session") => Some("Session closed."),
        _ => None,
    };
    let result = velto_protocol::manager::request(request)?;
    if let Some(notice) = notice {
        return Ok(Reply::Changed(notice));
    }
    serde_json::from_value(result)
        .map(Reply::Listing)
        .map_err(|error| format!("Invalid session list: {error}"))
}

#[derive(Default)]
pub(super) struct Manager {
    listing: Option<Listing>,
    pending: Option<Receiver<Result<Reply, String>>>,
    path: String,
    create: bool,
    base_file: String,
    media_dirs: Vec<String>,
    closing: Option<String>,
    error: Option<String>,
    notice: Option<&'static str>,
}

pub(crate) fn open_request(
    file: &str,
    path: &str,
    create: bool,
    media_dirs: &[String],
) -> Result<Value, &'static str> {
    let path = Path::new(path.trim());
    if path.file_name().is_none() {
        return Err("Enter a project file name.");
    }
    let mut project = Path::new(file).parent().unwrap_or(Path::new("")).join(path);
    if !project.is_absolute() {
        return Err("Enter an absolute project path.");
    }
    if create && project.extension().is_none() {
        project.set_extension("velto");
    }
    let ext = project
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("");
    if !ext.eq_ignore_ascii_case("velto") && (create || !ext.eq_ignore_ascii_case("veltopack")) {
        return Err(if create {
            "New projects must use .velto."
        } else {
            "Choose a .velto or .veltopack file."
        });
    }
    if media_dirs.iter().any(|dir| !Path::new(dir).is_absolute()) {
        return Err("Enter an absolute path for each media folder or remove the empty row.");
    }
    Ok(json!({
        "op": "open_session",
        "project": project,
        "desktop": true,
        "create": create,
        "media_dirs": media_dirs,
    }))
}

impl Manager {
    fn start(&mut self, ctx: &Context, request: Value) {
        self.closing = None;
        self.error = None;
        self.notice = None;
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        match thread::Builder::new()
            .name("session-manager".into())
            .spawn(move || {
                let _ = tx.send(run(request));
                ctx.request_repaint();
            }) {
            Ok(_) => self.pending = Some(rx),
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn poll(&mut self, ctx: &Context) {
        let Some(rx) = &self.pending else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(250));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("Session manager worker stopped.".into()),
        };
        self.pending = None;
        match result {
            Err(error) => self.error = Some(error),
            Ok(Reply::Changed(notice)) => {
                self.listing = None;
                self.start(ctx, json!({"op":"list_sessions"}));
                self.notice = Some(notice);
            }
            Ok(Reply::Listing(listing)) => self.listing = Some(listing),
        }
    }

    fn media_folders(&mut self, ui: &mut Ui, zh: bool) {
        let t = |s: &str| tr(zh, s);
        if ui
            .add_enabled(
                !self.path.trim().is_empty(),
                Button::new(t("Add media folder")),
            )
            .clicked()
        {
            self.media_dirs.push(String::new());
        }
        if self.media_dirs.is_empty() {
            return;
        }
        ui.weak(t("Allow this session to read media from these folders. For linked packages, add only the folders you trust."));
        let mut remove = None;
        for (index, dir) in self.media_dirs.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                widgets::text_field(
                    ui,
                    TextEdit::singleline(dir)
                        .hint_text(t("Absolute folder path"))
                        .desired_width((ui.available_width() - 155.).max(60.)),
                );
                #[cfg(windows)]
                if ui.button(t("Browse")).clicked()
                    && let Some(folder) = rfd::FileDialog::new().pick_folder()
                {
                    *dir = folder.to_string_lossy().into_owned();
                }
                if ui.button(t("Remove")).clicked() {
                    remove = Some(index);
                }
            });
        }
        if let Some(index) = remove {
            self.media_dirs.remove(index);
        }
    }

    fn project(&mut self, ui: &mut Ui, file: &str, zh: bool) {
        let t = |s: &str| tr(zh, s);
        let previous_mode = self.create;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.create, false, t("Open project"));
            ui.selectable_value(&mut self.create, true, t("New project"));
        });
        let mut changed = previous_mode != self.create || self.base_file != file;
        ui.horizontal(|ui| {
            let hint = if self.create {
                "name.velto"
            } else {
                ".velto / .veltopack"
            };
            changed |= widgets::text_field(
                ui,
                TextEdit::singleline(&mut self.path)
                    .hint_text(hint)
                    .desired_width((ui.available_width() - 90.).max(60.)),
            )
            .changed();
            #[cfg(windows)]
            if ui.button(t("Browse")).clicked() {
                let mut dialog = rfd::FileDialog::new();
                if let Some(dir) = Path::new(file).parent() {
                    dialog = dialog.set_directory(dir);
                }
                let path = if self.create {
                    dialog.add_filter("Velto", &["velto"]).save_file()
                } else {
                    dialog
                        .add_filter("Velto", &["velto", "veltopack"])
                        .pick_file()
                };
                if let Some(path) = path {
                    self.path = path.to_string_lossy().into_owned();
                    changed = true;
                }
            }
        });
        if changed {
            file.clone_into(&mut self.base_file);
            self.media_dirs.clear();
            self.error = None;
            self.notice = None;
        }
        ui.weak(t("Relative paths use the current project folder."));
        self.media_folders(ui, zh);
        let action = if self.create {
            "Create project"
        } else {
            "Open or focus"
        };
        if ui
            .add_enabled(!self.path.trim().is_empty(), Button::new(t(action)))
            .clicked()
        {
            match open_request(file, &self.path, self.create, &self.media_dirs) {
                Ok(request) => self.start(ui.ctx(), request),
                Err(error) => self.error = Some(error.into()),
            }
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, file: &str, current: Option<&str>, zh: bool) {
        let t = |s: &str| tr(zh, s);
        self.poll(ui.ctx());
        if self.listing.is_none() && self.error.is_none() && self.pending.is_none() {
            self.start(ui.ctx(), json!({"op":"list_sessions"}));
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(super::label(zh));
            if ui
                .add_enabled(self.pending.is_none(), Button::new(t("Refresh")))
                .clicked()
            {
                self.start(ui.ctx(), json!({"op":"list_sessions"}));
            }
            if self.pending.is_some() {
                ui.spinner();
                ui.weak(t("Waiting for the session manager…"));
            } else if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, t(error));
            } else if let Some(notice) = self.notice {
                ui.weak(t(notice));
            }
        });
        ui.add_enabled_ui(self.pending.is_none(), |ui| self.project(ui, file, zh));
        let Some(listing) = &self.listing else { return };
        if listing.sessions.is_empty() {
            ui.weak(t("No managed sessions."));
        }
        let mut command = None;
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            for row in &listing.sessions {
                let id = &row.session_id;
                ui.push_id(id, |ui| {
                    ui.separator();
                    if current == Some(id.as_str()) {
                        ui.strong(t("Current session"));
                    }
                    ui.label(&row.project);
                    ui.monospace(id);
                    let build = row.build["commit"].as_str().unwrap_or("?");
                    ui.weak(format!("{} {}  ·  PID {}  ·  {} {build}",
                        t("Port"), row.port, row.pid, t("Engine")));
                    if self.closing.as_ref() == Some(id) {
                        ui.colored_label(ui.visuals().warn_fg_color,
                            t("Close this session for everyone? Save any drafts first. Busy sessions cannot be closed."));
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(t("Confirm close")).clicked() {
                                command = Some(json!({"op":"close_session", "session_id":id}));
                            }
                            if ui.button(t("Cancel")).clicked() {
                                self.closing = None;
                            }
                        });
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(t(if row.desktop { "Focus desktop" } else { "Open desktop" })).clicked() {
                                command = Some(json!({"op":"show_session", "session_id":id}));
                            }
                            if ui.button(t("Copy session ID")).clicked() {
                                ui.ctx().copy_text(id.clone());
                            }
                            if ui.button(t("Close session…")).clicked() {
                                self.closing = Some(id.clone());
                            }
                        });
                    }
                });
            }
        });
        if let Some(command) = command {
            self.start(ui.ctx(), command);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_requests_only_include_explicit_media_folders() {
        let root = Path::new(if cfg!(windows) {
            r"D:\projects"
        } else {
            "/projects"
        });
        let current = root.join("current.velto");
        let file = current.to_str().unwrap();
        assert_eq!(
            open_request(file, "new", true, &[]).unwrap(),
            json!({"op":"open_session","project":root.join("new.velto"),
                "create":true,"desktop":true,"media_dirs":[]})
        );
        let dirs = [root.join("media").to_str().unwrap().to_owned()];
        let package = open_request(file, "linked.veltopack", false, &dirs).unwrap();
        assert_eq!(package["project"], json!(root.join("linked.veltopack")));
        assert_eq!(package["media_dirs"], json!(dirs));
        assert_eq!(package["create"], false);
        assert!(open_request(file, "linked.veltopack", true, &dirs).is_err());
        assert!(open_request(file, "track.wav", false, &[]).is_err());
        assert!(open_request(file, "new", true, &["media".into()]).is_err());
        assert!(open_request("", "new", true, &[]).is_err());
    }

    #[test]
    fn manager_rejection_keeps_the_session_list_and_does_not_retry() {
        let (tx, rx) = mpsc::channel();
        let mut manager = Manager {
            listing: Some(Listing {
                sessions: Vec::new(),
            }),
            pending: Some(rx),
            ..Manager::default()
        };
        assert!(tx.send(Err("Session is busy".into())).is_ok());
        manager.poll(&Context::default());
        assert_eq!(manager.error.as_deref(), Some("Session is busy"));
        assert!(manager.listing.is_some());
        assert!(manager.pending.is_none());
    }
}
