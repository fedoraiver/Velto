use crate::{Document, Studio, sessions::open_request, tr, widgets};
use egui::{Button, Ui};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

mod handoff;
#[cfg(any(windows, target_os = "macos"))]
#[cfg_attr(target_os = "macos", path = "project_open/macos.rs")]
mod window;

type Reply = Receiver<Result<Value, String>>;

struct Pending {
    reply: Reply,
    saved_as: Option<String>,
}

#[derive(Default)]
pub(super) struct OpenProject {
    directories: String,
    pending: Option<Pending>,
    created: VecDeque<Value>,
    private_desktop: bool,
    #[cfg(any(windows, target_os = "macos"))]
    window: Option<window::Published>,
}

impl OpenProject {
    pub(super) fn clear_grants(&mut self) {
        self.directories.clear();
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn add_folder(&mut self, dir: &std::path::Path) -> Result<(), &'static str> {
        let dir = dir
            .to_str()
            .filter(|s| !s.contains(['\r', '\n']))
            .ok_or("Choose a folder with a single-line Unicode path.")?;
        if !self.directories.is_empty() {
            self.directories.push('\n');
        }
        self.directories.push_str(dir);
        Ok(())
    }

    fn request(&self, file: &str, path: &str, create: bool) -> Result<Value, &'static str> {
        let dirs: Vec<_> = self
            .directories
            .lines()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        open_request(file, path, create, &dirs)
    }

    fn start(request: Value) -> Result<Reply, String> {
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("open-project".into())
            .spawn(move || {
                let _ = tx.send(handoff::open(
                    request,
                    velto_protocol::manager::request,
                    handoff::activate,
                ));
            })
            .map_err(|e| e.to_string())?;
        Ok(rx)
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
        let open = &mut self.collection.open;
        if open.pending.is_some() || !open.created.is_empty() {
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
        widgets::path_list_field(ui, &mut open.directories);
        #[cfg(any(windows, target_os = "macos"))]
        if ui.button(t("Add media folder")).clicked()
            && let Some(dir) = rfd::FileDialog::new().pick_folder()
            && let Err(error) = open.add_folder(&dir)
        {
            self.fail(t(error));
            return false;
        }
        let request = self.collection.open.request(
            self.collection.project_path(doc),
            &self.file_path,
            create,
        );
        match &request {
            Ok(request) => ui.strong(widgets::display_path(
                request["project"].as_str().unwrap_or(&self.file_path),
            )),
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
            match OpenProject::start(request) {
                Ok(reply) => {
                    self.collection.open.pending = Some(Pending {
                        reply,
                        saved_as: None,
                    });
                    self.collection.open.clear_grants();
                    return true;
                }
                Err(error) => self.fail(error),
            }
        }
        false
    }

    pub(crate) fn template_reply(&mut self, reply: &Value) {
        let result = &reply["result"];
        if reply["ok"] == true
            && result["created"] == true
            && result["revision"].is_u64()
            && let Some(project) = result["project"].as_str()
            && let Ok(request) = open_request("", project, false, &[])
        {
            // A later dialog may already have its own request or media grants.
            self.collection.open.created.push_back(request);
        }
    }

    // Only the confirmed Save As reply owns this handoff. It must not inherit
    // permissions, the destination or any other state from a later dialog.
    pub(super) fn open_saved_as(&mut self, path: &str, project_id: &str) {
        if let Some(request) = self.saved_as_request(path, project_id) {
            self.collection.open.created.push_back(request);
            self.handoff_notice(path, Ok(handoff::OPENING));
        } else {
            self.handoff_notice(path, Err(handoff::MISMATCH));
        }
    }

    pub(super) fn poll_project_open(&mut self) {
        self.poll_open_with(OpenProject::start);
    }

    fn poll_open_with(&mut self, start: impl FnOnce(Value) -> Result<Reply, String>) {
        let open = &mut self.collection.open;
        let Some(pending) = &open.pending else {
            if let Some(request) = open.created.pop_front() {
                let saved_as = request["expected_project_id"]
                    .as_str()
                    .and_then(|_| request["project"].as_str().map(str::to_owned));
                match start(request) {
                    Ok(reply) => open.pending = Some(Pending { reply, saved_as }),
                    Err(error) => match saved_as {
                        Some(path) => self.handoff_notice(&path, Err(handoff::UNCONFIRMED)),
                        None => self.fail(error),
                    },
                }
            }
            return;
        };
        let result = match pending.reply.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(if pending.saved_as.is_some() {
                handoff::UNCONFIRMED
            } else {
                "Project manager stopped before replying."
            }
            .into()),
        };
        if let Some(path) = open.pending.take().and_then(|p| p.saved_as) {
            let notice = result
                .as_ref()
                .map(|_| handoff::FOCUSED)
                .map_err(String::as_str);
            self.handoff_notice(&path, notice);
            return;
        }
        match result {
            Ok(session) => {
                self.error = false;
                self.notice = format!(
                    "{}  {}",
                    tr(self.settings.zh, "Project window opened or focused"),
                    widgets::display_path(session["project"].as_str().unwrap_or_default())
                );
                self.notifications.post(&self.notice, false, None);
            }
            Err(error) => self.fail(error),
        }
    }
}

#[cfg(test)]
mod window_drag;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::Collection;
    use serde_json::json;
    use std::path::Path;

    #[test]
    #[cfg(windows)]
    fn ui_path_project_and_unchanged_grants_keep_their_request_spelling() {
        let ctx = egui::Context::default();
        let raw = r"\\?\C:\Tour\Song.veltopack";
        let network = r"\\?\UNC\studio\share\source";
        let local = r"\\?\D:\Media";
        let mut open = OpenProject::default();
        let mut project = raw.to_owned();
        open.directories = format!("{network}\n{local}");
        let frame = |open: &mut OpenProject, project: &mut String, events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    widgets::path_field(ui, project, "", 500.);
                    widgets::path_list_field(ui, &mut open.directories).request_focus();
                },
            );
            output.textures_delta.clear();
            output
        };
        let out = frame(&mut open, &mut project, vec![]);
        for text in [
            r"C:\Tour\Song.veltopack",
            "\\\\studio\\share\\source\nD:\\Media",
        ] {
            assert!(
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t)
                if t.galley.text() == text))
            );
        }
        let request = open.request("", &project, false).unwrap();
        assert_eq!(request["project"], raw);
        assert_eq!(request["media_dirs"], json!([network, local]));
        frame(&mut open, &mut project, vec![egui::Event::Text("2".into())]);
        let request = open.request("", &project, false).unwrap();
        assert_eq!(request["project"], raw);
        assert_eq!(request["media_dirs"], json!([network, r"D:\Media2"]));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_grants_preserve_spaces_and_reject_multiline_picker_results() {
        let mut open = OpenProject::default();
        open.add_folder(Path::new("/Tour/Takes ")).unwrap();
        for invalid in ["/Tour/One\n/Other", "/Tour/One\r"] {
            assert!(open.add_folder(Path::new(invalid)).is_err());
        }
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            widgets::path_list_field(ui, &mut open.directories);
        });
        out.textures_delta.clear();
        assert!(out.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(t) if t.galley.text() == "/Tour/Takes ")));
        let request = open.request("", "/Tour/Song.veltopack", false).unwrap();
        assert_eq!(request["media_dirs"], json!(["/Tour/Takes "]));
    }

    #[test]
    fn file_new_creates_only_packages_beside_the_current_package() {
        let root = Path::new(if cfg!(windows) { r"C:\Tour" } else { "/Tour" });
        let mut collection = Collection::default();
        let current = root.join("Song.veltopack");
        let file = current.to_str().unwrap();
        collection.set_package(json!({"path":current}));
        assert_eq!(
            collection.open.request(file, "next", true).unwrap(),
            json!({"op":"open_session","project":root.join("next.veltopack"),
                "create":true,"desktop":true})
        );
        let media = root.join("media");
        collection.open.directories = media.display().to_string();
        assert_eq!(
            collection
                .open
                .request(file, "next.veltopack", true)
                .unwrap()["media_dirs"],
            json!([media])
        );
        for create in [true, false] {
            assert!(
                collection
                    .open
                    .request(file, "project.velto", create)
                    .is_err()
            );
        }
        collection.set_package(Value::Null);
        assert!(collection.open.directories.is_empty());
    }

    #[test]
    fn template_reply_opens_only_created_projects_without_reusing_dialog_grants() {
        let mut studio = Studio::default();
        let root = Path::new(if cfg!(windows) { r"C:\Tour" } else { "/Tour" });
        let project = root.join("next.veltopack");
        let reply = json!({"ok":true,"result":{"created":true,"revision":19,"project":project}});
        studio.collection.open.directories = root.display().to_string();
        studio.draft.dirty = true;
        studio.state.can_undo = true;
        for invalid in [
            reply["result"].clone(),
            json!({"ok":false,"result":reply["result"]}),
            json!({"ok":true,"result":{"revision":19}}),
            json!({"ok":true,"result":{"created":false,"revision":19,"project":project}}),
            json!({"ok":true,"result":{"created":true,"revision":19,"project":"next.veltopack"}}),
            json!({"ok":true,"result":{"created":true,"revision":19,"project":root.join("project.velto")}}),
        ] {
            studio.template_reply(&invalid);
        }
        assert!(studio.collection.open.created.is_empty());
        let (_tx, rx) = mpsc::channel();
        studio.collection.open.pending = Some(Pending {
            reply: rx,
            saved_as: None,
        });
        studio.template_reply(&reply);
        studio.poll_project_open();
        assert_eq!(
            studio.collection.open.created.pop_front(),
            Some(json!({
                "op":"open_session","project":project,"desktop":true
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
        let source = Path::new(project)
            .with_file_name("originals")
            .display()
            .to_string();
        let mut open = OpenProject::default();
        let mut expected = json!({"op":"open_session","project":project,"desktop":true});
        assert_eq!(open.request("", project, false), Ok(expected.clone()));
        assert!(open.request("", "relative.veltopack", false).is_err());
        open.directories = "relative".into();
        assert!(open.request("", project, false).is_err());
        open.directories = format!("\n{source}\r\n");
        expected["media_dirs"] = json!([source]);
        assert_eq!(open.request("", project, false), Ok(expected));
        open.clear_grants();
        assert!(
            open.request("", project, false)
                .unwrap()
                .get("media_dirs")
                .is_none()
        );
    }

    #[test]
    fn project_open_poll_keeps_the_ui_responsive_and_reports_manager_errors() {
        let mut studio = Studio::default();
        let (tx, rx) = mpsc::channel();
        studio.collection.open.pending = Some(Pending {
            reply: rx,
            saved_as: None,
        });
        studio.poll_project_open();
        assert!(studio.collection.open.pending.is_some());
        tx.send(Err("Media grants differ".into())).unwrap();
        studio.poll_project_open();
        assert!(studio.error);
        assert_eq!(studio.notice, "Media grants differ");
        assert!(studio.collection.open.pending.is_none());
    }
}
