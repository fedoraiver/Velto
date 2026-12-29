use super::collection::{Collection, is_package, resolve};
use crate::{Document, Studio, sessions::open_request, tr, widgets};
use egui::{Button, TextEdit, Ui};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::Path,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

#[derive(Default)]
pub(super) struct OpenProject {
    directories: String,
    pending: Option<Receiver<Result<Value, String>>>,
    created: VecDeque<Value>,
}

impl Collection {
    pub(super) fn separate_window(&self) -> bool {
        self.managed || self.has_package()
    }

    pub(super) fn uses_manager(&self, path: &str) -> bool {
        self.separate_window() || is_package(path)
    }
}

impl OpenProject {
    pub(super) fn clear_grants(&mut self) {
        self.directories.clear();
    }

    fn request(&self, project: &str, create: bool) -> Result<Value, &'static str> {
        if !Path::new(project).is_absolute() {
            return Err("Choose an absolute project path.");
        }
        let dirs: Vec<_> = self
            .directories
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if create {
            return open_request("", project, true, &dirs);
        }
        let mut request = json!({"op":"open_session", "project":project, "desktop":true});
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
        Ok(())
    }
}

impl Studio {
    pub(super) fn open_session_fields(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        create: bool,
    ) -> bool {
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
        ui.label(t(if create {
            "Create the project in a separate window. This project stays open."
        } else {
            "Open or focus a separate project window. This project stays open."
        }));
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
        let request = open.request(&path, create);
        match &request {
            Ok(request) => ui.strong(request["project"].as_str().unwrap_or(&path)),
            Err(reason) => ui.colored_label(self.desktop.theme.warning, t(reason)),
        };
        let submit = if create {
            "Create project"
        } else {
            "Open or focus"
        };
        if ui
            .add_enabled(request.is_ok(), Button::new(t(submit)))
            .clicked()
            && let Ok(request) = request
        {
            match open.start(request) {
                Ok(()) => {
                    open.clear_grants();
                    return true;
                }
                Err(error) => self.fail(error),
            }
        }
        false
    }

    pub(crate) fn template_reply(&mut self, reply: &Value) {
        let result = &reply["result"];
        if self.collection.separate_window()
            && reply["ok"] == true
            && result["created"] == true
            && result["revision"].is_u64()
            && let Some(project) = result["project"].as_str()
            && Path::new(project)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("velto"))
            && let Ok(request) = open_request("", project, false, &[])
        {
            // A later dialog may already have its own request or media grants.
            self.collection.open.created.push_back(request);
        }
    }

    pub(super) fn poll_project_open(&mut self) {
        let open = &mut self.collection.open;
        let Some(rx) = &open.pending else {
            if let Some(request) = open.created.pop_front()
                && let Err(error) = open.start(request)
            {
                self.fail(error);
            }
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
        assert!(!collection.separate_window());
        assert!(!collection.uses_manager("song.velto"));
        assert!(collection.uses_manager("song.VELTOPACK "));
        collection.managed = true;
        assert!(collection.separate_window());
        assert!(collection.uses_manager("other.velto"));
        collection.managed = false;
        collection.set_package(json!({"path":"current.veltopack"}));
        assert!(collection.separate_window());
        assert!(collection.uses_manager("other.velto"));
    }

    #[test]
    fn new_project_creates_a_velto_file_beside_the_package_with_explicit_grants() {
        let root = Path::new(if cfg!(windows) { r"C:\Tour" } else { "/Tour" });
        let mut collection = Collection::default();
        collection.set_package(json!({"path":root.join("Song.veltopack")}));
        let path = collection.destination("next");
        let media = root.join("media");
        collection.open.directories = media.display().to_string();
        assert_eq!(
            collection.open.request(&path, true).unwrap(),
            json!({
                "op":"open_session","project":root.join("next.velto"),
                "create":true,"desktop":true,"media_dirs":[media]
            })
        );
        assert!(
            collection
                .open
                .request(&collection.destination("other.veltopack"), true)
                .is_err()
        );
        collection.set_package(Value::Null);
        assert!(collection.open.directories.is_empty());
    }

    #[test]
    fn template_reply_opens_only_created_projects_without_reusing_dialog_grants() {
        let mut studio = Studio::default();
        let root = Path::new(if cfg!(windows) { r"C:\Tour" } else { "/Tour" });
        let project = root.join("next.velto");
        let reply = json!({"ok":true,"result":{"created":true,"revision":19,"project":project}});
        studio.template_reply(&reply);
        assert!(studio.collection.open.created.is_empty());
        studio.collection.managed = true;
        studio.collection.open.directories = root.display().to_string();
        studio.draft.dirty = true;
        studio.state.can_undo = true;
        for invalid in [
            reply["result"].clone(),
            json!({"ok":false,"result":reply["result"]}),
            json!({"ok":true,"result":{"revision":19}}),
            json!({"ok":true,"result":{"created":false,"revision":19,"project":project}}),
            json!({"ok":true,"result":{"created":true,"revision":19,"project":"next.velto"}}),
            json!({"ok":true,"result":{"created":true,"revision":19,"project":root.join("next.veltopack")}}),
        ] {
            studio.template_reply(&invalid);
        }
        assert!(studio.collection.open.created.is_empty());
        let (_tx, rx) = mpsc::channel();
        studio.collection.open.pending = Some(rx);
        studio.template_reply(&reply);
        studio.poll_project_open();
        assert_eq!(
            studio.collection.open.created.pop_front(),
            Some(json!({
                "op":"open_session","project":project,"desktop":true,"create":false,"media_dirs":[]
            }))
        );
        assert_eq!(
            studio.collection.open.directories,
            root.display().to_string()
        );
        assert!(studio.draft.dirty && studio.state.can_undo);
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
        assert_eq!(open.request(project, false), Ok(expected.clone()));
        assert!(open.request("relative.veltopack", false).is_err());
        open.directories = "relative".into();
        assert!(open.request(project, false).is_err());
        open.directories = format!("\n{source}\r\n");
        expected["media_dirs"] = json!([source]);
        assert_eq!(open.request(project, false), Ok(expected));
        open.clear_grants();
        assert!(
            open.request(project, false)
                .unwrap()
                .get("media_dirs")
                .is_none()
        );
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
