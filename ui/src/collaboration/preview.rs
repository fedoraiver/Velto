use crate::tr;
use egui::{Button, ScrollArea, TextEdit, Ui};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use velto_protocol::Document;

#[derive(Default, PartialEq)]
enum Choice {
    #[default]
    Undecided,
    Current,
    Original,
    Manual,
}

#[derive(Deserialize)]
struct Conflict {
    id: String,
    current: String,
    original: String,
    #[serde(skip)]
    choice: Choice,
    #[serde(skip)]
    manual: String,
}

impl Conflict {
    fn show(&mut self, ui: &mut Ui, zh: bool) {
        let t = |s: &str| tr(zh, s);
        ui.strong(&self.id);
        for (label, text) in [
            ("Current text", &self.current),
            ("Original text", &self.original),
        ] {
            ui.label(t(label));
            if text.is_empty() {
                ui.weak(t("Missing row"));
            } else {
                text_block(ui, label, text);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.choice, Choice::Current, t("Keep current"));
            ui.radio_value(&mut self.choice, Choice::Original, t("Use original"));
            ui.radio_value(&mut self.choice, Choice::Manual, t("Edit manually"));
        });
        if self.choice == Choice::Manual {
            ui.add(
                TextEdit::multiline(&mut self.manual)
                    .id_salt("manual")
                    .desired_rows(3)
                    .code_editor(),
            );
        }
    }
}

fn text_block(ui: &mut Ui, salt: &str, text: &str) {
    ScrollArea::both()
        .id_salt(salt)
        .max_height(200.)
        .show(ui, |ui| {
            ui.monospace(text);
        });
}

// Keep the exact target, revision and choices that produced the displayed diff.
pub(super) struct Preview {
    request: Value,
    diff: String,
    changed: bool,
    conflicts: Vec<Conflict>,
    pub(super) error: Option<String>,
    pub(super) cancelled: bool,
}

impl Preview {
    pub(super) fn read(request: Value, result: &Value) -> Option<Self> {
        let mut conflicts = match request["op"].as_str()? {
            "revert_transaction" | "revert_commit" => {
                Vec::<Conflict>::deserialize(&result["conflicts"]).ok()?
            }
            "sync_workspace" | "restore_snapshot" => Vec::new(),
            _ => return None,
        };
        let mut ids = HashSet::new();
        for row in &mut conflicts {
            if row.id.trim().is_empty() || !ids.insert(&row.id) {
                return None;
            }
            row.manual.clone_from(&row.current);
        }
        Some(Self {
            request,
            diff: result["diff"].as_str()?.to_owned(),
            changed: result["changed"].as_bool()?,
            conflicts,
            error: None,
            cancelled: false,
        })
    }

    fn resolve(&self) -> Option<Value> {
        let mut command = self.request.clone();
        for row in &self.conflicts {
            command["resolutions"][&row.id] = match row.choice {
                Choice::Undecided => return None,
                Choice::Current => json!("current"),
                Choice::Original => json!("original"),
                Choice::Manual => json!({"manual":row.manual}),
            };
        }
        command["preview"] = json!(!self.conflicts.is_empty());
        Some(command)
    }

    pub(super) fn show(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let op = self.request["op"].as_str()?;
        let syncing = op == "sync_workspace";
        let (label, hint) = match op {
            "restore_snapshot" => (
                "Restore snapshot",
                "Restoring replaces the current workspace with this snapshot.",
            ),
            "sync_workspace" => (
                "Sync workspace",
                "Sync merges the latest saved version into your workspace and keeps your edits.",
            ),
            _ => (
                "Apply revert",
                "Reverting creates a new draft transaction. The saved package stays unchanged.",
            ),
        };
        ui.strong(t("Project diff"));
        if let Some(message) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, t(message));
        }
        if let Some(id) = self.request["commit"].as_str() {
            ui.monospace(id);
        } else if let Some(id) = self.request["transaction_id"].as_u64() {
            ui.monospace(format!("#{id}"));
        }
        ui.weak(t(hint));
        if !self.diff.is_empty() {
            text_block(ui, "diff", &self.diff);
        } else if !self.changed && self.conflicts.is_empty() {
            ui.weak(t("No content changes."));
        }
        if !self.conflicts.is_empty() {
            ui.strong(t("Resolve each conflict to preview the result."));
            for row in &mut self.conflicts {
                ui.separator();
                let id = ui.make_persistent_id(&row.id);
                ui.push_id(id, |ui| row.show(ui, zh));
            }
        }
        let mut command = None;
        ui.horizontal_wrapped(|ui| {
            let ready = self
                .conflicts
                .iter()
                .all(|row| row.choice != Choice::Undecided)
                && (self.changed || !self.conflicts.is_empty() || syncing)
                && doc.error.is_none()
                && doc.project.is_some();
            let action = if self.conflicts.is_empty() {
                label
            } else {
                "Preview resolutions"
            };
            if ui.add_enabled(ready, Button::new(t(action))).clicked() {
                command = self.resolve();
            }
            if ui.button(t("Cancel")).clicked() {
                self.cancelled = true;
            }
        });
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_resolutions_preserve_manual_text_and_reject_ambiguous_conflict_ids() {
        let request = json!({"op":"revert_commit","revision":7,"commit":"full-id","preview":true});
        let mut result = json!({"revision":7,"changed":false,"diff":"","conflicts":[
            {"id":"track:a:gain","current":"gain 5","original":"gain 2"},
            {"id":"track:b:pan","current":"pan -1","original":"pan 1"},
            {"id":"track:c","current":"","original":"track c\r\n"}
        ]});
        let mut preview = Preview::read(request.clone(), &result).unwrap();
        preview.conflicts[0].choice = Choice::Current;
        preview.conflicts[1].choice = Choice::Original;
        assert!(preview.resolve().is_none());
        preview.conflicts[2].choice = Choice::Manual;
        preview.conflicts[2].manual = "  track c  \r\n".into();
        assert_eq!(
            preview.resolve(),
            Some(json!({
                "op":"revert_commit","revision":7,"commit":"full-id","preview":true,
                "resolutions":{"track:a:gain":"current","track:b:pan":"original",
                    "track:c":{"manual":"  track c  \r\n"}}
            }))
        );
        result["conflicts"][1]["id"] = json!("track:a:gain");
        assert!(Preview::read(request, &result).is_none());
    }
}
