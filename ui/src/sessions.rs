//! Manager requests run independently of the desktop's authenticated engine connection.

mod access;
mod manager;
mod participants;

use crate::tr;
use egui::Ui;
use serde_json::Value;
use std::sync::LazyLock;
use velto_protocol::Document;

pub(crate) use manager::open_request;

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
        let file = self.package_path.as_deref().unwrap_or(&doc.file);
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
    use std::path::Path;

    #[test]
    fn sessions_use_the_package_directory_until_the_package_closes() {
        let root = Path::new(if cfg!(windows) { r"C:\Tour" } else { "/Tour" });
        let mut sessions = Sessions::default();
        sessions.package(&json!({"path":root.join("Song.veltopack")}));
        let file = sessions.package_path.as_deref().unwrap();
        let request = open_request(file, "side", true, &[]).unwrap();
        assert_eq!(request["project"], json!(root.join("side.velto")));
        sessions.package(&Value::Null);
        assert!(sessions.package_path.is_none());
    }
}
