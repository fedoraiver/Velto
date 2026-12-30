use super::*;
use std::{fs, path::PathBuf};
use tempfile::TempDir;

const SOURCE: &str = "velto 1\ntitle \"Review\"\ntempo 120\nmeter 4/4\nbars 4\n\
track t \"Track\"\n  gain -3\n  pan 0.1\nend\ntrack b \"Other\"\n  gain -2\nend\nfinish\n";

fn as_client(s: &mut Session, connection: u64) {
    s.connection = Some(connection);
    s.actor_id = s.participant_actor(connection).unwrap().to_owned();
}

fn fixture() -> (TempDir, Session, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("test.velto");
    fs::write(&path, SOURCE.replace('\n', "\r\n")).unwrap();
    let mut s = Session::open(path.clone(), root.join("prefs/settings.json"));
    let lease = crate::project_lock::ProjectLock::acquire(&path).unwrap();
    s.attach_project(
        path,
        lease,
        None,
        Some(("test".into(), "private".into())),
        54001,
    );
    s.actor_desktop().unwrap();
    let bound = s.bind_session(1, "test", "Agent", None).unwrap();
    let actor = bound["actor_id"].as_str().unwrap().to_owned();
    admin_grant(
        &mut s,
        &actor,
        "contributor",
        &["t".into(), "b".into()],
        Some(&["propose".into()]),
    )
    .unwrap();
    let reviewer = s.bind_session(2, "test", "Reviewer", None).unwrap();
    admin_grant(
        &mut s,
        reviewer["actor_id"].as_str().unwrap(),
        "reviewer",
        &[],
        None,
    )
    .unwrap();
    as_client(&mut s, 1);
    (dir, s, actor)
}

fn edits() -> Vec<Value> {
    vec![
        json!({"op":"set_track","track":"t","gain":-6.0}),
        json!({"op":"set_track","track":"t","pan":0.25}),
    ]
}

fn submit(s: &mut Session, actor: &str) -> String {
    as_client(s, 1);
    let rev = s.doc.revision;
    let result = s
        .propose_transaction(rev, edits(), "Adjust mix", actor)
        .unwrap();
    assert_eq!(result["actor"], actor);
    assert_eq!(result["revision"], rev);
    assert_eq!(result["count"], 2);
    assert_eq!(result["preview"], true);
    assert_eq!(result["stale"], false);
    assert_eq!(result["can_accept"], false);
    assert_eq!(result["can_reject"], false);
    let diff = result["diff"].as_str().unwrap();
    assert!(
        diff.contains("-  gain -3\r\n") && diff.contains("+  pan 0.25\r\n"),
        "{diff}"
    );
    as_client(s, 2);
    result["proposal_id"].as_str().unwrap().to_owned()
}

fn inbox_path(s: &Session) -> PathBuf {
    let root = s.settings.path().with_file_name("proposals");
    fs::read_dir(root).unwrap().next().unwrap().unwrap().path()
}

fn unchanged(s: &Session, rev: u64) {
    assert_eq!(s.doc.revision, rev);
    assert_eq!(s.doc.source, SOURCE.replace('\n', "\r\n"));
    assert_eq!(fs::read_to_string(&s.path).unwrap(), s.doc.source);
    assert!(s.undo.is_empty() && s.redo.is_empty() && s.audio.is_none());
}

#[test]
fn managed_review_commits_once_as_the_author_without_granting_edit_access() {
    let (_dir, mut s, actor) = fixture();
    let rev = s.doc.revision;
    let id = submit(&mut s, &actor);
    let list = s.list_proposals().unwrap();
    assert_eq!(list["proposals"][0]["proposal_id"], id);
    assert_eq!(list["proposals"][0]["edits"], json!(edits()));
    assert_eq!(list["proposals"][0]["can_accept"], true);
    assert_eq!(list["proposals"][0]["can_reject"], true);
    let reviewer = s.actor_id.clone();
    assert!(!s.has_capability(2, "edit"));
    as_client(&mut s, 1);
    s.trusted_plugin_request = true;
    for connection in [Some(1), None] {
        s.connection = connection;
        for accept in [false, true] {
            assert_eq!(
                s.resolve_proposal(rev, &id, accept).unwrap_err().0,
                "denied"
            );
        }
    }
    unchanged(&s, rev);
    s.trusted_plugin_request = false;
    as_client(&mut s, 2);
    let accepted = s.resolve_proposal(rev, &id, true).unwrap();
    assert_eq!(s.actor_id, reviewer);
    assert_eq!(s.list_changes().unwrap()["changes"][0]["actor"], actor);
    assert_eq!(accepted["accepted"], true);
    assert_eq!(accepted["revision"], rev + 1);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.undo[0].source, SOURCE.replace('\n', "\r\n"));
    assert!(s.doc.source.contains("gain -6\r\n  pan 0.25\r\n"));
    assert_eq!(s.doc.source, fs::read_to_string(&s.path).unwrap());
    assert_eq!(s.list_proposals().unwrap()["proposals"], json!([]));
    assert!(s.resolve_proposal(rev + 1, &id, true).is_err());
    assert_eq!(s.doc.revision, rev + 1);
}

#[test]
fn review_rechecks_the_entire_scope_and_capability_before_either_decision() {
    let (_dir, mut s, actor) = fixture();
    let rev = s.doc.revision;
    let mut batch = edits();
    batch.push(json!({"op":"set_track","track":"b","gain":-7.0}));
    let proposal = s
        .propose_transaction(rev, batch, "Both tracks", &actor)
        .unwrap();
    let id = proposal["proposal_id"].as_str().unwrap();
    as_client(&mut s, 2);
    let reviewer = s.actor_id.clone();
    for (tracks, caps) in [(vec!["t".into()], None), (vec![], Some(&[][..]))] {
        assert_eq!(
            s.list_proposals().unwrap()["proposals"][0]["can_accept"],
            true
        );
        admin_grant(&mut s, &reviewer, "reviewer", &tracks, caps).unwrap();
        let list = s.list_proposals().unwrap();
        assert_eq!(list["proposals"][0]["can_accept"], false);
        assert_eq!(list["proposals"][0]["can_reject"], false);
        for accept in [false, true] {
            assert_eq!(s.resolve_proposal(rev, id, accept).unwrap_err().0, "denied");
        }
        unchanged(&s, rev);
        admin_grant(&mut s, &reviewer, "reviewer", &[], Some(&["review".into()])).unwrap();
    }
    s.resolve_proposal(rev, id, false).unwrap();
    unchanged(&s, rev);
}

#[test]
fn submission_requires_the_bound_author_but_review_allows_an_author_to_go_offline() {
    let (_dir, mut s, actor) = fixture();
    let rev = s.doc.revision;
    let other = s.bind_session(3, "test", "Agent", None).unwrap();
    as_client(&mut s, 3);
    assert_ne!(other["actor_id"], actor);
    assert_eq!(
        s.propose_transaction(rev, edits(), "Forged", &actor)
            .unwrap_err()
            .0,
        "denied"
    );
    let id = submit(&mut s, &actor);
    s.drop_participant(1);
    assert_eq!(
        s.list_proposals().unwrap()["proposals"][0]["can_accept"],
        true
    );
    s.resolve_proposal(rev, &id, true).unwrap();
    assert_eq!(s.list_changes().unwrap()["changes"][0]["actor"], actor);
}

#[test]
fn denied_and_invalid_edits_never_create_an_inbox_and_revocation_is_immediate() {
    let (_dir, mut s, actor) = fixture();
    let rev = s.doc.revision;
    for edit in [
        json!({"op":"transaction","edits":edits()}),
        json!({"op":"set_track","track":"t","gain":1000}),
        json!({"op":"set_track","track":"t","revision":rev,"gain":-9}),
        json!({"op":"apply","source":SOURCE}),
    ] {
        assert!(
            s.propose_transaction(rev, vec![edit], "Bad edit", &actor)
                .is_err()
        );
    }
    assert!(
        s.propose_transaction(rev, edits(), "Forged", "Agent")
            .is_err()
    );
    assert!(
        s.propose_transaction(rev - 1, edits(), "Old", &actor)
            .is_err()
    );
    assert!(
        s.propose_transaction(rev, edits(), &"a".repeat(257), &actor)
            .is_err()
    );
    assert!(
        s.propose_transaction(
            rev,
            vec![edits()[0].clone(); MAX_EDITS + 1],
            "Large",
            &actor
        )
        .is_err()
    );
    assert!(
        s.list_proposals().unwrap()["proposals"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(!s.settings.path().with_file_name("proposals").exists());
    let id = submit(&mut s, &actor);
    admin_grant(&mut s, &actor, "viewer", &[], None).unwrap();
    let list = s.list_proposals().unwrap();
    assert_eq!(list["proposals"][0]["stale"], false);
    assert_eq!(list["proposals"][0]["can_accept"], false);
    assert_eq!(list["proposals"][0]["can_reject"], true);
    assert_eq!(s.resolve_proposal(rev, &id, true).unwrap_err().0, "denied");
    admin_grant(&mut s, &actor, "contributor", &["t".into()], None).unwrap();
    assert_eq!(
        s.list_proposals().unwrap()["proposals"][0]["can_accept"],
        true
    );
    admin_grant(&mut s, &actor, "contributor", &["b".into()], None).unwrap();
    assert_eq!(s.resolve_proposal(rev, &id, true).unwrap_err().0, "denied");
    assert_eq!(
        s.resolve_proposal(rev, &id, false).unwrap()["accepted"],
        false
    );
    unchanged(&s, rev);
}

#[test]
fn an_offline_authors_grant_is_independent_of_a_new_client_with_the_same_name() {
    let (_dir, mut s, actor) = fixture();
    let rev = s.doc.revision;
    let id = submit(&mut s, &actor);
    admin_grant(&mut s, &actor, "viewer", &[], None).unwrap();
    s.drop_participant(1);
    let fresh = s.bind_session(1, "test", "Agent", None).unwrap();
    assert_ne!(fresh["actor_id"], actor);
    admin_grant(
        &mut s,
        fresh["actor_id"].as_str().unwrap(),
        "contributor",
        &["t".into(), "b".into()],
        None,
    )
    .unwrap();
    let list = s.list_proposals().unwrap();
    assert_eq!(list["proposals"][0]["stale"], false);
    assert_eq!(list["proposals"][0]["can_accept"], false);
    assert_eq!(s.resolve_proposal(rev, &id, true).unwrap_err().0, "denied");
    s.resolve_proposal(rev, &id, false).unwrap();
    assert_eq!(s.list_proposals().unwrap()["proposals"], json!([]));
    unchanged(&s, rev);
}

#[test]
fn stale_revision_and_external_text_never_write_and_old_reviews_can_be_dismissed() {
    let (_dir, mut s, actor) = fixture();
    let rev = s.doc.revision;
    let id = submit(&mut s, &actor);
    let original = s.doc.source.clone();
    let external = original.replace("tempo 120", "tempo 119");
    fs::write(&s.path, &external).unwrap();
    for accept in [true, false] {
        assert_eq!(
            s.resolve_proposal(rev, &id, accept).unwrap_err().0,
            "conflict"
        );
    }
    assert_eq!(fs::read_to_string(&s.path).unwrap(), external);
    fs::write(&s.path, format!("\u{feff}{original}")).unwrap();
    assert_eq!(
        s.resolve_proposal(rev, &id, true).unwrap_err().0,
        "conflict"
    );
    fs::write(&s.path, &original).unwrap();
    let other = submit(&mut s, &actor);
    s.resolve_proposal(rev, &other, true).unwrap();
    let current = s.doc.revision;
    let list = s.list_proposals().unwrap();
    assert_eq!(list["proposals"][0]["stale"], true);
    assert_eq!(list["proposals"][0]["can_accept"], false);
    assert_eq!(list["proposals"][0]["can_reject"], true);
    assert!(s.resolve_proposal(rev, &id, false).is_err());
    assert!(s.resolve_proposal(current, &id, true).is_err());
    s.resolve_proposal(current, &id, false).unwrap();
    assert_eq!(s.doc.revision, current);
    assert_eq!(s.undo.len(), 1);
    assert_eq!(s.undo[0].source, original);
}

#[test]
fn reopening_preserves_the_review_without_recreating_authority() {
    let (_dir, mut s, actor) = fixture();
    let id = submit(&mut s, &actor);
    let path = s.path.clone();
    let prefs = s.settings.path().to_owned();
    drop(s);
    let mut reopened = Session::open(path, prefs);
    let rev = reopened.doc.revision;
    let list = reopened.list_proposals().unwrap();
    assert_eq!(list["proposals"][0]["proposal_id"], id);
    assert_eq!(list["proposals"][0]["stale"], true);
    assert!(list["proposals"][0].get("can_reject").is_none());
    for accept in [true, false] {
        assert_eq!(
            reopened.resolve_proposal(rev, &id, accept).unwrap_err().0,
            "forbidden"
        );
    }
    reopened.trusted_plugin_request = true;
    assert!(reopened.resolve_proposal(rev, &id, true).is_err());
    reopened.resolve_proposal(rev, &id, false).unwrap();
    assert!(
        reopened.list_proposals().unwrap()["proposals"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    unchanged(&reopened, rev);
}

#[test]
fn approval_replays_the_preview_even_with_a_live_receipt() {
    let (_dir, mut s, actor) = fixture();
    let rev = s.doc.revision;
    submit(&mut s, &actor);
    let path = inbox_path(&s);
    let record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    // Simulate a live proposal whose preview no longer reproduces exactly.
    for field in ["candidate", "diff"] {
        let mut changed = record.clone();
        changed[field] = json!("different");
        let line = changed.to_string();
        let id = digest(&line);
        fs::write(&path, &line).unwrap();
        s.proposal_receipts.insert(id.clone());
        assert_eq!(
            s.resolve_proposal(rev, &id, true).unwrap_err().0,
            "conflict"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), line);
        assert!(s.proposal_receipts.contains(&id));
        unchanged(&s, rev);
    }
}

#[test]
fn forged_content_and_replayed_rejections_have_no_receipt() {
    let (_dir, mut s, actor) = fixture();
    let rev = s.doc.revision;
    let id = submit(&mut s, &actor);
    let path = inbox_path(&s);
    let original = fs::read_to_string(&path).unwrap();
    fs::write(&path, original.replace("Adjust mix", "Forged")).unwrap();
    assert!(s.resolve_proposal(rev, &id, true).is_err());
    let forged = s.list_proposals().unwrap();
    let row = &forged["proposals"][0];
    assert_eq!(row["stale"], true);
    assert!(
        s.resolve_proposal(rev, row["proposal_id"].as_str().unwrap(), true)
            .is_err()
    );
    fs::write(&path, &original).unwrap();
    s.resolve_proposal(rev, &id, false).unwrap();
    assert!(s.resolve_proposal(rev, &id, false).is_err());
    fs::write(&path, &original).unwrap();
    assert!(s.resolve_proposal(rev, &id, true).is_err());
    unchanged(&s, rev);
}

#[test]
fn project_paths_links_and_storage_limits_are_checked_before_replacement() {
    let (_dir, mut s, actor) = fixture();
    let rev = s.doc.revision;
    let id = submit(&mut s, &actor);
    let path = inbox_path(&s);
    let other = s.path.with_file_name("other.velto");
    fs::copy(&s.path, &other).unwrap();
    let copy = Session::open(other, s.settings.path().to_owned());
    assert_eq!(copy.list_proposals().unwrap()["proposals"], json!([]));
    assert!(s.resolve_proposal(rev, "../settings.json", true).is_err());
    let link = path.with_file_name("alias");
    fs::hard_link(&path, &link).unwrap();
    assert!(s.resolve_proposal(rev, &id, true).is_err());
    fs::remove_file(&link).unwrap();
    let original = fs::read(&path).unwrap();
    let record = serde_json::from_slice::<Value>(&original).unwrap();
    let mut wrong = record.clone();
    wrong["owner"] = json!("different");
    fs::write(&path, wrong.to_string()).unwrap();
    assert!(s.list_proposals().is_err());
    fs::write(&path, original.repeat(2)).unwrap();
    assert!(s.list_proposals().is_err());
    fs::File::create(&path)
        .unwrap()
        .set_len(2 * 1024 * 1024 + 1)
        .unwrap();
    assert!(s.list_proposals().is_err());
    assert!(s.resolve_proposal(rev, &id, true).is_err());
    unchanged(&s, rev);
}

#[cfg(unix)]
#[test]
fn links_cannot_redirect_the_inbox_or_a_project() {
    use std::os::unix::fs::symlink;
    let (dir, mut s, actor) = fixture();
    let rev = s.doc.revision;
    let root = s.settings.path().with_file_name("proposals");
    symlink(dir.path(), &root).unwrap();
    assert!(s.propose_transaction(rev, edits(), "Test", &actor).is_err());
    fs::remove_file(&root).unwrap();
    let id = submit(&mut s, &actor);
    let path = inbox_path(&s);
    fs::remove_file(&path).unwrap();
    symlink(&s.path, &path).unwrap();
    assert!(s.resolve_proposal(rev, &id, false).is_err());
    unchanged(&s, rev);
}

#[test]
fn diff_preserves_changed_lines_and_excludes_common_edges() {
    assert_eq!(
        difference("a\nb\nc\n", "a\nx\ny\nc\n").unwrap(),
        "@@ -2,1 +2,2 @@\n-b\n+x\n+y\n"
    );
    assert_eq!(
        difference("a\nc\n", "a\nb\nc\n").unwrap(),
        "@@ -1,0 +2,1 @@\n+b\n"
    );
    assert!(difference("a", &"b".repeat(MAX_DIFF_BYTES)).is_err());
}

fn admin_grant(
    s: &mut Session,
    actor: &str,
    role: &str,
    tracks: &[String],
    caps: Option<&[String]>,
) -> Outcome<Value> {
    let connection = s.connection.take();
    let result = s.set_participant(actor, role, tracks, caps);
    s.connection = connection;
    result
}

// Exercise managed package review with synthetic documents only. No package,
// participant store, devices or running session are needed.
mod package {
    use super::*;

    fn document(revision: u64, source: String) -> Document {
        Document {
            file: "shared.veltopack".into(),
            revision,
            project: Some(format::parse_with_id(&source, "temporary").unwrap()),
            source,
            error: None,
        }
    }

    fn shared() -> Document {
        document(7, SOURCE.replace("velto 1", "velto 1 id review"))
    }

    fn proposal(base: &Document, candidate: &str) -> Proposal {
        Proposal {
            owner: "inbox".into(),
            nonce: "receipt".into(),
            project_id: base.project.as_ref().unwrap().id.clone(),
            revision: base.revision,
            original: digest(&base.source),
            candidate: digest(candidate),
            actor: "author".into(),
            title: "Adjust mix".into(),
            edits: edits(),
            diff: difference(&base.source, candidate).unwrap(),
        }
    }

    #[test]
    fn clean_views_may_have_different_revisions_but_cannot_supply_private_edits() {
        let base = shared();
        let author = document(11, base.source.clone());
        let mut reviewer = document(19, base.source.clone());
        reviewer.file = "private-reviewer.velto".into();
        check_view(&author, false, &base).unwrap();
        check_view(&reviewer, false, &base).unwrap();
        let text = base
            .source
            .replace("gain -3", "gain -6")
            .replace("pan 0.1", "pan 0.25");
        let entry = proposal(&base, &text);
        entry.check_replay(&base, &text).unwrap();
        let candidate = package_candidate(&base, text.clone()).unwrap();
        assert_eq!(candidate.revision, 7);
        assert_eq!(candidate.file, base.file);
        assert_eq!(candidate.source, text);
        assert_eq!(candidate.project.unwrap().id, "review");

        // A resource-only draft is dirty even with identical project text.
        let private = document(20, base.source.replace("tempo 120", "tempo 92"));
        for (view, dirty) in [(&reviewer, true), (&private, true), (&private, false)] {
            let (code, reason) = check_view(view, dirty, &base).unwrap_err();
            assert_eq!(code, "conflict");
            assert!(reason.contains("submit_draft"));
            assert!(!reason.contains("tempo 92"));
        }
        assert!(
            entry
                .check_replay(&base, &text.replace("tempo 120", "tempo 92"))
                .is_err()
        );
        assert!(entry.check_replay(&private, &text).is_err());
    }

    #[test]
    fn freshness_depends_on_the_shared_revision_identity_exact_bytes_and_live_receipt() {
        let base = shared();
        let proposal = proposal(&base, &base.source.replace("gain -3", "gain -6"));
        let id = digest(serde_json::to_vec(&proposal).unwrap());
        let mut receipts = Receipts::from([id.clone()]);
        let current =
            |doc: &Document, bytes: &str| proposal.current(&receipts, &id, doc, &digest(bytes));
        assert!(current(&base, &base.source));
        let mut changed = base.clone();
        changed.revision += 1;
        assert!(!current(&changed, &base.source));
        changed.revision = base.revision;
        changed.project.as_mut().unwrap().id = "other".into();
        assert!(!current(&changed, &base.source));
        assert!(!current(&base, &format!("\u{feff}{}", base.source)));
        assert!(!current(
            &base,
            &base.source.replace("tempo 120", "tempo 119")
        ));
        receipts.remove(&id);
        assert!(!proposal.current(&receipts, &id, &base, &proposal.original));
    }

    #[test]
    fn a_replayed_preview_still_requires_valid_text_and_the_shared_project_id() {
        let base = shared();
        for text in [
            "invalid".to_owned(),
            base.source.replace("id review", "id different"),
            base.source.replace(" id review", ""),
        ] {
            let entry = proposal(&base, &text);
            entry.check_replay(&base, &text).unwrap();
            assert!(package_candidate(&base, text).is_err());
        }
        assert!(package_candidate(&base, base.source.clone()).is_err());
        let mut broken = base.clone();
        broken.error = Some("Invalid source".into());
        assert!(check_view(&broken, false, &base).is_err());
        assert!(check_view(&base, false, &broken).is_err());
    }
}
