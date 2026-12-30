//! Desktop review uses the same revision-checked operations as the command palette.
use crate::tr;
use egui::{Button, ScrollArea, Ui};
use serde::Deserialize;
use serde_json::{Value, json};
use velto_protocol::Document;

mod draft;
use draft::Draft;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Proposals,
    Draft,
    Changes,
    Mode,
}

impl Tab {
    fn query(self) -> &'static str {
        match self {
            Self::Proposals => "list_proposals",
            Self::Draft => "draft_status",
            Self::Changes => "list_changes",
            Self::Mode => "realtime_status",
        }
    }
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
    diff: String,
    edits: Vec<Value>,
    count: usize,
    changed: bool,
    preview: bool,
    stale: bool,
    can_accept: Option<bool>,
    can_reject: Option<bool>,
}

impl Proposal {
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
    Pending(String),
    Failed(String),
    Proposals(Vec<Proposal>),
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
}

impl Collaboration {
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

    pub(crate) fn response(&mut self, op: &str, reply: &Value) {
        // Access and package state can change without advancing the caller's revision.
        let invalidates = match op {
            "set_participant" => self.session_id.is_some(),
            "save_package" | "keep_draft" | "discard_draft" | "submit_draft"
            | "resolve_proposal" => {
                matches!(self.tab, Tab::Draft | Tab::Proposals)
            }
            _ => false,
        };
        if invalidates && reply["ok"] == true {
            self.invalidate();
            return;
        }
        if !matches!(&self.view, View::Pending(expected) if expected == op) {
            return;
        }
        if reply["ok"] != true {
            self.view = View::Failed(
                reply["error"]
                    .as_str()
                    .unwrap_or("Collaboration request failed.")
                    .into(),
            );
            return;
        }
        let result = &reply["result"];
        self.view = match op {
            "draft_status" | "list_proposals" | "list_changes"
                if result["revision"] != self.revision =>
            {
                self.draft = None;
                Some(View::Failed(
                    "Project revision changed. Refresh to review the latest changes.".into(),
                ))
            }
            "draft_status" => {
                self.draft = Draft::deserialize(result)
                    .ok()
                    .filter(|draft| !draft.actor_id.is_empty());
                self.draft.as_ref().map(|_| View::Empty)
            }
            "list_proposals" if contains_credential(&result["proposals"]) => None,
            "list_proposals" => Vec::deserialize(&result["proposals"])
                .ok()
                .map(View::Proposals),
            "list_changes" => Vec::deserialize(&result["changes"]).ok().map(View::Changes),
            "realtime_status" | "set_realtime_mode" => {
                Realtime::deserialize(result).ok().map(View::Mode)
            }
            _ => Some(View::Empty),
        }
        .unwrap_or_else(|| View::Failed("Invalid collaboration response.".into()));
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, doc: &Document, zh: bool) -> Option<Value> {
        let t = |s: &str| tr(zh, s);
        let previous = self.tab;
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (Tab::Proposals, "Proposals"),
                (Tab::Draft, "My draft"),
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
        let request = match &self.view {
            // Load the caller's identity before matching pending submissions.
            View::Empty if self.draft.is_some() => Some(json!({"op":"list_proposals"})),
            View::Empty => Some(json!({"op":self.tab.query()})),
            View::Pending(_) => {
                ui.weak(t("Waiting for a response…"));
                None
            }
            View::Failed(message) => {
                ui.colored_label(ui.visuals().error_fg_color, t(message));
                self.draft.as_mut()?.show(ui, doc, zh, None)
            }
            View::Proposals(rows) => match &mut self.draft {
                Some(draft) => draft.show(ui, doc, zh, Some(rows)),
                None => proposals(
                    ui,
                    doc,
                    zh,
                    rows,
                    &mut self.reviewing,
                    self.session_id.is_some(),
                ),
            },
            View::Changes(rows) => changes(ui, doc, zh, rows),
            View::Mode(status) => status.show(ui, zh),
        }?;
        self.reviewing = None;
        if request["op"] != "list_proposals" {
            self.draft = None;
        }
        self.view = View::Pending(request["op"].as_str()?.to_owned());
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
                        request = Some(json!({"op":"resolve_proposal","revision":doc.revision,
                            "proposal_id":row.proposal_id,"accept":accept}));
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

    struct Page {
        ctx: Context,
        doc: Document,
        page: Collaboration,
    }

    impl Page {
        fn new() -> Self {
            let mut test = Self {
                ctx: Context::default(),
                doc: crate::arrangement::tests::document().0,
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
                request = request
                    .take()
                    .or_else(|| self.page.show(ui, &self.doc, false));
            });
            output.textures_delta.clear();
            request
        }

        fn click(&mut self, label: &str) -> Option<Value> {
            let mut request = None;
            click_input(&self.ctx, label, |ui| {
                if let Some(cmd) = self.page.show(ui, &self.doc, false) {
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
