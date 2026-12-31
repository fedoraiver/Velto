//! Desktop review uses the same revision-checked operations as the command palette.
use crate::tr;
use egui::{Button, ScrollArea, Ui};
use serde::Deserialize;
use serde_json::{Value, json};
use velto_protocol::Document;

mod draft;
mod history;
mod preview;
use draft::{Draft, DraftStatus};
use history::{Snapshots, Transaction};
use preview::Preview;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Proposals,
    Draft,
    History,
    Snapshots,
    Changes,
    Mode,
}

impl Tab {
    fn query(self, managed: bool, has_status: bool) -> &'static str {
        match self {
            Self::Draft if !has_status => "draft_status",
            Self::History | Self::Snapshots if managed && !has_status => "draft_status",
            Self::Proposals | Self::Draft => "list_proposals",
            Self::History => "list_transactions",
            Self::Snapshots => "list_commits",
            Self::Changes => "list_changes",
            Self::Mode => "realtime_status",
        }
    }
}

#[derive(Deserialize)]
struct ProposalVersion {
    version: u64,
    title: String,
    shared_revision: u64,
    diff: String,
}

#[derive(Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ProposalKind {
    #[default]
    Transaction,
    Draft,
}

#[derive(Deserialize)]
struct Proposal {
    #[serde(default)]
    kind: ProposalKind,
    proposal_id: String,
    title: String,
    actor: String,
    project_id: String,
    revision: u64,
    shared_revision: Option<u64>,
    version: Option<u64>,
    #[serde(default)]
    versions: Vec<ProposalVersion>,
    diff: String,
    edits: Vec<Value>,
    count: usize,
    changed: bool,
    preview: bool,
    stale: bool,
    can_accept: Option<bool>,
    can_reject: Option<bool>,
    can_update: Option<bool>,
    can_withdraw: Option<bool>,
}

impl Proposal {
    fn show_versions(&self, ui: &mut Ui, zh: bool) {
        let Some(version) = self.version else {
            return;
        };
        ui.label(format!("{} · {version}", tr(zh, "Version")));
        for old in self.versions.iter().rev().filter(|v| v.version < version) {
            ui.collapsing(
                format!(
                    "{} {} · {} · r{}",
                    tr(zh, "Previous version"),
                    old.version,
                    old.title,
                    old.shared_revision
                ),
                |ui| {
                    ui.monospace(&old.diff);
                },
            );
        }
    }

    fn complete(&self) -> bool {
        self.preview
            && self.changed
            && !self.actor.trim().is_empty()
            && !self.diff.trim().is_empty()
            && self.count == self.edits.len()
            && match self.kind {
                ProposalKind::Transaction => self.count > 0,
                ProposalKind::Draft => {
                    self.count == 0
                        && self.shared_revision.is_some()
                        && !self.title.trim().is_empty()
                }
            }
    }
}

fn contains_credential(value: &Value) -> bool {
    match value {
        Value::Object(fields) => {
            fields.contains_key("credential") || fields.values().any(contains_credential)
        }
        Value::Array(items) => items.iter().any(contains_credential),
        _ => false,
    }
}

#[derive(Deserialize)]
struct Change {
    transaction_id: String,
    actor: String,
    revision: u64,
    #[serde(default)]
    parameters: Vec<String>,
    #[serde(default)]
    objects: Vec<String>,
    dependencies: Vec<String>,
    #[serde(default)]
    blocked_by: Vec<String>,
    blocked_reason: Option<String>,
    can_undo: bool,
}

#[derive(Deserialize)]
struct Realtime {
    mode: String,
    owns_devices: bool,
    active: bool,
    recording: bool,
    can_sleep: bool,
    sleep_blocked_by: Option<String>,
}

#[derive(Default)]
enum View {
    #[default]
    Empty,
    Pending(Value, Option<Box<Preview>>),
    Failed(String),
    Proposals(Vec<Proposal>),
    History(Vec<Transaction>),
    Snapshots(Snapshots),
    Preview(Preview),
    Changes(Vec<Change>),
    Mode(Realtime),
}

#[derive(Default)]
pub(crate) struct Collaboration {
    session_id: Option<String>,
    file: String,
    revision: u64,
    tab: Tab,
    view: View,
    reviewing: Option<String>,
    draft: Option<Draft>,
    observed: Option<DraftStatus>,
}

impl Collaboration {
    pub(crate) fn select_section(&mut self, id: &str) {
        let tab = match id {
            "proposals" => Tab::Proposals,
            "draft" => Tab::Draft,
            "transactions" => Tab::History,
            "commits" => Tab::Snapshots,
            "undo_change" => Tab::Changes,
            "session_mode" => Tab::Mode,
            _ => return,
        };
        if self.tab != tab {
            self.tab = tab;
            self.invalidate();
        }
    }

    fn invalidate(&mut self) {
        self.reviewing = None;
        self.draft = None;
        self.view = View::Empty;
    }

    pub(crate) fn sync(&mut self, session_id: Option<&str>) {
        if self.session_id.as_deref() != session_id {
            *self = Self {
                session_id: session_id.map(str::to_owned),
                ..Self::default()
            };
        }
    }

    // A shared save or a change in grants can leave the local revision unchanged.
    pub(crate) fn observe_draft(&mut self, draft: &Value) {
        let next = DraftStatus::read(draft);
        let previous = self
            .draft
            .as_ref()
            .map(|d| &d.status)
            .or(self.observed.as_ref());
        if previous.is_some() && previous != next.as_ref() {
            self.invalidate();
        }
        self.observed = next;
    }

    pub(crate) fn response(&mut self, op: &str, reply: &Value) {
        if reply["ok"] == true
            && matches!(
                op,
                "set_participant"
                    | "bind_session"
                    | "save_package"
                    | "keep_draft"
                    | "discard_draft"
                    | "submit_draft"
                    | "update_draft_proposal"
                    | "withdraw_draft_proposal"
                    | "resolve_proposal"
                    | "set_snapshot_tag"
                    | "undo"
                    | "redo"
                    | "undo_change"
            )
        {
            self.invalidate();
            return;
        }
        if !matches!(&self.view, View::Pending(request, _) if request["op"] == op) {
            return;
        }
        let View::Pending(request, retry) = std::mem::take(&mut self.view) else {
            return;
        };
        if reply["ok"] != true {
            let error = reply["error"]
                .as_str()
                .unwrap_or("Collaboration request failed.")
                .to_owned();
            if reply["code"] == "invalid"
                && let Some(mut preview) = retry
            {
                preview.error = Some(error);
                self.view = View::Preview(*preview);
                return;
            }
            if op != "list_proposals" || reply["code"] == "denied" {
                self.draft = None;
            }
            self.view = View::Failed(error);
            return;
        }
        let result = &reply["result"];
        if (matches!(
            op,
            "draft_status" | "list_proposals" | "list_changes" | "list_transactions"
        ) || request["preview"] == true)
            && result["revision"] != self.revision
        {
            self.draft = None;
            self.view = View::Failed(
                "Project revision changed. Refresh to review the latest changes.".into(),
            );
            return;
        }
        self.view = match op {
            "draft_status" => {
                self.draft = DraftStatus::read(result).map(Draft::new);
                self.draft.as_ref().map(|_| View::Empty)
            }
            _ if contains_credential(result) => None,
            "list_proposals" => Vec::deserialize(&result["proposals"])
                .ok()
                .map(View::Proposals),
            "list_transactions" => Vec::deserialize(&result["transactions"])
                .ok()
                .map(View::History),
            "list_commits" => Snapshots::deserialize(result).ok().map(View::Snapshots),
            _ if request["preview"] == true => Preview::read(request, result).map(View::Preview),
            "list_changes" => Vec::deserialize(&result["changes"]).ok().map(View::Changes),
            "realtime_status" | "set_realtime_mode" => {
                Realtime::deserialize(result).ok().map(View::Mode)
            }
            _ => Some(View::Empty),
        }
        .unwrap_or_else(|| View::Failed("Invalid collaboration response.".into()));
    }

    #[cfg(test)]
    pub(crate) fn show(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        self.show_with_status(ui, doc, zh, &Default::default())
    }

    pub(crate) fn show_with_status(
        &mut self,
        ui: &mut Ui,
        doc: &Document,
        zh: bool,
        status: &velto_protocol::Status,
    ) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let previous = self.tab;
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Proposals, "Proposals"),
                (Tab::Draft, "My draft"),
                (Tab::History, "Workspace history"),
                (Tab::Snapshots, "Git snapshots"),
                (Tab::Changes, "Selective undo"),
                (Tab::Mode, "Session mode"),
            ] {
                ui.selectable_value(&mut self.tab, tab, t(label));
            }
            refresh = ui.button(t("Refresh")).clicked();
        });
        ui.separator();
        if self.file != doc.file || self.revision != doc.revision || previous != self.tab || refresh
        {
            self.file.clone_from(&doc.file);
            self.revision = doc.revision;
            self.invalidate();
        }
        let managed = self.session_id.is_some();
        let request = match &mut self.view {
            View::Empty => Some(json!({"op":self.tab.query(managed, self.draft.is_some())})),
            View::Pending(..) => {
                ui.weak(t("Waiting for a response…"));
                None
            }
            View::Failed(message) => {
                ui.colored_label(ui.visuals().error_fg_color, t(message));
                if self.tab == Tab::Draft {
                    self.draft.as_mut()?.show(ui, doc, zh, None)
                } else {
                    None
                }
            }
            View::Proposals(rows) => match &mut self.draft {
                Some(draft) => draft.show(ui, doc, zh, Some(rows)),
                None => proposals(ui, doc, zh, rows, &mut self.reviewing, managed),
            },
            View::History(rows) => {
                if let Some(draft) = &self.draft {
                    draft.summary(ui, zh);
                }
                history::transactions(ui, doc, zh, rows, status)
            }
            View::Snapshots(snapshots) => snapshots.show(ui, doc, zh, self.draft.as_ref()),
            View::Preview(preview) => {
                let command = preview.show(ui, doc, zh);
                if preview.cancelled {
                    self.invalidate();
                }
                command
            }
            View::Changes(rows) => changes(ui, doc, zh, rows),
            View::Mode(status) => status.show(ui, zh),
        }?;
        self.reviewing = None;
        if request["preview"] != true
            && !matches!(
                request["op"].as_str(),
                Some("list_proposals" | "list_transactions" | "list_commits")
            )
        {
            self.draft = None;
        }
        // Keep manual input editable when validation of a resolution fails.
        let retry = match std::mem::take(&mut self.view) {
            View::Preview(preview) if request["preview"] == true => Some(Box::new(preview)),
            _ => None,
        };
        self.view = View::Pending(request.clone(), retry);
        Some(request)
    }
}

fn proposals(
    ui: &mut Ui,
    doc: &Document,
    zh: bool,
    rows: &[Proposal],
    reviewing: &mut Option<String>,
    managed: bool,
) -> Option<Value> {
    let t = |s: &str| tr(zh, s);
    if rows.is_empty() {
        ui.weak(t("No pending proposals."));
    }
    let mut request = None;
    for row in rows {
        ui.push_id(&row.proposal_id, |ui| {
            ui.strong(&row.title);
            let draft = row.kind == ProposalKind::Draft;
            if draft {
                ui.label(format!("{} · {}", row.actor, t("Draft proposal")));
                row.show_versions(ui, zh);
                if let Some(shared) = row.shared_revision {
                    ui.label(format!("{} · r{shared}", t("Shared revision")));
                }
            } else {
                ui.label(format!(
                    "{} · r{} · {} ({})",
                    row.actor,
                    row.revision,
                    t("Edits"),
                    row.count
                ));
            }
            let current = !row.stale
                && row.revision == doc.revision
                && doc.error.is_none()
                && doc.project.as_ref().is_some_and(|p| p.id == row.project_id);
            let can_reject = row.can_reject.unwrap_or(!managed && !draft);
            let can_accept = row.can_accept.unwrap_or(!managed && !draft);
            if !current {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    t(if can_reject {
                        "Outdated proposal. You can still reject it."
                    } else {
                        "Outdated proposal."
                    }),
                );
            }
            if reviewing.as_ref() != Some(&row.proposal_id) {
                if ui.button(t("Review proposal")).clicked() {
                    *reviewing = Some(row.proposal_id.clone());
                }
                return;
            }
            ui.monospace(&row.proposal_id);
            ui.label(t("Project diff"));
            ScrollArea::vertical()
                .id_salt("diff")
                .max_height(220.)
                .show(ui, |ui| {
                    ui.monospace(&row.diff);
                });
            if !draft {
                ui.collapsing(t("Edit commands"), |ui| {
                    for edit in &row.edits {
                        ui.monospace(edit.to_string());
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                for (accept, label) in [(true, "Accept proposal"), (false, "Reject proposal")] {
                    let enabled = !row.proposal_id.is_empty()
                        && if accept {
                            current && row.complete() && can_accept
                        } else {
                            can_reject
                        };
                    if ui.add_enabled(enabled, Button::new(t(label))).clicked() {
                        let mut command = json!({"op":"resolve_proposal","revision":doc.revision,
                            "proposal_id":row.proposal_id,"accept":accept});
                        if let Some(version) = row.version {
                            command["version"] = version.into();
                        }
                        request = Some(command);
                    }
                }
                if ui.button(t("Cancel")).clicked() {
                    *reviewing = None;
                }
            });
        });
        ui.separator();
    }
    request
}

fn changes(ui: &mut Ui, doc: &Document, zh: bool, rows: &[Change]) -> Option<Value> {
    let t = |s: &str| tr(zh, s);
    if rows.is_empty() {
        ui.weak(t("No recent transactions."));
    }
    let mut request = None;
    for row in rows.iter().rev() {
        ui.push_id(&row.transaction_id, |ui| {
            ui.strong(format!("{} · r{}", row.actor, row.revision));
            ui.monospace(&row.transaction_id);
            for (label, values) in [
                ("Changed objects", &row.objects),
                ("Changed parameters", &row.parameters),
                ("Depends on", &row.dependencies),
                ("Blocked by", &row.blocked_by),
            ] {
                if !values.is_empty() {
                    ui.label(format!("{} · {}", t(label), values.join(", ")));
                }
            }
            if let Some(reason) = &row.blocked_reason {
                ui.colored_label(ui.visuals().warn_fg_color, t(reason));
            }
            let enabled = row.can_undo
                && row.blocked_reason.is_none()
                && row.blocked_by.is_empty()
                && !row.actor.is_empty()
                && !row.transaction_id.is_empty()
                && doc.error.is_none()
                && doc.project.is_some();
            if ui
                .add_enabled(enabled, Button::new(t("Undo this change")))
                .clicked()
            {
                request = Some(json!({"op":"undo_change","revision":doc.revision,
                    "transaction_id":row.transaction_id,"actor":row.actor}));
            }
        });
        ui.separator();
    }
    request
}

impl Realtime {
    fn show(&self, ui: &mut Ui, zh: bool) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                ("foreground", "Foreground mode"),
                ("background", "Background mode"),
                ("realtime", "Real-time mode"),
                ("sleeping", "Sleep mode"),
            ] {
                let selected = self.mode == mode;
                let enabled = mode != "sleeping" || self.can_sleep;
                if ui
                    .add_enabled(enabled, Button::new(t(label)).selected(selected))
                    .clicked()
                    && !selected
                {
                    request = Some(json!({"op":"set_realtime_mode","mode":mode}));
                }
            }
        });
        ui.weak(t(
            "Real-time mode reserves devices for this session. Sleep releases idle devices.",
        ));
        ui.label(t(if self.owns_devices {
            "Devices reserved"
        } else {
            "Devices not reserved"
        }));
        ui.label(t(if self.active {
            "Real-time work active"
        } else {
            "Real-time work idle"
        }));
        ui.label(t(if self.recording {
            "Recording in progress"
        } else {
            "Not recording"
        }));
        if !self.can_sleep {
            ui.colored_label(ui.visuals().warn_fg_color, t("Sleep unavailable"));
            if let Some(reason) = &self.sleep_blocked_by {
                ui.label(reason);
            }
        }
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::click_input;
    use egui::Context;

    mod drafts;
    mod history;

    struct Page {
        ctx: Context,
        doc: Document,
        status: velto_protocol::Status,
        page: Collaboration,
    }

    impl Page {
        fn new() -> Self {
            let mut test = Self {
                ctx: Context::default(),
                doc: crate::arrangement::tests::document().0,
                status: Default::default(),
                page: Collaboration::default(),
            };
            test.page.sync(Some("first"));
            assert_eq!(test.frame(), Some(json!({"op":"list_proposals"})));
            assert_eq!(test.frame(), None);
            test
        }

        fn frame(&mut self) -> Option<Value> {
            let mut request = None;
            let mut output = self.ctx.run_ui(Default::default(), |ui| {
                request = request.take().or_else(|| {
                    self.page
                        .show_with_status(ui, &self.doc, false, &self.status)
                });
            });
            output.textures_delta.clear();
            request
        }

        fn click(&mut self, label: &str) -> Option<Value> {
            let mut request = None;
            click_input(&self.ctx, label, |ui| {
                if let Some(cmd) = self
                    .page
                    .show_with_status(ui, &self.doc, false, &self.status)
                {
                    assert!(request.replace(cmd).is_none());
                }
            });
            request
        }

        fn reply(&mut self, op: &str, result: Value) {
            self.page.response(op, &json!({"ok":true,"result":result}));
        }

        fn proposal(&mut self, stale: bool, can_accept: bool, can_reject: bool) {
            let revision = self.doc.revision;
            self.reply(
                "list_proposals",
                json!({"revision":revision, "proposals":[{
                    "proposal_id":"p1","actor":"agent-1","title":"Adjust gain",
                    "project_id":self.doc.project.as_ref().unwrap().id,
                    "revision":if stale { revision - 1 } else { revision },
                    "edits":[{"op":"set_track","track":"keys","gain":-3}],
                    "count":1,"changed":true,"preview":true,"stale":stale,
                    "can_accept":can_accept, "can_reject":can_reject,
                    "diff":"-gain 0\n+gain -3"
                }]}),
            );
            assert_eq!(self.click("Review proposal"), None);
        }
    }

    #[test]
    fn review_accepts_only_the_displayed_proposal_and_reloads() {
        let mut test = Page::new();
        test.proposal(false, true, true);
        assert_eq!(test.click("-gain 0\n+gain -3"), None);
        assert_eq!(
            test.click("Accept proposal"),
            Some(json!({
                "op":"resolve_proposal","revision":test.doc.revision,"proposal_id":"p1","accept":true
            }))
        );
        test.reply("list_changes", json!({}));
        assert_eq!(test.frame(), None);
        test.reply("resolve_proposal", json!({"accepted":true}));
        assert_eq!(test.frame(), Some(json!({"op":"list_proposals"})));
    }

    #[test]
    fn outdated_or_unauthorized_proposals_can_only_be_rejected() {
        for (stale, can_accept) in [(true, true), (false, false)] {
            let mut test = Page::new();
            test.proposal(stale, can_accept, true);
            assert_eq!(test.click("Accept proposal"), None);
            assert_eq!(
                test.click("Reject proposal"),
                Some(json!({
                    "op":"resolve_proposal","revision":test.doc.revision,"proposal_id":"p1","accept":false
                }))
            );
        }
    }

    #[test]
    fn managed_review_requires_independent_grants_and_refreshes_after_access_changes() {
        let mut test = Page::new();
        test.proposal(false, false, false);
        assert_eq!(test.click("Accept proposal"), None);
        assert_eq!(test.click("Reject proposal"), None);
        test.reply("set_participant", json!({}));
        assert!(test.page.reviewing.is_none());
        assert_eq!(test.frame(), Some(json!({"op":"list_proposals"})));
        test.proposal(false, true, false);
        assert_eq!(test.click("Reject proposal"), None);
        assert_eq!(test.click("Accept proposal").unwrap()["accept"], true);
    }

    #[test]
    fn review_rejects_private_fields_in_nested_edits() {
        assert!(contains_credential(
            &json!([{"edits":[{"arguments":{"credential":"private"}}]}])
        ));
        assert!(!contains_credential(
            &json!([{"edits":[{"op":"set_track"}]}])
        ));
    }

    #[test]
    fn selective_undo_shows_object_addresses_and_the_reason_without_a_blocking_transaction() {
        let mut test = Page::new();
        assert_eq!(
            test.click("Selective undo"),
            Some(json!({"op":"list_changes"}))
        );
        let reason = "Both insertion anchors are missing.";
        test.reply(
            "list_changes",
            json!({"revision":test.doc.revision,"changes":[{
                "actor":"agent-2","transaction_id":"tx3","revision":1,"dependencies":[],
                "parameters":[],"objects":["note:riff:first"],"blocked_by":[],
                "blocked_reason":reason,"can_undo":false
            }]}),
        );
        assert_eq!(test.click("Changed objects · note:riff:first"), None);
        assert_eq!(test.click(reason), None);
        assert_eq!(test.click("Undo this change"), None);
    }

    #[test]
    fn changes_respect_dependencies_and_send_both_identifiers() {
        let mut test = Page::new();
        assert_eq!(
            test.click("Selective undo"),
            Some(json!({"op":"list_changes"}))
        );
        let mut result = json!({"revision":test.doc.revision,"changes":[{
            "actor":"agent-2","transaction_id":"tx3","revision":1,"dependencies":["tx1"],
            "parameters":["keys.pan"],"blocked_by":["tx4"],"can_undo":false
        }]});
        test.reply("list_changes", result.clone());
        assert_eq!(test.click("Undo this change"), None);
        assert_eq!(test.click("Refresh"), Some(json!({"op":"list_changes"})));
        result["changes"][0]["blocked_by"] = json!([]);
        test.reply("list_changes", result.clone());
        assert_eq!(test.click("Undo this change"), None);
        assert_eq!(test.click("Refresh"), Some(json!({"op":"list_changes"})));
        result["changes"][0]["can_undo"] = json!(true);
        test.reply("list_changes", result);
        assert_eq!(
            test.click("Undo this change"),
            Some(json!({
                "op":"undo_change","revision":test.doc.revision,"actor":"agent-2","transaction_id":"tx3"
            }))
        );
    }

    #[test]
    fn mode_obeys_sleep_blockers_and_reports_failed_reservations() {
        let mut test = Page::new();
        assert_eq!(
            test.click("Session mode"),
            Some(json!({"op":"realtime_status"}))
        );
        test.reply(
            "realtime_status",
            json!({
                "mode":"foreground","owns_devices":true,"active":true,"recording":true,
                "can_sleep":false,"sleep_blocked_by":"Recording active."
            }),
        );
        assert_eq!(test.click("Sleep mode"), None);
        assert_eq!(test.click("Foreground mode"), None);
        assert_eq!(
            test.click("Real-time mode"),
            Some(json!({"op":"set_realtime_mode","mode":"realtime"}))
        );
        test.page.response(
            "set_realtime_mode",
            &json!({"ok":false,"code":"busy","error":"Busy."}),
        );
        assert_eq!(test.click("Busy."), None);
        assert_eq!(test.click("Refresh"), Some(json!({"op":"realtime_status"})));
        test.reply(
            "realtime_status",
            json!({
                "mode":"background","owns_devices":false,"active":false,"recording":false,
                "can_sleep":true,"sleep_blocked_by":null
            }),
        );
        assert_eq!(
            test.click("Sleep mode"),
            Some(json!({"op":"set_realtime_mode","mode":"sleeping"}))
        );
    }

    #[test]
    fn session_and_revision_changes_discard_review_state() {
        let mut test = Page::new();
        test.proposal(false, true, true);
        test.page.sync(Some("first"));
        assert_eq!(test.frame(), None);
        test.page.sync(Some("second"));
        assert_eq!(test.frame(), Some(json!({"op":"list_proposals"})));
        assert!(test.page.reviewing.is_none());
        test.reply(
            "list_proposals",
            json!({"revision":test.doc.revision + 1,"proposals":[]}),
        );
        assert!(matches!(test.page.view, View::Failed(_)));
        test.doc.revision += 1;
        assert_eq!(test.frame(), Some(json!({"op":"list_proposals"})));
    }
}
