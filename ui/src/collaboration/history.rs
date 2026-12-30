use super::Draft;
use crate::tr;
use egui::{Button, TextEdit, Ui};
use serde::Deserialize;
use serde_json::{Value, json};
use velto_protocol::{Document, Status};

#[derive(Deserialize)]
pub(super) struct Transaction {
    id: u64,
    actor_id: String,
    name: String,
    applied: bool,
}

pub(super) fn transactions(
    ui: &mut Ui,
    doc: &Document,
    zh: bool,
    rows: &[Transaction],
    status: &Status,
) -> Option<Value> {
    let t = |s: &str| tr(zh, s);
    if rows.is_empty() {
        ui.weak(t("No recent transactions."));
    }
    let mut request = None;
    for row in rows.iter().rev() {
        ui.separator();
        ui.push_id(row.id, |ui| {
            ui.strong(format!("#{} · {}", row.id, row.name));
            let state = if row.applied { "Applied" } else { "Undone" };
            ui.label(format!("{} · {}", row.actor_id, t(state)));
            ui.horizontal_wrapped(|ui| {
                let valid = doc.project.is_some() && doc.error.is_none();
                let (op, label, available, id) = if row.applied {
                    ("undo", "Undo latest", status.can_undo, status.undo_id)
                } else {
                    ("redo", "Redo next", status.can_redo, status.redo_id)
                };
                if id == Some(row.id)
                    && ui
                        .add_enabled(available && valid, Button::new(t(label)))
                        .clicked()
                {
                    request =
                        Some(json!({"op":op,"revision":doc.revision,"transaction_id":row.id}));
                }
                if ui
                    .add_enabled(row.applied && valid, Button::new(t("Preview revert")))
                    .clicked()
                {
                    request = Some(json!({"op":"revert_transaction","revision":doc.revision,
                        "transaction_id":row.id,"preview":true}));
                }
            });
        });
    }
    request
}

#[derive(Deserialize)]
struct Commit {
    id: String,
    message: String,
    author: String,
    committer: String,
    tags: Vec<String>,
}

#[derive(Default)]
enum TagEdit {
    #[default]
    None,
    Set {
        commit: String,
        name: String,
    },
    Delete {
        commit: String,
        name: String,
    },
}

#[derive(Deserialize)]
struct Tag {
    id: String,
    name: String,
}

#[derive(Deserialize)]
pub(super) struct Snapshots {
    commits: Vec<Commit>,
    #[serde(default)]
    tags: Vec<Tag>,
    #[serde(skip)]
    message: String,
    #[serde(skip)]
    tag: TagEdit,
}

impl Snapshots {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        zh: bool,
        draft: Option<&Draft>,
    ) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let mut request = None;
        let valid = doc.error.is_none() && doc.project.is_some();
        if let Some(draft) = draft {
            draft.summary(ui, zh);
        }
        if draft.is_none_or(|d| d.status.can_save) {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.message)
                        .hint_text(t("Snapshot message (optional)")),
                );
                if ui
                    .add_enabled(valid, Button::new(t("Save snapshot")))
                    .clicked()
                {
                    let mut save = json!({"op":"save_package","revision":doc.revision});
                    if !self.message.trim().is_empty() {
                        save["message"] = self.message.trim().into();
                    }
                    request = Some(save);
                }
            });
        } else {
            ui.weak(t("You do not have permission to save this workspace."));
        }
        // The history page is bounded and can end at a shallow boundary.
        // A protected tag can outlive its original position in that list.
        for tag in self.tags.drain(..) {
            if let Some(row) = self.commits.iter_mut().find(|c| c.id == tag.id) {
                if !row.tags.contains(&tag.name) {
                    row.tags.push(tag.name);
                }
            } else {
                self.commits.push(Commit {
                    id: tag.id,
                    message: String::new(),
                    author: String::new(),
                    committer: String::new(),
                    tags: vec![tag.name],
                });
            }
        }
        if self.commits.is_empty() {
            ui.weak(t("No saved snapshots."));
        }
        let can_tag = draft.is_none_or(|d| d.status.can_tag);
        let can_restore = draft.is_none_or(|d| d.status.can_restore);
        for row in &self.commits {
            ui.separator();
            ui.push_id(&row.id, |ui| {
                if !row.message.is_empty() {
                    ui.strong(&row.message);
                }
                ui.monospace(&row.id);
                if !row.author.is_empty() {
                    ui.label(format!("{} · {}", t("Author"), row.author));
                }
                if !row.committer.is_empty() {
                    ui.label(format!("{} · {}", t("Committer"), row.committer));
                }
                let enabled = !row.id.trim().is_empty();
                ui.horizontal_wrapped(|ui| {
                    for (op, label) in [
                        ("revert_commit", "Preview revert"),
                        ("restore_snapshot", "Preview restore"),
                    ] {
                        if op == "restore_snapshot" && !can_restore {
                            continue;
                        }
                        if ui
                            .add_enabled(valid && enabled, Button::new(t(label)))
                            .clicked()
                        {
                            request = Some(json!({"op":op,"commit":row.id,
                                "revision":doc.revision,"preview":true}));
                        }
                    }
                });
                if let Some(cmd) = self
                    .tag
                    .show(ui, zh, row, can_tag && enabled, &self.commits)
                {
                    request = Some(cmd);
                }
            });
        }
        request
    }
}

impl TagEdit {
    fn show(
        &mut self,
        ui: &mut Ui,
        zh: bool,
        row: &Commit,
        allowed: bool,
        commits: &[Commit],
    ) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        for name in &row.tags {
            ui.horizontal_wrapped(|ui| {
                ui.monospace(name);
                if allowed && ui.small_button(t("Delete tag…")).clicked() {
                    *self = Self::Delete {
                        commit: row.id.clone(),
                        name: name.clone(),
                    };
                }
            });
        }
        if !allowed {
            return None;
        }
        match self {
            Self::Set { commit, name } if *commit == row.id => {
                ui.add(TextEdit::singleline(name).hint_text(t("Tag name")));
                let tag = name.trim();
                let present = |c: &Commit| c.tags.iter().any(|n| n == tag);
                let duplicate = commits.iter().any(present);
                let label = if duplicate {
                    "Tag already exists"
                } else {
                    "Create tag"
                };
                let valid = !tag.is_empty() && !duplicate && !tag.chars().any(char::is_control);
                if ui.add_enabled(valid, Button::new(t(label))).clicked() {
                    return Some(json!({"op":"set_snapshot_tag","name":tag,"commit":row.id}));
                }
            }
            Self::Delete { commit, name } if *commit == row.id => {
                ui.label(format!("{} · {}", t("Delete this tag?"), name));
                if ui.button(t("Confirm tag deletion")).clicked() {
                    return Some(json!({"op":"set_snapshot_tag","name":name,"commit":null}));
                }
            }
            _ => {
                if ui.small_button(t("Add tag…")).clicked() {
                    *self = Self::Set {
                        commit: row.id.clone(),
                        name: String::new(),
                    };
                }
                return None;
            }
        }
        if ui.button(t("Cancel")).clicked() {
            *self = Self::None;
        }
        None
    }
}
