//! Managed workspaces through the same simulated sockets as the draft tests.
use super::*;

fn default_workspaces() -> (Package, Session) {
    let (mut pkg, mut s) = managed_package();
    grant(&mut s, &pkg.editor, "editor", &[]);
    // The first login creates a Viewer. Bind again with the granted role and
    // omit workspace entirely so the server chooses the default.
    for (connection, name, actor) in [
        (OWNER, "Producer", &mut pkg.owner),
        (EDITOR, "Arranger", &mut pkg.editor),
    ] {
        s.disconnect(connection);
        let mut binding = bind_in(&mut s, connection, name, Some(actor), None);
        binding["credential"] = actor["credential"].take();
        *actor = binding;
    }
    (pkg, s)
}

fn status(s: &mut Session, connection: u64) -> Value {
    ok(s, connection, json!({"op":"draft_status"}))
}

#[test]
fn default_shared_history_undoes_and_redoes_named_edits_across_actors() {
    let (pkg, mut s) = default_workspaces();
    let disk = fs::read(&pkg.path).unwrap();
    gain(&mut s, OWNER, "keys", -3);
    let first = view(&mut s, EDITOR, true);
    assert_mix(&first, -3., -9.);
    let owner_step = first["status"]["undo_id"].as_u64().unwrap();
    for connection in [OWNER, EDITOR] {
        let draft = status(&mut s, connection);
        assert_eq!(draft["workspace"], "shared");
        assert_eq!(draft["revision"], first["revision"]);
        assert_eq!(draft["dirty"], true);
        assert_eq!(draft["behind"], false);
        assert_eq!(draft["base_revision"], draft["shared_revision"]);
    }

    let name = "Balance the duet";
    ok(
        &mut s,
        EDITOR,
        json!({"op":"transaction","revision":first["revision"],"name":name,"edits":[
            {"op":"set_track","track":"keys","gain":-2},
            {"op":"set_track","track":"bass","gain":-4}
        ]}),
    );
    let second = view(&mut s, OWNER, true);
    assert_mix(&second, -2., -4.);
    let batch_step = second["status"]["undo_id"].as_u64().unwrap();
    assert_ne!(owner_step, batch_step);
    assert_eq!(history_step(&mut s, OWNER, "undo"), batch_step);
    let undone = view(&mut s, EDITOR, true);
    assert_eq!(undone["document"]["source"], first["document"]["source"]);
    let list = ok(&mut s, EDITOR, json!({"op":"list_transactions"}));
    assert_eq!(list["revision"], undone["revision"]);
    let rows = list["transactions"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let owner = rows.iter().find(|row| row["id"] == owner_step).unwrap();
    assert_eq!(owner["actor_id"], pkg.owner["actor_id"]);
    assert_eq!(owner["applied"], true);
    let batch = rows.iter().find(|row| row["id"] == batch_step).unwrap();
    assert_eq!(batch["name"], name);
    assert_eq!(batch["actor_id"], pkg.editor["actor_id"]);
    assert_eq!(batch["applied"], false);

    assert_eq!(history_step(&mut s, EDITOR, "undo"), owner_step);
    assert_mix(&view(&mut s, OWNER, false), -8., -9.);
    assert_eq!(history_step(&mut s, EDITOR, "redo"), owner_step);
    assert_mix(&view(&mut s, OWNER, true), -3., -9.);
    assert_eq!(history_step(&mut s, OWNER, "redo"), batch_step);
    let restored = view(&mut s, EDITOR, true);
    assert_eq!(restored["document"]["source"], second["document"]["source"]);
    assert!(restored["status"]["redo_id"].is_null());
    assert_mix(&shared(&mut s, EDITOR), -8., -9.);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
}

#[track_caller]
fn reject_targets(s: &mut Session, connection: u64, op: &str, stale: u64) {
    let before = ok(s, connection, json!({"op":"get"}));
    let target = before["status"][format!("{op}_id")].as_u64().unwrap();
    assert_ne!(stale, target);
    // Keep the revision current so a revision mismatch cannot mask a bad ID.
    for body in [
        json!({"op":op,"revision":before["revision"]}),
        json!({"op":op,"revision":before["revision"],"transaction_id":stale}),
    ] {
        let rejected = request(s, connection, body);
        assert_eq!(rejected["ok"], false, "{rejected}");
        let after = ok(s, connection, json!({"op":"get"}));
        assert_eq!(after["revision"], before["revision"]);
        assert_eq!(after["document"], before["document"]);
        for key in ["undo_id", "redo_id"] {
            assert_eq!(after["status"][key], before["status"][key]);
        }
    }
}

#[test]
fn managed_undo_and_redo_reject_missing_and_stale_transaction_ids() {
    let (_pkg, mut s) = default_workspaces();
    gain(&mut s, OWNER, "keys", -3);
    let first = view(&mut s, OWNER, true)["status"]["undo_id"]
        .as_u64()
        .unwrap();
    gain(&mut s, EDITOR, "bass", -4);
    reject_targets(&mut s, OWNER, "undo", first);
    let second = history_step(&mut s, OWNER, "undo");
    assert_eq!(history_step(&mut s, EDITOR, "undo"), first);
    reject_targets(&mut s, EDITOR, "redo", second);
    assert_eq!(history_step(&mut s, EDITOR, "redo"), first);
    assert_mix(&view(&mut s, OWNER, true), -3., -9.);
}

#[test]
fn editor_save_requires_a_grant_and_preserves_the_shared_history_and_clean_state() {
    let (pkg, mut s) = default_workspaces();
    let disk = fs::read(&pkg.path).unwrap();
    gain(&mut s, OWNER, "keys", -3);
    gain(&mut s, EDITOR, "bass", -4);
    let edited = view(&mut s, OWNER, true);
    let id = edited["status"]["undo_id"].as_u64().unwrap();
    assert_eq!(status(&mut s, OWNER)["can_save"], true);
    assert_eq!(status(&mut s, EDITOR)["can_save"], false);
    let publish = json!({
        "op":"save_package","revision":edited["revision"],"message":"Keep the balance"
    });
    fails(&mut s, EDITOR, publish.clone(), "denied");
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
    assert_mix(&shared(&mut s, OWNER), -8., -9.);
    assert_mix(&view(&mut s, EDITOR, true), -3., -4.);

    grant_editor_save(&mut s, &pkg.editor, &[]);
    assert_eq!(status(&mut s, EDITOR)["can_save"], true);
    assert_eq!(ok(&mut s, EDITOR, publish)["saved"], true);
    let saved = view(&mut s, OWNER, false);
    assert_eq!(saved["document"]["source"], edited["document"]["source"]);
    assert_published(&pkg.path, &saved);
    let disk = fs::read(&pkg.path).unwrap();
    assert_eq!(history_step(&mut s, OWNER, "undo"), id);
    assert_mix(&view(&mut s, EDITOR, true), -3., -9.);
    assert_mix(&shared(&mut s, EDITOR), -3., -4.);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);

    grant(&mut s, &pkg.editor, "editor", &[]);
    assert_eq!(status(&mut s, EDITOR)["can_save"], false);
    fails(
        &mut s,
        EDITOR,
        json!({"op":"save_package","revision":null}),
        "denied",
    );
    assert_eq!(history_step(&mut s, EDITOR, "redo"), id);
    for connection in [OWNER, EDITOR] {
        assert_eq!(status(&mut s, connection)["dirty"], false);
        assert_mix(&view(&mut s, connection, false), -3., -4.);
    }
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);

    // Saving at an earlier point must retain the pending redo as well.
    assert_eq!(history_step(&mut s, OWNER, "undo"), id);
    assert_mix(&save(&mut s, OWNER), -3., -9.);
    assert_eq!(history_step(&mut s, EDITOR, "redo"), id);
    assert_mix(&view(&mut s, OWNER, true), -3., -4.);
    assert_eq!(history_step(&mut s, OWNER, "undo"), id);
    assert_mix(&view(&mut s, EDITOR, false), -3., -9.);
}

#[test]
fn independent_sync_previews_and_merges_only_saved_edits_for_one_connection() {
    let (pkg, mut s) = default_workspaces();
    bind(&mut s, SECOND, "Independent", Some(&pkg.editor));
    bind_in(&mut s, GUEST, "Shared", Some(&pkg.editor), Some("shared"));
    gain(&mut s, SECOND, "keys", -2);
    let base = status(&mut s, SECOND);
    assert_eq!(base["workspace"], "independent");
    assert_eq!(base["behind"], false);
    assert_mix(&view(&mut s, EDITOR, false), -8., -9.);
    gain(&mut s, OWNER, "bass", -4);
    assert_mix(&view(&mut s, GUEST, true), -8., -4.);
    assert_mix(&save(&mut s, OWNER), -8., -4.);
    let disk = fs::read(&pkg.path).unwrap();
    // This later edit would conflict with the independent one if sync used
    // the live shared workspace instead of the last save.
    gain(&mut s, EDITOR, "keys", -5);
    let pending = status(&mut s, SECOND);
    assert_eq!(pending["behind"], true);
    assert_eq!(pending["base_revision"], base["base_revision"]);
    assert_eq!(
        pending["shared_revision"],
        shared(&mut s, OWNER)["revision"]
    );
    assert_ne!(pending["shared_revision"], pending["base_revision"]);
    let mut sync = json!({"op":"sync_workspace","revision":pending["revision"],"preview":true});
    let preview = ok(&mut s, SECOND, sync.clone());
    assert_eq!(preview["revision"], pending["revision"]);
    assert!(preview["changed"].is_boolean());
    assert!(preview["diff"].as_str().unwrap().contains("gain -4"));
    assert_eq!(status(&mut s, SECOND), pending);
    assert_mix(&view(&mut s, SECOND, true), -2., -9.);

    sync["preview"] = json!(false);
    let merged = ok(&mut s, SECOND, sync);
    assert_eq!(merged["changed"], true);
    assert_eq!(merged["diff"], preview["diff"]);
    let current = status(&mut s, SECOND);
    assert_eq!(current["revision"], merged["revision"]);
    assert_ne!(current["revision"], pending["revision"]);
    assert_eq!(current["base_revision"], pending["shared_revision"]);
    assert_eq!(current["behind"], false);
    assert_eq!(current["dirty"], true);
    assert_mix(&view(&mut s, SECOND, true), -2., -4.);
    assert_mix(&view(&mut s, OWNER, true), -5., -4.);
    assert_mix(&shared(&mut s, EDITOR), -8., -4.);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
}

#[test]
fn viewer_reviewer_and_contributor_bind_outside_the_live_shared_workspace() {
    let (pkg, mut s) = default_workspaces();
    gain(&mut s, OWNER, "bass", -4);
    for role in ["viewer", "reviewer", "contributor"] {
        s.disconnect(EDITOR);
        let tracks: &[&str] = if role == "contributor" {
            &["keys"]
        } else {
            &[]
        };
        grant(&mut s, &pkg.editor, role, tracks);
        let binding = bind_in(&mut s, EDITOR, "Arranger", Some(&pkg.editor), None);
        assert_eq!(binding["role"], role);
        let draft = status(&mut s, EDITOR);
        assert_eq!(draft["workspace"], "independent");
        assert_eq!(draft["can_save"], false);
        let isolated = view(&mut s, EDITOR, false);
        assert_mix(&isolated, -8., -9.);
        assert!(isolated["status"]["undo_id"].is_null());
    }
    gain(&mut s, EDITOR, "keys", -3);
    fails(
        &mut s,
        EDITOR,
        json!({"op":"save_package","revision":null}),
        "denied",
    );
    let submitted = ok(
        &mut s,
        EDITOR,
        json!({"op":"submit_draft","revision":null,"title":"Raise the keys"}),
    );
    assert!(submitted["proposal_id"].is_string());
    assert_mix(&view(&mut s, OWNER, true), -8., -4.);
    assert_mix(&shared(&mut s, OWNER), -8., -9.);
}

#[test]
fn recovery_replays_a_complete_shared_draft_without_persisting_undo() {
    let (pkg, mut s) = default_workspaces();
    let original = fs::read(&pkg.path).unwrap();
    s.drafts.policy.persisted_steps = Some(0);
    gain(&mut s, EDITOR, "bass", -5);
    assert!(view(&mut s, OWNER, true)["status"]["can_undo"] == true);
    drop(s);
    let mut s = open(&pkg.path, "reopened");
    bind_in(&mut s, OWNER, "Producer", Some(&pkg.owner), None);
    let restored = view(&mut s, OWNER, true);
    assert_mix(&restored, -8., -5.);
    assert_eq!(restored["status"]["can_undo"], false);
    assert_eq!(restored["status"]["can_redo"], false);
    assert_eq!(fs::read(&pkg.path).unwrap(), original);
}

#[test]
fn a_saved_workspace_reopens_with_the_original_undo_target_and_actor() {
    let (pkg, mut s) = default_workspaces();
    gain(&mut s, EDITOR, "bass", -4);
    let id = view(&mut s, OWNER, true)["status"]["undo_id"]
        .as_u64()
        .unwrap();
    save(&mut s, OWNER);
    drop(s);
    let mut s = open(&pkg.path, "again");
    bind_in(&mut s, OWNER, "Producer", Some(&pkg.owner), None);
    assert_eq!(view(&mut s, OWNER, false)["status"]["undo_id"], id);
    let rows = ok(&mut s, OWNER, json!({"op":"list_transactions"}));
    assert_eq!(rows["transactions"][0]["actor_id"], pkg.editor["actor_id"]);
    assert_eq!(history_step(&mut s, OWNER, "undo"), id);
    assert_mix(&view(&mut s, OWNER, true), -8., -9.);
    assert_mix(&shared(&mut s, OWNER), -8., -4.);
}

#[test]
fn preview_conflicts_and_reverting_never_publish_or_erase_an_unrelated_change() {
    let (pkg, mut s) = default_workspaces();
    let disk = fs::read(&pkg.path).unwrap();
    gain(&mut s, OWNER, "keys", -4);
    let id = view(&mut s, OWNER, true)["status"]["undo_id"]
        .as_u64()
        .unwrap();
    gain(&mut s, EDITOR, "bass", -2);
    gain(&mut s, EDITOR, "keys", -1);
    let mut reverse =
        json!({"op":"revert_transaction","revision":null,"transaction_id":id,"preview":true});
    let preview = ok(&mut s, EDITOR, reverse.clone());
    let key = preview["conflicts"][0]["id"].as_str().unwrap().to_owned();
    reverse["preview"] = json!(false);
    fails(&mut s, EDITOR, reverse.clone(), "conflict");
    assert_mix(&view(&mut s, OWNER, true), -1., -2.);
    reverse["resolutions"] = json!({(key):"original"});
    ok(&mut s, EDITOR, reverse);
    assert_mix(&view(&mut s, OWNER, true), -8., -2.);
    history_step(&mut s, OWNER, "undo");
    assert_mix(&view(&mut s, EDITOR, true), -1., -2.);
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
}

#[test]
fn git_publication_is_attributed_and_snapshot_restore_adds_a_commit() {
    let (pkg, mut s) = default_workspaces();
    gain(&mut s, EDITOR, "bass", -3);
    let saved = ok(
        &mut s,
        OWNER,
        json!({"op":"save_package","revision":null,"message":"Bass level"}),
    );
    let id = saved["commit"].as_str().unwrap().to_owned();
    let list = ok(&mut s, OWNER, json!({"op":"list_commits"}));
    let top = &list["commits"][0];
    assert_eq!(top["id"], id);
    assert!(top["message"].as_str().unwrap().contains("Co-authored-by:"));
    assert!(
        top["author_email"]
            .as_str()
            .unwrap()
            .starts_with(pkg.owner["actor_id"].as_str().unwrap())
    );
    save(&mut s, OWNER);
    assert_eq!(
        ok(&mut s, OWNER, json!({"op":"list_commits"}))["commits"],
        list["commits"]
    );
    ok(
        &mut s,
        OWNER,
        json!({"op":"set_snapshot_tag","name":"mix","commit":id}),
    );
    gain(&mut s, OWNER, "keys", -5);
    save(&mut s, OWNER);
    let disk = fs::read(&pkg.path).unwrap();
    ok(
        &mut s,
        EDITOR,
        json!({"op":"revert_commit","revision":null,"commit":id,"preview":false}),
    );
    assert_mix(&view(&mut s, OWNER, true), -5., -9.);
    history_step(&mut s, OWNER, "undo");
    ok(
        &mut s,
        OWNER,
        json!({"op":"restore_snapshot","revision":null,"commit":"mix","preview":true}),
    );
    assert_eq!(fs::read(&pkg.path).unwrap(), disk);
    let restored = ok(
        &mut s,
        OWNER,
        json!({"op":"restore_snapshot","revision":null,"commit":"mix","preview":false}),
    );
    assert_ne!(restored["commit"], id);
    assert_mix(&shared(&mut s, EDITOR), -8., -3.);
    let latest = ok(&mut s, OWNER, json!({"op":"list_commits"}));
    assert_eq!(latest["commits"].as_array().unwrap().len(), 4);
}

#[test]
fn package_history_round_trips_without_a_local_journal_or_extracted_member() {
    let (pkg, mut s) = default_workspaces();
    let policy =
        crate::session::versions::Policy::read(Some(&json!({"history":{"storage":"package"}})));
    s.drafts.policy = policy.clone();
    gain(&mut s, EDITOR, "bass", -4);
    let step = view(&mut s, OWNER, true)["status"]["undo_id"]
        .as_u64()
        .unwrap();
    save(&mut s, OWNER);
    let raw = fs::read(&pkg.path).unwrap();
    assert!(crate::package::verified_history(&raw).unwrap().is_some());
    let temp = tempfile::tempdir().unwrap();
    crate::package::unpack_snapshot(&raw, temp.path()).unwrap();
    assert!(!temp.path().join(".velto-workspace-history").exists());
    let mut bad = raw.clone();
    let ix = bad.len() - 33;
    bad[ix] ^= 1;
    let temp = tempfile::tempdir().unwrap();
    assert!(crate::package::unpack_snapshot(&bad, temp.path()).is_err());
    save(&mut s, OWNER);
    assert_eq!(fs::read(&pkg.path).unwrap(), raw);
    let id = s.project().unwrap().id.clone();
    drop(s);
    policy.location().remove(&pkg.path, &id, "shared").unwrap();
    let mut s = open(&pkg.path, "packed");
    s.drafts.policy = policy;
    bind_in(&mut s, OWNER, "Producer", Some(&pkg.owner), None);
    assert_eq!(view(&mut s, OWNER, false)["status"]["undo_id"], step);
    assert_eq!(history_step(&mut s, OWNER, "undo"), step);
    assert_mix(&view(&mut s, OWNER, true), -8., -9.);
    assert_eq!(fs::read(&pkg.path).unwrap(), raw);
}
