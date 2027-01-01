#[path = "collection/package_access.rs"]
pub(crate) mod package_access;
use super::project_open::OpenProject;
use crate::{Document, Studio, actions::Action, sessions, tr, widgets};
use egui::{Button, ScrollArea, Ui};
use serde_json::{Value, json};
use std::{collections::VecDeque, path::Path};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Output {
    #[default]
    Folder,
    SaveAs,
    Copy,
}

impl Output {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Folder => "Collect project",
            Self::SaveAs => Action::SaveAs.name(),
            Self::Copy => Action::Copy.name(),
        }
    }

    pub(super) fn op(self) -> &'static str {
        match self {
            Self::Folder => "collect_project",
            Self::SaveAs | Self::Copy => "pack_project",
        }
    }
}

fn resolve(project: &str, path: &str) -> String {
    // The engine requires a local drive path for a new destination. Derive
    // that base only for a verbatim drive, never rewrite an entered path.
    #[cfg(windows)]
    let project = match Path::new(project).components().next() {
        Some(std::path::Component::Prefix(p))
            if matches!(p.kind(), std::path::Prefix::VerbatimDisk(_)) =>
        {
            &project[4..]
        }
        _ => project,
    };
    Path::new(project)
        .with_file_name(path.trim())
        .display()
        .to_string()
}

#[derive(Default)]
pub(crate) struct Collection {
    pub(crate) pending: bool,
    pub(super) staged: Option<Value>,
    // The command palette and Git snapshots share the same serial connection.
    // Only a request submitted by this dialog can authorize a window switch.
    sent: VecDeque<Option<(Output, Value)>>,
    source_id: Option<String>,
    not_opened: bool,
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

    pub(crate) fn sent(&mut self, command: &Value) {
        let dialog = self.staged.take().filter(|request| request == command);
        self.sent.push_back(dialog.map(|cmd| (self.output, cmd)));
        self.pending = true;
    }

    pub(crate) fn set_package(&mut self, package: Value) {
        if self.package["path"] != package["path"]
            || self.package["draft"]["workspace"] != package["draft"]["workspace"]
            || self.package["draft"]["actor_id"] != package["draft"]["actor_id"]
        {
            self.source_id = None;
            self.preview = None;
            self.open.clear_grants();
        }
        self.package = package;
    }

    pub(crate) fn disconnect(&mut self) {
        self.pending = false;
        self.sent.clear();
        self.staged = None;
        self.source_id = None;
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

    fn begin(&mut self, doc: &Document, output: Output) {
        self.output = output;
        self.source_id = doc.project.as_ref().map(|p| p.id.clone());
        self.symlink = false;
        self.preview = None;
    }

    fn current(&self, doc: &Document, revision: u64) -> bool {
        doc.revision == revision
            && doc.error.is_none()
            && doc
                .project
                .as_ref()
                .is_some_and(|p| self.source_id.as_ref() == Some(&p.id))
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
            Output::SaveAs | Output::Copy => self.package_destination(path).ok(),
            Output::Folder => Some(self.destination(path)),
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

    fn saved_as<'a>(
        &self,
        command: &Value,
        plan: &Value,
        result: &'a Value,
    ) -> Option<(&'a str, &'a str)> {
        let project = result["project"].as_str()?;
        let id = result["project_id"].as_str()?;
        let preview = command["preview_id"].as_str()?;
        (self.output == Output::SaveAs
            && !package_access::requested(plan)
            && !package_access::requested(result)
            && !preview.is_empty()
            && plan["preview_id"] == preview
            && result["preview_id"] == preview
            && plan["project"] == project
            && Path::new(project).is_absolute()
            && sessions::is_package(project)
            && self.package["path"] != project
            && velto_protocol::identifier(id)
            && self.source_id.as_deref()? != id)
            .then_some((project, id))
    }
}

impl Studio {
    pub(super) fn begin_collection(&mut self, doc: &Document, output: Output) {
        self.collection.begin(doc, output);
        self.file_action = Some(Action::Collect);
        self.file_revision = doc.revision;
        self.file_path.clear();
    }

    pub(crate) fn collection_reply(&mut self, op: &str, reply: &Value) {
        if !matches!(op, "collect_project" | "pack_project" | "save_package") {
            return;
        }
        if let Some((path, id)) = self.finish_collection(op, reply) {
            self.open_saved_as(path, id);
        }
    }

    fn finish_collection<'a>(&mut self, op: &str, reply: &'a Value) -> Option<(&'a str, &'a str)> {
        let state = &mut self.collection;
        let sent = state.sent.pop_front().flatten();
        state.pending = !state.sent.is_empty();
        state.not_opened = false;
        let (output, command) = sent?;
        let result = &reply["result"];
        state.not_opened = output == Output::SaveAs && result["created"] == true;
        if self.file_action != Some(Action::Collect) || output != state.output || op != output.op()
        {
            return None;
        }
        let plan = state.preview.take();
        if reply["ok"] != true
            || self.draft.dirty
            || self.offline.is_some()
            || !self
                .doc
                .as_deref()
                .is_some_and(|doc| state.current(doc, self.file_revision))
            || !state.matches(result, self.file_revision, &self.file_path)
            || !state.matches(&command, self.file_revision, &self.file_path)
        {
            return None;
        }
        if result["created"] == true {
            self.file_action = None;
            let target = state.saved_as(&command, &plan?, result)?;
            state.not_opened = false;
            return Some(target);
        } else if result["created"] == false
            && result["preview_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
            && result["media_bytes"].is_u64()
            && result["files"].is_array()
        {
            state.preview = Some(result.clone());
        }
        None
    }

    pub(crate) fn collection_notice(&self, op: &str, reply: &Value) -> Option<String> {
        let result = &reply["result"];
        let (label, path) = match op {
            "save_package" if result["saved"] == true => ("Package saved", &result["path"]),
            "pack_project" if result["created"] == true && self.collection.not_opened => (
                "Package saved but not opened. The original project is still open.",
                &result["path"],
            ),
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
            widgets::UiPath::new(path.as_str().unwrap_or_default())
        ))
    }

    pub(super) fn collection_fields(&mut self, ui: &mut Ui, doc: &Document) -> Option<Value> {
        let zh = self.settings.zh;
        let t = |key: &str| tr(zh, key);
        let warning = self.desktop.theme.warning;
        let state = &mut self.collection;
        let stale = !state.current(doc, self.file_revision);
        let folder = state.output == Output::Folder;
        ui.label(t("Read this project, its resources and approved media, including unused and protected versions."));
        ui.strong(widgets::display_path(state.project_path(doc)));
        ui.label(t(match state.output {
            Output::Folder => "Collect project files and media in a new folder. To open a copy in Velto, choose File > Save As…",
            Output::SaveAs => "Open the new package as an independent project with empty undo history. The original stays open with its unsaved changes.",
            Output::Copy => "Save an independent package with empty undo history. Keep working in the original project.",
        }));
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
                let width = ui.available_width() - 88.;
                if widgets::path_field(ui, &mut self.file_path, hint, width).changed() {
                    state.preview = None;
                }
                #[cfg(any(windows, target_os = "macos"))]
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
        if stale {
            ui.colored_label(warning, t("Project changed. Reopen this dialog."));
        } else if self.draft.dirty {
            ui.colored_label(warning, t("Save or discard the source draft first."));
        }
        if state.pending {
            ui.spinner();
        }
        if let Some(plan) = &state.preview {
            ui.separator();
            if package_access::requested(plan) {
                let enabled = !state.pending
                    && !stale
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
                        widgets::UiPath::new(file["source"].as_str().unwrap_or_default()),
                        widgets::UiPath::new(file["path"].as_str().unwrap_or_default()),
                        file["bytes"],
                        t("bytes")
                    ));
                }
            });
        }
        let label = match state.output {
            _ if state.preview.is_none() => "Preview",
            Output::SaveAs => "Save and open",
            Output::Copy => "Save a copy",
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
mod save_actions;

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
            (Action::SaveAs, "pack_project"),
            (Action::Copy, "pack_project"),
            (Action::Collect, "collect_project"),
        ] {
            assert!(studio.execute(action, &doc, &ctx).is_none());
            assert_eq!(studio.collection.output.op(), op);
            assert_eq!(studio.collection.output.title(), action.name());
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
        let (mut doc, _) = crate::arrangement::tests::document();
        doc.revision = 9;
        studio.begin_collection(&doc, Output::Copy);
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
        let (mut doc, _) = crate::arrangement::tests::document();
        doc.revision = 9;
        let mut studio = Studio {
            doc: Some(Box::new(doc.clone())),
            ..Default::default()
        };
        for (target, op, path) in [
            (Output::Folder, "collect_project", "Tour"),
            (Output::SaveAs, "pack_project", "Tour.veltopack"),
            (Output::Copy, "pack_project", "Tour.veltopack"),
        ] {
            for mode in ["copy", "symlink"] {
                studio.begin_collection(&doc, target);
                studio.file_path = path.into();
                assert_eq!(studio.collection.mode(), "copy");
                studio.collection.symlink = mode == "symlink";
                let mut command = json!({"op":op,"revision":9,"path":path,"media_mode":mode});
                assert!(Collection::handles(&command));
                assert_eq!(studio.collection.request(9, path), Some(command.clone()));
                studio.collection.staged = Some(command.clone());
                studio.collection.sent(&command);
                assert_eq!(studio.collection.request(9, path), None);
                let reply = json!({"ok":true,"result":{"revision":9,"path":path,
                    "media_mode":mode,"preview_id":"confirmed","created":false,
                    "files":[],"media_bytes":0}});
                studio.collection_reply(op, &reply);
                command["preview_id"] = json!("confirmed");
                assert_eq!(studio.collection.request(9, path), Some(command.clone()));
                assert_eq!(studio.collection.request(10, path), None);
                assert_eq!(studio.collection.request(9, "Other.veltopack"), None);
                studio.collection.symlink = !studio.collection.symlink;
                assert_eq!(studio.collection.request(9, path), None);
                studio.collection.symlink = mode == "symlink";
                studio.collection.staged = Some(command.clone());
                studio.collection.sent(&command);
                studio.collection_reply(op, &json!({"ok":false,"error":"conflict"}));
                assert!(studio.collection.preview.is_none());
                assert!(!studio.collection.pending);
                assert_eq!(studio.file_action, Some(Action::Collect));
            }
        }
    }

    #[test]
    fn collection_saves_only_the_current_package_without_changing_mode() {
        let (doc, _) = crate::arrangement::tests::document();
        let ctx = egui::Context::default();
        let mut studio = Studio::default();
        studio
            .collection
            .set_package(json!({"path":"tour.veltopack","dirty":true,
            "media_mode":"symlink","error":null}));
        assert_eq!(
            studio.execute(Action::Save, &doc, &ctx),
            Some(json!({"op":"save_package","revision":doc.revision}))
        );
        assert_eq!(studio.file_action, None);
        assert_eq!(studio.collection.package["dirty"], true);
        studio.collection.disconnect();
        assert_eq!(studio.execute(Action::Save, &doc, &ctx), None);
        assert!(studio.error);
    }
}
