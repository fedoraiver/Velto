#[path = "collection/package_access.rs"]
pub(crate) mod package_access;
use super::project_open::OpenProject;
use crate::{Document, Studio, actions::Action, sessions, tr, widgets};
use egui::{Button, ScrollArea, TextEdit, Ui};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Output {
    #[default]
    Folder,
    Package,
    Current,
}

impl Output {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Folder => "Collect project",
            Self::Package => Action::Copy.name(),
            Self::Current => "Save current package",
        }
    }

    pub(super) fn op(self) -> &'static str {
        match self {
            Self::Folder => "collect_project",
            Self::Package => "pack_project",
            Self::Current => "save_package",
        }
    }
}

fn resolve(project: &str, path: &str) -> String {
    let base = project.strip_prefix(r"\\?\").unwrap_or(project);
    Path::new(base)
        .with_file_name(path.trim())
        .display()
        .to_string()
}

#[derive(Default)]
pub(crate) struct Collection {
    pub(crate) pending: bool,
    pub(crate) package: Value,
    pub(super) output: Output,
    pub(super) open: OpenProject,
    symlink: bool,
    preview: Option<Value>,
}

impl Collection {
    pub(crate) fn handles(command: &Value) -> bool {
        matches!(
            command["op"].as_str(),
            Some("collect_project" | "pack_project" | "save_package")
        )
    }

    pub(crate) fn set_package(&mut self, package: Value) {
        if self.package["path"] != package["path"] {
            self.preview = None;
            self.open.clear_grants();
        }
        self.package = package;
    }

    pub(crate) fn disconnect(&mut self) {
        self.pending = false;
        self.preview = None;
        self.open.clear_grants();
        self.package = Value::Null;
    }

    pub(crate) fn has_package(&self) -> bool {
        self.package["path"]
            .as_str()
            .is_some_and(sessions::is_package)
    }

    pub(super) fn project_path<'a>(&'a self, doc: &'a Document) -> &'a str {
        sessions::project_path(self.package["path"].as_str(), doc)
    }

    pub(super) fn begin(&mut self, output: Output) {
        self.output = output;
        self.symlink = false;
        self.preview = None;
    }

    fn mode(&self) -> &'static str {
        if self.symlink { "symlink" } else { "copy" }
    }

    // Relative destinations from an open package belong beside the package,
    // outside its private working directory.
    pub(super) fn destination(&self, path: &str) -> String {
        match self.package["path"].as_str() {
            Some(project) => resolve(project, path),
            None => path.trim().to_owned(),
        }
    }

    pub(super) fn package_destination(&self, path: &str) -> Result<String, &'static str> {
        let name = sessions::package_name(path, true)?;
        Ok(self.destination(&name.to_string_lossy()))
    }

    fn output_path(&self, path: &str) -> Option<String> {
        match self.output {
            Output::Package => self.package_destination(path).ok(),
            Output::Folder => Some(self.destination(path)),
            Output::Current => None,
        }
    }

    fn matches(&self, plan: &Value, revision: u64, path: &str) -> bool {
        plan["revision"] == revision
            && self
                .output_path(path)
                .is_some_and(|target| plan["path"] == target)
            && plan["media_mode"] == self.mode()
    }

    fn request(&self, revision: u64, path: &str) -> Option<Value> {
        if self.pending || path.trim().is_empty() {
            return None;
        }
        let mut cmd = json!({"op":self.output.op(), "revision":revision});
        if self.output == Output::Current {
            return (self.package["path"] == path).then_some(cmd);
        }
        cmd["path"] = json!(self.output_path(path)?);
        cmd["media_mode"] = json!(self.mode());
        if let Some(plan) = &self.preview {
            if !self.matches(plan, revision, path) {
                return None;
            }
            cmd["preview_id"] = plan["preview_id"].clone();
        }
        Some(cmd)
    }
}

impl Studio {
    pub(super) fn begin_collection(&mut self, revision: u64, output: Output) {
        self.collection.begin(output);
        self.file_action = Some(Action::Collect);
        self.file_revision = revision;
        self.file_path.clear();
        if output == Output::Current {
            self.file_path = self.collection.package["path"]
                .as_str()
                .unwrap_or_default()
                .into();
        }
    }

    pub(crate) fn collection_reply(&mut self, op: &str, reply: &Value) {
        if !matches!(op, "collect_project" | "pack_project" | "save_package") {
            return;
        }
        let state = &mut self.collection;
        state.pending = false;
        if self.file_action != Some(Action::Collect) || op != state.output.op() {
            return;
        }
        state.preview = None;
        if reply["ok"] != true {
            return;
        }
        let result = &reply["result"];
        if state.output == Output::Current {
            self.file_action = None;
        } else if state.matches(result, self.file_revision, &self.file_path) {
            if result["created"] == true {
                self.file_action = None;
            } else if result["created"] == false
                && result["preview_id"]
                    .as_str()
                    .is_some_and(|id| !id.is_empty())
                && result["media_bytes"].is_u64()
                && result["files"].is_array()
            {
                state.preview = Some(result.clone());
            }
        }
    }

    pub(crate) fn collection_notice(&self, op: &str, reply: &Value) -> Option<String> {
        let result = &reply["result"];
        let (label, path) = match op {
            "save_package" => ("Package saved", &self.collection.package["path"]),
            "pack_project" if result["created"] == true => ("Package saved", &result["path"]),
            "collect_project" if result["created"] == true => (
                if result["media_mode"] == "symlink" {
                    "Folder with links exported"
                } else {
                    "Portable folder exported"
                },
                &result["path"],
            ),
            _ => return None,
        };
        Some(format!(
            "{}  {}",
            tr(self.settings.zh, label),
            widgets::display_path(path.as_str().unwrap_or_default())
        ))
    }

    pub(super) fn collection_fields(&mut self, ui: &mut Ui, doc: &Document) -> Option<Value> {
        let zh = self.settings.zh;
        let t = |key: &str| tr(zh, key);
        let warning = self.desktop.theme.warning;
        let state = &mut self.collection;
        let current = state.output == Output::Current;
        let folder = state.output == Output::Folder;
        if current {
            ui.label(t("Replace this package with the saved project and its resources. The media mode stays the same."));
            ui.strong(widgets::display_path(&self.file_path));
            ui.label(t(if state.package["media_mode"] == "symlink" {
                "Symbolic links"
            } else {
                "Direct copy"
            }));
            if let Some(error) = state.package["error"].as_str() {
                ui.colored_label(warning, error);
            }
        } else {
            ui.label(t("Read this project, its resources and approved media, including unused and protected versions."));
            ui.strong(widgets::display_path(state.project_path(doc)));
            if folder {
                ui.label(t("Collect project files and media in a new folder. To open a copy in Velto, choose File > Save copy."));
            }
            ui.label(t(if folder {
                "New folder"
            } else {
                "New package (.veltopack)"
            }));
            ui.add_enabled_ui(!state.pending, |ui| {
                ui.horizontal(|ui| {
                    let hint = if folder {
                        t("New folder")
                    } else {
                        "name.veltopack".into()
                    };
                    if widgets::text_field(
                        ui,
                        TextEdit::singleline(&mut self.file_path)
                            .hint_text(hint)
                            .desired_width(ui.available_width() - 88.),
                    )
                    .changed()
                    {
                        state.preview = None;
                    }
                    #[cfg(windows)]
                    if ui.button(t("Browse")).clicked() {
                        let mut dialog = rfd::FileDialog::new();
                        if let Some(parent) = Path::new(state.project_path(doc)).parent() {
                            dialog = dialog.set_directory(parent);
                        }
                        let selected = if folder {
                            dialog.pick_folder().map(|dir| dir.join(t("New folder")))
                        } else {
                            dialog.add_filter("veltopack", &["veltopack"]).save_file()
                        };
                        if let Some(path) = selected {
                            self.file_path = path.display().to_string();
                            state.preview = None;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .radio_value(&mut state.symlink, false, t("Direct copy"))
                        .changed()
                    {
                        state.preview = None;
                    }
                    if ui
                        .radio_value(&mut state.symlink, true, t("Symbolic links"))
                        .changed()
                    {
                        state.preview = None;
                    }
                });
            });
            if state.symlink {
                ui.colored_label(warning, t("Records original paths without copying media. Links require approved originals and a verified manifest. Moving or changing originals can break links."));
            } else {
                ui.label(t(
                    "Copies each distinct media file once, preserving the original bytes.",
                ));
            }
            if !self.file_path.trim().is_empty() {
                ui.label(t(
                    "Write to a new destination without replacing existing files.",
                ));
                if let Some(path) = state.output_path(&self.file_path) {
                    ui.strong(widgets::display_path(&path));
                } else {
                    ui.colored_label(warning, t("Use the .veltopack extension."));
                }
            }
            if let Some(plan) = &state.preview {
                ui.separator();
                if package_access::requested(plan) {
                    let enabled = !state.pending
                        && doc.revision == self.file_revision
                        && !self.draft.dirty
                        && self.offline.is_none()
                        && state.matches(plan, doc.revision, &self.file_path);
                    return ui
                        .add_enabled_ui(enabled, |ui| package_access::confirm(ui, zh, plan))
                        .inner
                        .then(|| state.request(doc.revision, &self.file_path))
                        .flatten();
                }
                let files = plan["files"].as_array()?;
                ui.strong(format!(
                    "{} {} · {} {} {}",
                    files.len(),
                    t("media files"),
                    t("Source size"),
                    plan["media_bytes"],
                    t("bytes")
                ));
                for message in plan["warnings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    ui.colored_label(warning, message);
                }
                ScrollArea::vertical().max_height(145.).show(ui, |ui| {
                    for file in files {
                        ui.label(format!(
                            "{} → {}  ·  {} {}",
                            widgets::display_path(file["source"].as_str().unwrap_or_default()),
                            widgets::display_path(file["path"].as_str().unwrap_or_default()),
                            file["bytes"],
                            t("bytes")
                        ));
                    }
                });
            }
        }
        let stale = doc.revision != self.file_revision;
        if stale {
            ui.colored_label(warning, t("Project changed. Reopen this dialog."));
        } else if self.draft.dirty {
            ui.colored_label(warning, t("Save or discard the source draft first."));
        }
        if state.pending {
            ui.spinner();
        }
        let label = match state.output {
            Output::Current => "Save current package",
            _ if state.preview.is_none() => "Preview",
            Output::Package => "Create package",
            Output::Folder if state.symlink => "Export folder with links",
            Output::Folder => "Export portable folder",
        };
        let request = state.request(doc.revision, &self.file_path);
        let enabled = !stale && !self.draft.dirty && self.offline.is_none() && request.is_some();
        if ui.add_enabled(enabled, Button::new(t(label))).clicked() {
            return request;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_copy_and_collect_route_to_distinct_outputs() {
        let (doc, _) = crate::arrangement::tests::document();
        let ctx = egui::Context::default();
        let mut studio = Studio::default();
        studio
            .collection
            .set_package(json!({"path":"Current.veltopack"}));
        for (action, op) in [
            (Action::Copy, "pack_project"),
            (Action::Collect, "collect_project"),
        ] {
            assert!(studio.execute(action, &doc, &ctx).is_none());
            assert_eq!(studio.collection.output.op(), op);
            assert_eq!(studio.file_revision, doc.revision);
            assert!(studio.file_path.is_empty());
        }
        let reply =
            json!({"result":{"created":true,"path":"Archive","project":"Archive/project.velto"}});
        let notice = studio.collection_notice("collect_project", &reply).unwrap();
        assert!(notice.ends_with("Archive"));
    }

    #[test]
    fn package_copies_keep_media_and_use_the_outer_directory() {
        let root = Path::new(if cfg!(windows) { r"C:\Tour" } else { "/Tour" });
        let mut studio = Studio::default();
        studio
            .collection
            .set_package(json!({"path":root.join("Song.veltopack")}));
        studio.begin_collection(9, Output::Package);
        let collection = &studio.collection;
        assert_eq!(collection.request(9, "copy.velto"), None);
        for name in ["copy", "copy.veltopack"] {
            assert_eq!(
                collection.request(9, name),
                Some(json!({
                    "op":"pack_project", "media_mode":"copy", "revision":9,
                    "path":root.join("copy.veltopack")
                }))
            );
        }
        assert_eq!(
            collection.package_destination("New.VELTOPACK").unwrap(),
            root.join("New.VELTOPACK").display().to_string()
        );
    }

    #[test]
    fn collection_requires_a_matching_preview_for_each_output_and_mode() {
        let mut studio = Studio::default();
        for (target, op, path) in [
            (Output::Folder, "collect_project", "Tour"),
            (Output::Package, "pack_project", "Tour.veltopack"),
        ] {
            for mode in ["copy", "symlink"] {
                studio.begin_collection(9, target);
                studio.file_path = path.into();
                assert_eq!(studio.collection.mode(), "copy");
                studio.collection.symlink = mode == "symlink";
                let mut command = json!({"op":op,"revision":9,"path":path,"media_mode":mode});
                assert!(Collection::handles(&command));
                assert_eq!(studio.collection.request(9, path), Some(command.clone()));
                studio.collection.pending = true;
                assert_eq!(studio.collection.request(9, path), None);
                let reply = json!({"ok":true,"result":{"revision":9,"path":path,
                    "media_mode":mode,"preview_id":"confirmed","created":false,
                    "files":[],"media_bytes":0}});
                studio.collection_reply(op, &reply);
                command["preview_id"] = json!("confirmed");
                assert_eq!(studio.collection.request(9, path), Some(command));
                assert_eq!(studio.collection.request(10, path), None);
                assert_eq!(studio.collection.request(9, "Other.veltopack"), None);
                studio.collection.symlink = !studio.collection.symlink;
                assert_eq!(studio.collection.request(9, path), None);
                studio.collection_reply(op, &reply);
                assert!(studio.collection.preview.is_none());
                studio.collection.symlink = mode == "symlink";
                studio.collection_reply(op, &reply);
                studio.collection_reply(op, &json!({"ok":false,"error":"conflict"}));
                assert!(studio.collection.preview.is_none());
            }
        }
    }

    #[test]
    fn collection_saves_only_the_current_package_without_changing_mode() {
        let mut studio = Studio::default();
        studio
            .collection
            .set_package(json!({"path":"tour.veltopack","dirty":true,
            "media_mode":"symlink","error":null}));
        studio.begin_collection(10, Output::Current);
        assert_eq!(
            studio.collection.request(10, &studio.file_path),
            Some(json!({"op":"save_package","revision":10}))
        );
        assert_eq!(studio.collection.request(10, "different.veltopack"), None);
        studio.collection.disconnect();
        assert_eq!(studio.collection.request(10, &studio.file_path), None);
        studio.begin_collection(10, Output::Package);
        assert_eq!(studio.collection.request(10, "plain.velto"), None);
    }
}
