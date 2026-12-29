//! Manager requests run independently of the desktop's authenticated engine connection.

mod manager;
mod participants;

use crate::tr;
use egui::Ui;
use serde_json::Value;
use std::sync::LazyLock;
use velto_protocol::Document;

pub(crate) fn label(zh: bool) -> &'static str {
    static ZH: LazyLock<String> = LazyLock::new(|| tr(true, "Sessions"));
    if zh { &ZH } else { "Sessions" }
}

#[derive(Default)]
pub(crate) struct Sessions {
    manager: manager::Manager,
    participants: participants::Participants,
}

impl Sessions {
    pub(crate) fn sync(&mut self, session_id: Option<&str>) {
        self.participants.sync(session_id);
    }

    pub(crate) fn response(&mut self, op: &str, reply: &Value) {
        self.participants.response(op, reply);
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        self.manager
            .show(ui, doc, self.participants.session_id(), zh);
        ui.separator();
        self.participants.show(ui, doc, zh)
    }
}
