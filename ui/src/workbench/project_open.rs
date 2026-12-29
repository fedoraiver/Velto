use super::collection::{Collection, is_package, resolve};
use crate::{Document, Studio, tr, widgets};
use egui::{Button, TextEdit, Ui};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

#[derive(Default)]
pub(super) struct OpenProject {
    directories: String,
    pending: Option<Receiver<Result<Value, String>>>,
}

impl Collection {
    pub(super) fn uses_manager(&self, path: &str) -> bool {
        self.managed || self.has_package() || is_package(path)
    }
}

impl OpenProject {
    pub(super) fn clear_grants(&mut self) {
        self.directories.clear();
    }

    fn request(&self, project: &str) -> Result<Value, &'static str> {
        if !Path::new(project).is_absolute() {
            return Err("Choose an absolute project path.");
        }
        let mut request = json!({"op":"open_session", "project":project, "desktop":true});
        let dirs: Vec<_> = self
            .directories
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if dirs.iter().any(|dir| !Path::new(dir).is_absolute()) {
            return Err("Each media folder must be an absolute path.");
        }
        if !dirs.is_empty() {
            request["media_dirs"] = json!(dirs);
        }
        Ok(request)
    }

    fn start(&mut self, request: Value) -> Result<(), String> {
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("open-project".into())
            .spawn(move || {
                let _ = tx.send(velto_protocol::manager::request(request));
            })
            .map_err(|e| e.to_string())?;
        self.pending = Some(rx);
        self.clear_grants();
        Ok(())
    }
}

impl Studio {
    pub(super) fn open_session_fields(&mut self, ui: &mut Ui, doc: &Document) -> bool {
        let zh = self.settings.zh;
        let t = |key: &str| tr(zh, key);
        let path = resolve(self.collection.project_path(doc), &self.file_path);
        let open = &mut self.collection.open;
        if open.pending.is_some() {
            ui.spinner();
            return false;
        }
        if self.file_path.trim().is_empty() {
            return false;
        }
        ui.strong(&path);
        ui.label(t(
            "Open or focus a separate project window. This project stays open.",
        ));
        ui.label(t(
            "Allowed media folders (optional, one absolute path per line)",
        ));
        ui.label(t("Only grant access to trusted folders. A path in a package does not grant access. Links require a verified manifest and approved originals."));
        widgets::text_field(
            ui,
            TextEdit::multiline(&mut open.directories)
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        #[cfg(windows)]
        if ui.button(t("Add media folder")).clicked()
            && let Some(dir) = rfd::FileDialog::new().pick_folder()
            && let Some(dir) = dir.to_str()
        {
            if !open.directories.is_empty() {
                open.directories.push('\n');
            }
            open.directories.push_str(dir);
        }
        let request = open.request(&path);
        if let Err(reason) = &request {
            ui.colored_label(self.desktop.theme.warning, t(reason));
        }
        if ui
            .add_enabled(request.is_ok(), Button::new(t("Open or focus")))
            .clicked()
            && let Ok(request) = request
        {
            match open.start(request) {
                Ok(()) => return true,
                Err(error) => self.fail(error),
            }
        }
        false
    }

    pub(super) fn poll_project_open(&mut self) {
        let Some(rx) = &self.collection.open.pending else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("Project manager stopped before replying.".into())
            }
        };
        self.collection.open.pending = None;
        match result {
            Ok(session) => {
                self.error = false;
                self.notice = format!(
                    "{}  {}",
                    tr(self.settings.zh, "Project window opened or focused"),
                    session["project"].as_str().unwrap_or_default()
                );
                self.notifications.post(&self.notice, false, None);
            }
            Err(error) => self.fail(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_open_routes_packages_and_all_managed_opens_to_the_manager() {
        let mut collection = Collection::default();
        assert!(!collection.uses_manager("song.velto"));
        assert!(collection.uses_manager("song.VELTOPACK "));
        collection.managed = true;
        assert!(collection.uses_manager("other.velto"));
        collection.managed = false;
        collection.set_package(json!({"path":"current.veltopack"}));
        assert!(collection.uses_manager("other.velto"));
    }

    #[test]
    fn project_open_includes_only_explicit_absolute_media_grants() {
        let project = if cfg!(windows) {
            r"C:\Tour\Song.veltopack"
        } else {
            "/Tour/Song.veltopack"
        };
        let source = resolve(project, "originals");
        let mut open = OpenProject::default();
        let mut expected = json!({"op":"open_session","project":project,"desktop":true});
        assert_eq!(open.request(project), Ok(expected.clone()));
        assert!(open.request("relative.veltopack").is_err());
        open.directories = "relative".into();
        assert!(open.request(project).is_err());
        open.directories = format!("\n{source}\r\n");
        expected["media_dirs"] = json!([source]);
        assert_eq!(open.request(project), Ok(expected));
        open.clear_grants();
        assert!(open.request(project).unwrap().get("media_dirs").is_none());
    }

    #[test]
    fn project_open_poll_keeps_the_ui_responsive_and_reports_manager_errors() {
        let mut studio = Studio::default();
        let (tx, rx) = mpsc::channel();
        studio.collection.open.pending = Some(rx);
        studio.poll_project_open();
        assert!(studio.collection.open.pending.is_some());
        tx.send(Err("Media grants differ".into())).unwrap();
        studio.poll_project_open();
        assert!(studio.error);
        assert_eq!(studio.notice, "Media grants differ");
        assert!(studio.collection.open.pending.is_none());
    }
}
