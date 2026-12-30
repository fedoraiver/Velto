use super::*;
use egui::{Event, RawInput, Shape};

impl Page {
    pub(super) fn draft_info(&self, dirty: bool, can_submit: bool) -> Value {
        json!({
            "revision": self.doc.revision, "actor_id":"actor-a", "dirty":dirty,
            "base_revision":11, "shared_revision":11, "can_submit":can_submit,
            "workspace":"independent","behind":false,"can_save":false,
            "can_tag":false,"can_restore":false
        })
    }

    fn draft_status(&mut self, dirty: bool, can_submit: bool) {
        self.reply("draft_status", self.draft_info(dirty, can_submit));
        assert_eq!(self.frame(), Some(json!({"op":"list_proposals"})));
    }

    fn open_draft(&mut self) {
        assert_eq!(self.click("My draft"), Some(json!({"op":"draft_status"})));
        self.draft_status(true, true);
        self.inbox(json!([]));
    }

    fn inbox(&mut self, rows: Value) {
        self.reply(
            "list_proposals",
            json!({"revision":self.doc.revision,"proposals":rows}),
        );
    }

    fn draft_row(&self) -> Value {
        json!({
            "kind":"draft", "proposal_id":"p1", "actor":"actor-a", "title":"Balance keys",
            "project_id":self.doc.project.as_ref().unwrap().id,
            "revision":self.doc.revision, "shared_revision":11, "edits":[], "count":0,
            "changed":true, "preview":true, "stale":false, "can_accept":true,
            "can_reject":true, "diff":"-gain 0\n+gain -3"
        })
    }

    pub(super) fn labels(&mut self, events: Vec<Event>) -> Vec<String> {
        let mut output = self.ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                assert_eq!(self.page.show(ui, &self.doc, false), None);
            },
        );
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|shape| match shape.shape {
                Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn newest_proposal_version_is_required_for_review_update_and_withdrawal() {
    let mut test = Page::new();
    let mut row = test.draft_row();
    row["version"] = json!(2);
    row["versions"] = json!([
        {"version":1,"title":"Earlier","shared_revision":10,"diff":"-old\n+first"},
        {"version":2,"title":"Balance keys","shared_revision":11,"diff":row["diff"]}
    ]);
    test.inbox(json!([row]));
    assert_eq!(test.click("Previous version 1 · Earlier · r10"), None);
    assert_eq!(test.click("-old\n+first"), None);
    assert_eq!(test.click("Review proposal"), None);
    assert_eq!(
        test.click("Reject proposal"),
        Some(json!({"op":"resolve_proposal","proposal_id":"p1",
            "revision":test.doc.revision,"version":2,"accept":false}))
    );
    test.reply("resolve_proposal", json!({}));
    assert_eq!(test.frame(), Some(json!({"op":"list_proposals"})));
    assert_eq!(test.click("My draft"), Some(json!({"op":"draft_status"})));
    test.draft_status(true, true);
    test.inbox(json!([row]));
    assert_eq!(test.click("Update proposal…"), None);
    assert_eq!(
        test.click("Confirm update"),
        Some(json!({"op":"update_draft_proposal","proposal_id":"p1",
            "revision":test.doc.revision,"version":2,"title":"Balance keys"}))
    );
    test.reply("update_draft_proposal", json!({"version":3}));
    assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
    test.draft_status(false, false);
    row["version"] = json!(3);
    row["stale"] = json!(true);
    test.inbox(json!([row]));
    assert_eq!(test.click("Withdraw proposal…"), None);
    assert_eq!(test.click("Cancel"), None);
    assert_eq!(test.click("Withdraw proposal…"), None);
    assert_eq!(
        test.click("Confirm withdrawal"),
        Some(json!({"op":"withdraw_draft_proposal","proposal_id":"p1",
            "revision":test.doc.revision,"version":3}))
    );
    test.reply(
        "withdraw_draft_proposal",
        json!({"withdrawn":true,"changed":false}),
    );
    assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
}

#[test]
fn shared_workspace_hides_personal_discard_and_sync_preserves_the_preview_revision() {
    let mut test = Page::new();
    assert_eq!(test.click("My draft"), Some(json!({"op":"draft_status"})));
    let mut status = test.draft_info(true, false);
    status["workspace"] = json!("shared");
    status["shared_revision"] = json!(12);
    status["behind"] = json!(true);
    test.reply("draft_status", status);
    assert_eq!(test.frame(), Some(json!({"op":"list_proposals"})));
    test.inbox(json!([]));
    let labels = test.labels(vec![]);
    assert!(labels.iter().any(|s| s == "Shared workspace"));
    assert!(!labels.iter().any(|s| s == "Discard my draft…"));
    assert_eq!(
        test.click("Preview sync"),
        Some(json!({"op":"sync_workspace","revision":test.doc.revision,"preview":true}))
    );
    test.reply(
        "sync_workspace",
        json!({"revision":test.doc.revision,
        "diff":"-saved\n+latest","changed":true}),
    );
    assert_eq!(test.click("-saved\n+latest"), None);
    assert_eq!(
        test.click("Sync workspace"),
        Some(json!({"op":"sync_workspace","revision":test.doc.revision,"preview":false}))
    );
    test.reply(
        "sync_workspace",
        json!({"revision":test.doc.revision+1,"changed":true}),
    );
    assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
}

#[test]
fn keep_and_discard_only_the_displayed_draft_after_confirmation() {
    let mut test = Page::new();
    test.open_draft();
    assert_eq!(test.click("Shared revision · r11"), None);
    assert_eq!(
        test.click("Keep my draft"),
        Some(json!({"op":"keep_draft","revision":test.doc.revision}))
    );
    assert_eq!(test.frame(), None);
    test.reply("keep_draft", json!({}));
    assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
    test.draft_status(true, false);
    test.inbox(json!([]));
    assert!(!test.labels(vec![]).iter().any(|s| s == "Submit for review"));
    assert_eq!(test.click("Discard my draft…"), None);
    assert_eq!(test.click("Cancel"), None);
    assert_eq!(test.click("Discard my draft…"), None);
    test.doc.revision += 1;
    assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
    test.draft_status(true, false);
    test.inbox(json!([]));
    assert_eq!(test.click("Discard my draft…"), None);
    assert_eq!(
        test.click("Confirm discard"),
        Some(json!({"op":"discard_draft","revision":test.doc.revision}))
    );
    test.reply("discard_draft", json!({}));
    assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
}

#[test]
fn submit_uses_the_caller_revision_and_lists_only_their_pending_drafts() {
    let mut test = Page::new();
    test.open_draft();
    assert_eq!(test.click("Submit for review"), None);
    assert_eq!(test.click("Summarize your changes"), None);
    test.labels(vec![Event::Text("  Balance keys  ".into())]);
    assert_eq!(
        test.click("Submit for review"),
        Some(json!({
            "op":"submit_draft","revision":test.doc.revision,"title":"Balance keys"
        }))
    );
    test.reply("submit_draft", json!({"proposal_id":"p1"}));
    assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
    test.draft_status(false, false);
    let mut own = test.draft_row();
    own["can_accept"] = json!(false);
    own["can_reject"] = json!(false);
    let mut other = own.clone();
    other["actor"] = json!("actor-b");
    other["title"] = json!("Other draft");
    other["proposal_id"] = json!("p2");
    let mut transaction = own.clone();
    transaction["kind"] = json!("transaction");
    transaction["title"] = json!("Other transaction");
    transaction["proposal_id"] = json!("p3");
    transaction["edits"] = json!([{"op":"set_track","track":"keys","gain":-3}]);
    transaction["count"] = json!(1);
    test.inbox(json!([own, other, transaction]));
    let labels = test.labels(vec![]);
    assert!(labels.iter().any(|s| s == "Balance keys"));
    assert!(labels.iter().any(|s| s == "No uncommitted changes."));
    for hidden in [
        "Other draft",
        "Other transaction",
        "Discard my draft…",
        "Accept proposal",
    ] {
        assert!(!labels.iter().any(|s| s == hidden));
    }
}

#[test]
fn package_save_or_access_change_invalidates_confirmation_without_a_new_revision() {
    for op in ["save_package", "set_participant"] {
        let mut test = Page::new();
        test.open_draft();
        assert_eq!(test.click("Discard my draft…"), None);
        test.reply(op, json!({}));
        assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
        test.draft_status(true, false);
        test.inbox(json!([]));
        assert!(!test.labels(vec![]).iter().any(|s| s == "Confirm discard"));
        assert_eq!(test.click("Discard my draft…"), None);
        test.page.sync(Some("second"));
        assert!(test.page.draft.is_none());
        assert_eq!(test.frame(), Some(json!({"op":"list_proposals"})));
    }
}

#[test]
fn failed_inbox_keeps_draft_controls_but_changed_revisions_clear_them() {
    let mut test = Page::new();
    assert_eq!(test.click("My draft"), Some(json!({"op":"draft_status"})));
    test.draft_status(true, false);
    test.page.response(
        "list_proposals",
        &json!({"ok":false,"error":"Unavailable."}),
    );
    assert_eq!(test.click("Unavailable."), None);
    assert_eq!(test.click("Discard my draft…"), None);
    assert_eq!(test.click("Refresh"), Some(json!({"op":"draft_status"})));
    test.draft_status(true, false);
    test.reply(
        "list_proposals",
        json!({"revision":test.doc.revision + 1,"proposals":[]}),
    );
    assert!(test.page.draft.is_none());
    assert!(matches!(test.page.view, View::Failed(_)));
}

#[test]
fn review_shows_the_shared_revision_and_accepts_a_draft_without_edit_commands() {
    let mut test = Page::new();
    test.inbox(json!([test.draft_row()]));
    assert_eq!(test.click("Shared revision · r11"), None);
    assert_eq!(test.click("Review proposal"), None);
    assert_eq!(test.click("-gain 0\n+gain -3"), None);
    assert_eq!(
        test.click("Accept proposal"),
        Some(json!({
            "op":"resolve_proposal","revision":test.doc.revision,"proposal_id":"p1","accept":true
        }))
    );
}

#[test]
fn review_rejects_stale_or_incomplete_drafts_and_empty_transactions() {
    for (field, value) in [
        ("stale", json!(true)),
        ("can_accept", json!(false)),
        ("shared_revision", Value::Null),
        ("diff", json!("")),
        ("kind", json!("transaction")),
    ] {
        let mut test = Page::new();
        let mut row = test.draft_row();
        row[field] = value;
        test.inbox(json!([row]));
        assert_eq!(test.click("Review proposal"), None);
        assert_eq!(test.click("Accept proposal"), None);
        assert_eq!(
            test.click("Reject proposal"),
            Some(json!({
                "op":"resolve_proposal","revision":test.doc.revision,"proposal_id":"p1","accept":false
            }))
        );
    }
}
