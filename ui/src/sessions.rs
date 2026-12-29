//! Manager requests run independently of the desktop's authenticated engine connection.

mod access;
mod manager;
mod participants;

use crate::tr;
use egui::Ui;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};
use velto_protocol::Document;

pub(crate) use manager::open_request;

pub(crate) fn is_package(path: &str) -> bool {
    let path = path.trim();
    !path.ends_with(std::path::is_separator)
        && Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("veltopack"))
}

pub(crate) fn project_path<'a>(package: Option<&'a str>, doc: &'a Document) -> &'a str {
    package
        .or(Some(&doc.file))
        .filter(|path| is_package(path))
        .unwrap_or_default()
}

// Only new destinations may omit the suffix. Never reinterpret another file type.
pub(crate) fn package_name(path: &str, create: bool) -> Result<PathBuf, &'static str> {
    let path = path.trim();
    let mut name = PathBuf::from(path);
    if name.file_name().is_none() || path.ends_with(std::path::is_separator) {
        return Err("Enter a project file name.");
    }
    if create && name.extension().is_none() {
        name.set_extension("veltopack");
    } else if !is_package(path) {
        return Err("Use the .veltopack extension.");
    }
    Ok(name)
}

pub(crate) fn label(zh: bool) -> &'static str {
    static ZH: LazyLock<String> = LazyLock::new(|| tr(true, "Sessions"));
    if zh { &ZH } else { "Sessions" }
}

#[derive(Default)]
pub(crate) struct Sessions {
    manager: manager::Manager,
    participants: participants::Participants,
    package_path: Option<String>,
}

impl Sessions {
    pub(crate) fn package(&mut self, package: &Value) {
        self.package_path = package["path"].as_str().map(str::to_owned);
    }

    pub(crate) fn sync(&mut self, session_id: Option<&str>) {
        self.participants.sync(session_id);
    }

    pub(crate) fn response(&mut self, op: &str, reply: &Value) {
        self.participants.response(op, reply);
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let file = project_path(self.package_path.as_deref(), doc);
        self.manager
            .show(ui, file, self.participants.session_id(), zh);
        ui.separator();
        self.participants.show(ui, doc, zh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn package_paths_hide_internal_sources_and_reject_folder_names() {
        let (mut doc, _) = crate::arrangement::tests::document();
        doc.file = "working/project.velto".into();
        assert_eq!(project_path(None, &doc), "");
        assert_eq!(project_path(Some("Tour.veltopack"), &doc), "Tour.veltopack");
        doc.file = "Current.VELTOPACK".into();
        assert_eq!(project_path(None, &doc), doc.file);
        for name in ["project.velto", "take.wav", "archive/", "fake.veltopack/"] {
            assert!(!is_package(name));
            assert!(package_name(name, true).is_err());
        }
    }

    #[test]
    fn sessions_use_the_package_directory_until_the_package_closes() {
        let root = Path::new(if cfg!(windows) { r"C:\Tour" } else { "/Tour" });
        let mut sessions = Sessions::default();
        sessions.package(&json!({"path":root.join("Song.veltopack")}));
        let file = sessions.package_path.as_deref().unwrap();
        let request = open_request(file, "side", true, &[]).unwrap();
        assert_eq!(request["project"], json!(root.join("side.veltopack")));
        sessions.package(&Value::Null);
        assert!(sessions.package_path.is_none());
    }
}
