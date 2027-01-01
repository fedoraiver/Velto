//! This panel receives a private desktop reply. It is never serialized with
//! preferences, layouts or project data. Only the native dialog can grant trust.
use crate::{tr, widgets::UiPath};
use egui::{Button, Ui};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Record {
    id: String,
    format: String,
    plugin_id: String,
    class_id: String,
    module_id: String,
    path: String,
    fingerprint: String,
}

#[derive(Default)]
pub(crate) struct Editor {
    entries: Option<Vec<Record>>,
    pending: Option<&'static str>,
    failed: bool,
}

impl Editor {
    pub(crate) fn receive(&mut self, op: &str, reply: &Value) {
        if self.pending != Some(op) {
            return;
        }
        self.pending = None;
        self.entries = if reply["ok"] == true {
            serde_json::from_value(reply["result"]["entries"].clone()).ok()
        } else {
            None
        };
        self.failed = self.entries.is_none();
    }

    pub(crate) fn draw(&mut self, ui: &mut Ui, zh: bool) -> Option<Value> {
        let t = |s| tr(zh, s);
        ui.heading(t("Trusted local plug-ins"));
        ui.weak(t("Trust applies to local loading and editor access for this file version. Revoking it affects future requests and leaves running plug-ins open."));
        let label = if self.entries.is_some() {
            "Refresh"
        } else {
            "View trusted plug-ins"
        };
        if ui
            .add_enabled(self.pending.is_none(), Button::new(t(label)))
            .clicked()
        {
            self.pending = Some("list_plugin_trust");
            return Some(json!({"op":"list_plugin_trust"}));
        }
        if self.failed {
            ui.colored_label(ui.visuals().warn_fg_color, t("The verified desktop could not update local plug-in trust. Refresh and try again."));
        }
        let entries = self.entries.as_ref()?;
        if entries.is_empty() {
            ui.weak(t("No local plug-ins are trusted."));
        }
        for entry in entries {
            ui.separator();
            let revoke = ui
                .push_id(&entry.id, |ui| {
                    ui.strong(format!(
                        "{} · {}",
                        entry.format.to_ascii_uppercase(),
                        UiPath::new(&entry.path)
                    ));
                    ui.label(format!("{} · {}", t("Plug-in class"), entry.class_id));
                    ui.monospace(format!("SHA-256  {}", entry.fingerprint));
                    ui.collapsing(t("Plug-in identity"), |ui| {
                        ui.monospace(&entry.plugin_id);
                        ui.monospace(format!("{}  {}", t("Plug-in module"), entry.module_id));
                    });
                    ui.add_enabled(self.pending.is_none(), Button::new(t("Revoke trust")))
                        .clicked()
                })
                .inner;
            if revoke {
                self.pending = Some("revoke_plugin_trust");
                return Some(json!({"op":"revoke_plugin_trust", "id":entry.id}));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_trust_panel_revokes_only_the_selected_opaque_record() {
        let ctx = egui::Context::default();
        let mut editor = Editor::default();
        let mut command = None;
        super::super::click_input(&ctx, "View trusted plug-ins", |ui| {
            if let Some(request) = editor.draw(ui, false) {
                command = Some(request);
            }
        });
        assert_eq!(command.take(), Some(json!({"op":"list_plugin_trust"})));
        let path = r"\\?\C:\Demo\Drift.vst3";
        editor.receive(
            "list_plugin_trust",
            &json!({"ok":true,"result":{"entries":[{
                "id":"approval-42", "format":"vst3", "plugin_id":"vst3_01", "class_id":"01",
                "module_id":"module", "path":path, "fingerprint":"abc"
            }]}}),
        );
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(editor.draw(ui, false).is_none());
        });
        output.textures_delta.clear();
        let shown = if cfg!(windows) {
            r"C:\Demo\Drift.vst3"
        } else {
            path
        };
        assert!(output.shapes.iter().any(|s| matches!(
            &s.shape, egui::Shape::Text(text) if text.galley.text() == format!("VST3 · {shown}")
        )));
        super::super::click_input(&ctx, "Revoke trust", |ui| {
            if let Some(request) = editor.draw(ui, false) {
                command = Some(request);
            }
        });
        assert_eq!(editor.entries.as_ref().unwrap()[0].path, path);
        assert_eq!(
            command,
            Some(json!({"op":"revoke_plugin_trust","id":"approval-42"}))
        );
        editor.receive("revoke_plugin_trust", &json!({"ok":false}));
        assert!(editor.failed && editor.entries.is_none());
    }
}
