use super::{Proposal, ProposalKind};
use crate::tr;
use egui::{Button, Ui};
use serde::Deserialize;
use serde_json::{Value, json};
use velto_protocol::Document;

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Workspace {
    Shared,
    Independent,
}

#[derive(Deserialize, PartialEq, Eq)]
pub(super) struct DraftStatus {
    actor_id: String,
    workspace: Workspace,
    revision: u64,
    dirty: bool,
    base_revision: u64,
    shared_revision: u64,
    behind: bool,
    can_submit: bool,
    pub(super) can_save: bool,
    pub(super) can_tag: bool,
    pub(super) can_restore: bool,
    #[serde(default)]
    isolated: bool,
}

impl DraftStatus {
    pub(super) fn read(value: &Value) -> Option<Self> {
        Self::deserialize(value)
            .ok()
            .filter(|status| !status.actor_id.trim().is_empty())
    }
}

#[derive(Default)]
enum Confirmation {
    #[default]
    None,
    Discard,
    Update(String, String),
    Withdraw(String),
}

pub(super) struct Draft {
    pub(super) status: DraftStatus,
    title: String,
    confirmation: Confirmation,
}

impl Draft {
    pub(super) fn new(status: DraftStatus) -> Self {
        Self {
            status,
            title: String::new(),
            confirmation: Confirmation::None,
        }
    }

    pub(super) fn summary(&self, ui: &mut Ui, zh: bool) {
        let t = |s: &str| tr(zh, s);
        let status = &self.status;
        let shared = status.workspace == Workspace::Shared;
        ui.strong(t(if shared {
            "Shared workspace"
        } else {
            "Independent workspace"
        }));
        ui.weak(t(if shared {
            "Edits and undo history are shared. Saving publishes everyone's changes."
        } else {
            "Only connections using your independent workspace share its edits and history."
        }));
        ui.monospace(format!("{} · {}", t("Actor ID"), status.actor_id));
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} · r{}", t("Draft base"), status.base_revision));
            ui.label(format!(
                "{} · r{}",
                t("Shared revision"),
                status.shared_revision
            ));
        });
        if status.isolated {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                t("Recovered draft. Save a copy to keep these changes."),
            );
        } else if status.behind {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                t("The shared project has changed since you started this draft."),
            );
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        zh: bool,
        proposals: Option<&[Proposal]>,
    ) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        self.summary(ui, zh);
        let status = &self.status;
        ui.strong(t(if status.dirty {
            "You have uncommitted changes."
        } else {
            "No uncommitted changes."
        }));
        let mut request = None;
        if status.behind && !status.isolated {
            ui.weak(t(
                "Sync merges the latest saved version into your workspace and keeps your edits.",
            ));
            if ui
                .add_enabled(
                    doc.error.is_none() && doc.project.is_some(),
                    Button::new(t("Preview sync")),
                )
                .clicked()
            {
                return Some(json!({"op":"sync_workspace","revision":doc.revision,"preview":true}));
            }
        }
        if status.dirty && !status.isolated {
            ui.weak(t(if status.can_save {
                "Use Git snapshots to save with a message."
            } else {
                "You do not have permission to save this workspace."
            }));
        }
        if status.dirty {
            request = self.actions(ui, doc, zh);
        }
        if let Some(rows) = proposals {
            ui.separator();
            ui.strong(t("My drafts pending review"));
            let actor = &self.status.actor_id;
            let mut mine = rows
                .iter()
                .filter(|row| row.kind == ProposalKind::Draft && row.actor == *actor)
                .peekable();
            if mine.peek().is_none() {
                ui.weak(t("No drafts pending review."));
            }
            for row in mine {
                ui.push_id(&row.proposal_id, |ui| {
                    ui.label(&row.title);
                    ui.monospace(&row.proposal_id);
                    row.show_versions(ui, zh);
                    if row.stale {
                        ui.colored_label(ui.visuals().warn_fg_color, t("Outdated proposal."));
                    }
                    if let Some(cmd) =
                        proposal_actions(ui, doc, zh, row, &self.status, &mut self.confirmation)
                    {
                        request = Some(cmd);
                    }
                });
                ui.separator();
            }
        }
        request
    }

    fn actions(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let revision = doc.revision;
        let mut request = None;
        if matches!(self.confirmation, Confirmation::Discard) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                t("Discard your uncommitted changes on all connections using this actor ID?"),
            );
            ui.horizontal_wrapped(|ui| {
                if ui.button(t("Cancel")).clicked() {
                    self.confirmation = Confirmation::None;
                }
                if ui.button(t("Confirm discard")).clicked() {
                    request = Some(json!({"op":"discard_draft","revision":revision}));
                }
            });
            return request;
        }
        if self.status.workspace == Workspace::Independent {
            ui.weak(t("Your draft is kept when you close the session."));
            ui.horizontal_wrapped(|ui| {
                if ui.button(t("Keep my draft")).clicked() {
                    request = Some(json!({"op":"keep_draft","revision":revision}));
                }
                if ui.button(t("Discard my draft…")).clicked() {
                    self.confirmation = Confirmation::Discard;
                }
            });
        }
        if self.status.can_submit && !self.status.isolated {
            ui.separator();
            ui.weak(t("Submitting shares the draft diff for review."));
            if let Some(title) = proposal_title(ui, doc, zh, &mut self.title, "Submit for review") {
                request = Some(json!({"op":"submit_draft","revision":revision,"title":title}));
            }
        }
        request
    }
}

fn proposal_title<'a>(
    ui: &mut Ui,
    doc: &Document,
    zh: bool,
    input: &'a mut String,
    button: &str,
) -> Option<&'a str> {
    let t = |s: &str| tr(zh, s);
    let label = ui.label(t("Proposal title"));
    ui.add(
        egui::TextEdit::singleline(input)
            .id_salt(("draft-title", button, &doc.file))
            .hint_text(t("Summarize your changes")),
    )
    .labelled_by(label.id);
    let title = input.trim();
    let valid = !title.is_empty() && title.len() <= 256 && !title.chars().any(char::is_control);
    if !title.is_empty() && !valid {
        ui.colored_label(
            ui.visuals().error_fg_color,
            t("Use a single-line proposal title of 1 to 256 UTF-8 bytes."),
        );
    }
    ui.add_enabled(
        valid && doc.error.is_none() && doc.project.is_some(),
        Button::new(t(button)),
    )
    .clicked()
    .then_some(title)
}

fn proposal_actions(
    ui: &mut Ui,
    doc: &Document,
    zh: bool,
    row: &Proposal,
    status: &DraftStatus,
    confirmation: &mut Confirmation,
) -> Option<Value> {
    let version = row.version?;
    let id = &row.proposal_id;
    if id.is_empty() {
        return None;
    }
    let t = |s: &str| tr(zh, s);
    let can_update =
        status.dirty && status.can_submit && !status.isolated && row.can_update != Some(false);
    let can_withdraw = row.can_withdraw != Some(false);
    match confirmation {
        Confirmation::Update(target, input) if target == id && can_update => {
            ui.weak(t(
                "Submit the current draft as a new version of this proposal.",
            ));
            if let Some(title) = proposal_title(ui, doc, zh, input, "Confirm update") {
                return Some(json!({"op":"update_draft_proposal","revision":doc.revision,
                    "proposal_id":id,"version":version,"title":title}));
            }
        }
        Confirmation::Withdraw(target) if target == id && can_withdraw => {
            ui.weak(t(
                "Withdraw this proposal from review? Your draft will be kept.",
            ));
            if ui.button(t("Confirm withdrawal")).clicked() {
                return Some(
                    json!({"op":"withdraw_draft_proposal","revision":doc.revision,
                    "proposal_id":id,"version":version}),
                );
            }
        }
        _ => {
            ui.horizontal_wrapped(|ui| {
                if can_update && ui.button(t("Update proposal…")).clicked() {
                    *confirmation = Confirmation::Update(id.clone(), row.title.clone());
                }
                if can_withdraw && ui.button(t("Withdraw proposal…")).clicked() {
                    *confirmation = Confirmation::Withdraw(id.clone());
                }
            });
            return None;
        }
    }
    if ui.button(t("Cancel")).clicked() {
        *confirmation = Confirmation::None;
    }
    None
}
