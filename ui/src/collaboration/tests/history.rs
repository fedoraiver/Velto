use super::*;
use egui::Event;

impl Page {
    fn open_history(&mut self, applied: bool) {
        assert_eq!(
            self.click("Workspace history"),
            Some(json!({"op":"draft_status"}))
        );
        let mut status = self.draft_info(true, false);
        status["workspace"] = json!("shared");
        self.reply("draft_status", status);
        assert_eq!(self.frame(), Some(json!({"op":"list_transactions"})));
        self.reply(
            "list_transactions",
            json!({
                "revision":self.doc.revision,
                "transactions":[{"id":42,"actor_id":"actor-b","name":"Edit keys","applied":applied}]
            }),
        );
    }

    fn snapshots(&mut self, status: Value) {
        assert_eq!(
            self.click("Git snapshots"),
            Some(json!({"op":"draft_status"}))
        );
        self.reply("draft_status", status);
        assert_eq!(self.frame(), Some(json!({"op":"list_commits"})));
        self.reply(
            "list_commits",
            json!({"commits":[{
                "id":"git-id","author":"A","committer":"B","message":"Changes","tags":["take-1"]
            }]}),
        );
    }
}

#[test]
fn history_targets_the_available_workspace_step_across_actors() {
    for (applied, op, button) in [(true, "undo", "Undo latest"), (false, "redo", "Redo next")] {
        let mut test = Page::new();
        test.open_history(applied);
        assert_eq!(test.click("#42 · Edit keys"), None);
        assert!(!test.labels(vec![]).iter().any(|s| s == button));
        if applied {
            test.status.undo_id = Some(42);
        } else {
            test.status.redo_id = Some(42);
            assert_eq!(test.click("Preview revert"), None);
        }
        assert_eq!(test.click(button), None);
        test.status.can_undo = applied;
        test.status.can_redo = !applied;
        assert_eq!(
            test.click(button),
            Some(json!({
                "op":op,"transaction_id":42,"revision":test.doc.revision
            }))
        );
        test.reply(op, json!({}));
        assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
    }
}

#[test]
fn transaction_conflicts_require_explicit_choices_and_a_resolved_preview() {
    let mut test = Page::new();
    test.open_history(true);
    let mut command = json!({"op":"revert_transaction","revision":test.doc.revision,
        "transaction_id":42,"preview":true});
    assert_eq!(test.click("Preview revert"), Some(command.clone()));
    test.reply(
        "revert_transaction",
        json!({"revision":test.doc.revision,
        "diff":"","changed":false,"conflicts":[
            {"id":"track:a:gain","current":"gain 5","original":"gain 2"}
        ]}),
    );
    assert_eq!(test.click("Preview resolutions"), None);
    assert_eq!(test.click("Use original"), None);
    command["resolutions"] = json!({"track:a:gain":"original"});
    assert_eq!(test.click("Preview resolutions"), Some(command.clone()));
    test.page.response(
        "revert_transaction",
        &json!({"ok":false,"code":"invalid","error":"Invalid replacement."}),
    );
    assert_eq!(test.click("Invalid replacement."), None);
    assert_eq!(test.click("Preview resolutions"), Some(command.clone()));
    test.reply(
        "revert_transaction",
        json!({"revision":test.doc.revision,
        "diff":"-gain 5\n+gain 2","changed":true,"conflicts":[]}),
    );
    assert_eq!(test.click("-gain 5\n+gain 2"), None);
    command["preview"] = json!(false);
    assert_eq!(test.click("Apply revert"), Some(command));
    test.reply(
        "revert_transaction",
        json!({"revision":test.doc.revision+1,"changed":true}),
    );
    assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
}

#[test]
fn snapshot_grants_are_independent_and_observed_changes_revoke_confirmation() {
    let mut test = Page::new();
    let mut status = test.draft_info(true, false);
    status["can_tag"] = json!(true);
    test.page.observe_draft(&status);
    test.snapshots(status.clone());
    let labels = test.labels(vec![]);
    for denied in ["Save snapshot", "Preview restore"] {
        assert!(!labels.iter().any(|s| s == denied));
    }
    assert_eq!(test.click("Delete tag…"), None);
    test.page.observe_draft(&status);
    assert_eq!(test.frame(), None);
    status["can_tag"] = json!(false);
    test.page.observe_draft(&status);
    assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
    test.reply("draft_status", status);
    assert_eq!(test.frame(), Some(json!({"op":"list_commits"})));
    test.reply("list_commits", json!({"commits":[]}));
    assert!(
        !test
            .labels(vec![])
            .iter()
            .any(|s| s == "Confirm tag deletion")
    );
}

#[test]
fn snapshot_save_and_tag_controls_use_distinct_public_commands() {
    for action in ["save", "create", "delete"] {
        let mut test = Page::new();
        let mut status = test.draft_info(true, false);
        status["can_save"] = json!(action == "save");
        status["can_tag"] = json!(action != "save");
        test.snapshots(status);
        match action {
            "save" => {
                assert_eq!(test.click("Snapshot message (optional)"), None);
                test.labels(vec![Event::Text("  Mix  ".into())]);
                assert_eq!(
                    test.click("Save snapshot"),
                    Some(json!({
                        "op":"save_package","revision":test.doc.revision,"message":"Mix"
                    }))
                );
            }
            "create" => {
                assert_eq!(test.click("Add tag…"), None);
                assert_eq!(test.click("Tag name"), None);
                test.labels(vec![Event::Text("take-2".into())]);
                assert_eq!(
                    test.click("Create tag"),
                    Some(json!({
                        "op":"set_snapshot_tag","name":"take-2","commit":"git-id"
                    }))
                );
            }
            _ => {
                assert_eq!(test.click("Delete tag…"), None);
                assert_eq!(
                    test.click("Confirm tag deletion"),
                    Some(json!({
                        "op":"set_snapshot_tag","name":"take-1","commit":null
                    }))
                );
            }
        }
    }
}

#[test]
fn snapshot_revert_and_restore_apply_only_the_selected_preview() {
    for (op, preview, apply) in [
        ("revert_commit", "Preview revert", "Apply revert"),
        ("restore_snapshot", "Preview restore", "Restore snapshot"),
    ] {
        let mut test = Page::new();
        let mut status = test.draft_info(true, false);
        status["can_restore"] = json!(op == "restore_snapshot");
        test.snapshots(status);
        let mut command = json!({"op":op,"revision":test.doc.revision,
            "commit":"git-id","preview":true});
        assert_eq!(test.click(preview), Some(command.clone()));
        let mut result = json!({"revision":test.doc.revision,"diff":"-old\n+new","changed":true});
        if op == "revert_commit" {
            result["conflicts"] = json!([]);
        }
        test.reply(op, result);
        assert_eq!(test.click("-old\n+new"), None);
        command["preview"] = json!(false);
        assert_eq!(test.click(apply), Some(command));
    }
}

#[test]
fn stale_or_malformed_preview_cannot_apply_and_access_changes_cancel_review() {
    for invalid in ["stale", "incomplete", "access", "document"] {
        let mut test = Page::new();
        test.open_history(true);
        assert!(test.click("Preview revert").is_some());
        let mut reply = json!({"revision":test.doc.revision,
            "diff":"-mix\n+original","changed":true,"conflicts":[]});
        if invalid == "stale" {
            reply["revision"] = json!(test.doc.revision + 1);
        } else if invalid == "incomplete" {
            reply["conflicts"] = Value::Null;
        }
        test.reply("revert_transaction", reply);
        match invalid {
            "access" => test.reply("set_participant", json!({})),
            "document" => test.doc.revision += 1,
            _ => {
                assert!(matches!(test.page.view, View::Failed(_)));
                continue;
            }
        }
        assert_eq!(test.frame(), Some(json!({"op":"draft_status"})));
    }
}

#[test]
fn a_tag_outside_the_main_history_window_can_still_be_restored() {
    let mut test = Page::new();
    let mut status = test.draft_info(false, false);
    status["can_restore"] = json!(true);
    assert_eq!(
        test.click("Git snapshots"),
        Some(json!({"op":"draft_status"}))
    );
    test.reply("draft_status", status);
    assert_eq!(test.frame(), Some(json!({"op":"list_commits"})));
    test.reply(
        "list_commits",
        json!({"commits":[],"tags":[{"name":"saved-take","id":"older"}]}),
    );
    let labels = test.labels(vec![]);
    assert!(labels.iter().any(|v| v == "saved-take"));
    assert_eq!(
        test.click("Preview restore"),
        Some(
            json!({"op":"restore_snapshot","revision":test.doc.revision,"commit":"older","preview":true})
        )
    );
}
