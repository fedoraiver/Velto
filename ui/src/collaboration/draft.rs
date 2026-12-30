use super::{Proposal, ProposalKind};
use crate::tr;
use egui::{Button, Ui};
use serde::Deserialize;
use serde_json::{Value, json};
use velto_protocol::Document;

#[derive(Deserialize)]
pub(super) struct Draft {
    pub(super) actor_id: String,
    dirty: bool,
    base_revision: u64,
    shared_revision: u64,
    can_submit: bool,
    #[serde(skip)]
    title: String,
    #[serde(skip)]
    confirming_discard: bool,
}

impl Draft {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        zh: bool,
        proposals: Option<&[Proposal]>,
    ) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        ui.strong(t(if self.dirty {
            "You have uncommitted changes."
        } else {
            "No uncommitted changes."
        }));
        ui.monospace(format!("{} · {}", t("Actor ID"), self.actor_id));
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{} · r{}", t("Draft base"), self.base_revision));
            ui.label(format!(
                "{} · r{}",
                t("Shared revision"),
                self.shared_revision
            ));
        });
        if self.dirty && self.base_revision != self.shared_revision {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                t("The shared project has changed since you started this draft."),
            );
        }
        let mut request = None;
        if self.dirty {
            request = self.actions(ui, doc, zh);
        }
        if let Some(rows) = proposals {
            ui.separator();
            ui.strong(t("My drafts pending review"));
            let mut mine = rows
                .iter()
                .filter(|row| row.kind == ProposalKind::Draft && row.actor == self.actor_id)
                .peekable();
            if mine.peek().is_none() {
                ui.weak(t("No drafts pending review."));
            }
            for row in mine {
                ui.label(&row.title);
                ui.monospace(&row.proposal_id);
                if row.stale {
                    ui.colored_label(ui.visuals().warn_fg_color, t("Outdated proposal."));
                }
            }
        }
        request
    }

    fn actions(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let revision = doc.revision;
        let mut request = None;
        if self.confirming_discard {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                t("Discard your uncommitted changes on all connections using this actor ID?"),
            );
            ui.horizontal_wrapped(|ui| {
                if ui.button(t("Cancel")).clicked() {
                    self.confirming_discard = false;
                }
                if ui.button(t("Confirm discard")).clicked() {
                    request = Some(json!({"op":"discard_draft","revision":revision}));
                }
            });
            return request;
        }
        ui.weak(t("Your draft is kept when you close the session."));
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Keep my draft")).clicked() {
                request = Some(json!({"op":"keep_draft","revision":revision}));
            }
            if ui.button(t("Discard my draft…")).clicked() {
                self.confirming_discard = true;
            }
        });
        if self.can_submit {
            ui.separator();
            ui.weak(t("Submitting shares the draft diff for review."));
            let label = ui.label(t("Proposal title"));
            ui.add(
                egui::TextEdit::singleline(&mut self.title)
                    .id_salt(("draft-title", &self.actor_id, &doc.file))
                    .hint_text(t("Summarize your changes")),
            )
            .labelled_by(label.id);
            let title = self.title.trim();
            let valid =
                !title.is_empty() && title.len() <= 256 && !title.chars().any(char::is_control);
            if !title.is_empty() && !valid {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    t("Use a single-line proposal title of 1 to 256 UTF-8 bytes."),
                );
            }
            if ui
                .add_enabled(
                    valid && doc.error.is_none() && doc.project.is_some(),
                    Button::new(t("Submit for review")),
                )
                .clicked()
            {
                request = Some(json!({"op":"submit_draft","revision":revision,"title":title}));
            }
        }
        request
    }
}
