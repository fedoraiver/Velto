//! Synthetic text and grants only. These checks never open a session or a file.
use super::*;

const SOURCE: &str = "velto 1\r\ntitle \"Shared\"\r\ntempo 120\r\nmeter 4/4\r\nbars 2\r\n\
    track a \"A\"\r\n  gain -3\r\nend\r\ntrack b \"B\"\r\n  gain -4\r\nend\r\nfinish\r\n";

fn document(source: &str) -> Document {
    Document {
        file: "internal.velto".into(),
        revision: 7,
        project: Some(format::parse_with_id(source, "open").unwrap()),
        source: source.into(),
        error: None,
    }
}

fn proposal() -> Review {
    let shared = document(SOURCE);
    Review::new(
        "open",
        "actor_one",
        &project(&shared).unwrap().id,
        Snapshot::new(
            "Adjust A",
            &shared,
            &document(&SOURCE.replace("gain -3", "gain -6")),
        )
        .unwrap(),
    )
}

fn allow(_: &Document, _: &Document) -> Outcome<()> {
    Ok(())
}

#[test]
fn only_author_and_in_scope_reviewers_see_the_submitted_text() {
    let shared = document(SOURCE);
    let mut draft = document(&SOURCE.replace("gain -3", "gain -6"));
    let snapshot = Snapshot::new("Adjust A", &shared, &draft).unwrap();
    let entry = Review::new("open", "actor_one", &project(&shared).unwrap().id, snapshot);
    draft.source.push_str("// later private edit");
    assert!(entry.id.starts_with("draft-"));
    assert!(
        entry
            .summary("actor_two", 8, &shared, false, true, allow)
            .is_none()
    );
    let author = entry
        .summary("actor_one", 9, &shared, false, true, allow)
        .unwrap();
    assert_eq!(author["kind"], "draft");
    assert_eq!(author["actor"], "actor_one");
    assert_eq!(author["title"], "Adjust A");
    assert_eq!(author["revision"], 9);
    assert_eq!(author["shared_revision"], 7);
    assert_eq!(author["can_accept"], false);
    assert_eq!(author["can_reject"], false);
    assert_eq!(author["count"], 0);
    assert_eq!(author["edits"], json!([]));
    let review = entry
        .summary("reviewer", 10, &shared, true, true, allow)
        .unwrap();
    assert_eq!(review["revision"], 10);
    assert_eq!(review["stale"], false);
    assert_eq!(review["can_accept"], true);
    assert_eq!(review["can_reject"], true);
    assert_eq!(review["version"], 1);
    assert_eq!(author["versions"], review["versions"]);
    assert_eq!(
        review["versions"],
        json!([{"version":1, "title":"Adjust A", "shared_revision":7, "diff":review["diff"]}])
    );
    assert_eq!(
        review["diff"],
        "@@ -7,1 +7,1 @@\n-  gain -3\r\n+  gain -6\r\n"
    );
    for private in [
        "internal.velto",
        "later private edit",
        "gain -4",
        "credential",
    ] {
        assert!(!review.to_string().contains(private));
    }
    let frozen = entry
        .reviewed_candidate(&entry.latest, &shared, allow)
        .unwrap();
    assert_eq!(frozen.source, SOURCE.replace("gain -3", "gain -6"));
}

#[test]
fn submission_requires_a_complete_text_delta_without_private_resources() {
    for title in ["", "  ", "first\nsecond", &"x".repeat(257)] {
        assert_eq!(check_request(title, false).unwrap_err().0, "invalid");
    }
    check_request(&"x".repeat(256), false).unwrap();
    assert_eq!(check_request("Mix", true).unwrap_err().0, "invalid");
    let shared = document(SOURCE);
    assert!(check_text(&shared, &shared).is_err());
    let mut changed = document(&SOURCE.replace("gain -3", "gain -6"));
    changed.revision += 1;
    assert_eq!(check_text(&shared, &changed).unwrap_err().0, "conflict");
    let with_media = SOURCE.replace("track a", "media m \"private.wav\" 1\r\ntrack a");
    let media = document(&with_media);
    for other in [
        shared,
        document(&with_media.replace("private.wav", "another.wav")),
        document(&with_media.replace("wav\" 1", "wav\" 2")),
    ] {
        assert!(check_text(&media, &other).is_err());
        assert!(check_text(&other, &media).is_err());
    }
    check_text(
        &media,
        &document(&with_media.replace("media m", "// mix\r\nmedia m")),
    )
    .unwrap();
    let large = SOURCE.replace(
        "track a",
        &format!("{}track a", "// comment\r\n".repeat(24000)),
    );
    assert!(Snapshot::new("Large", &document(SOURCE), &document(&large)).is_err());
}

#[test]
fn acceptance_rechecks_the_stable_author_reviewer_and_exact_diff() {
    let shared = document(SOURCE);
    let mut entry = proposal();
    let refusal = entry.reviewed_candidate(&entry.latest, &shared, |_, _| {
        Err(invalid("Private track name"))
    });
    assert_eq!(refusal.unwrap_err(), denied());
    let after = entry
        .reviewed_candidate(&entry.latest, &shared, |a, b| {
            assert_eq!(a.source, SOURCE);
            assert_eq!(b.source, SOURCE.replace("gain -3", "gain -6"));
            Ok(())
        })
        .unwrap();
    let revoked = entry.check_acceptance(&shared, &after, |actor, a, b| {
        assert_eq!(actor, "actor_one");
        assert_eq!(a.source, shared.source);
        assert_eq!(b.source, after.source);
        Err(denied())
    });
    assert_eq!(revoked.unwrap_err().0, "denied");
    let row = entry
        .summary("reviewer", 8, &shared, true, false, allow)
        .unwrap();
    assert_eq!(row["stale"], false);
    assert_eq!(row["can_accept"], false);
    assert_eq!(row["can_reject"], true);
    entry
        .check_acceptance(&shared, &after, |_, _, _| Ok(()))
        .unwrap();
    entry.latest.diff = "incomplete".into();
    assert_eq!(
        entry
            .check_acceptance(&shared, &after, |_, _, _| Ok(()))
            .unwrap_err()
            .0,
        "conflict"
    );
}

#[test]
fn stale_reviews_use_the_original_scope_for_rejection_only() {
    let entry = proposal();
    let mut newer = document(SOURCE);
    newer.revision += 1;
    let mut invalid = document(SOURCE);
    invalid.error = Some("Invalid external save".into());
    for shared in [
        newer,
        invalid,
        document(&SOURCE.replace("gain -4", "gain -8")),
    ] {
        let after = entry
            .reviewed_candidate(&entry.latest, &shared, |before, after| {
                assert_eq!(before.revision, 7);
                assert_eq!(before.source, SOURCE);
                assert_eq!(after.source, SOURCE.replace("gain -3", "gain -6"));
                Ok(())
            })
            .unwrap();
        let row = entry
            .summary("reviewer", 8, &shared, true, true, allow)
            .unwrap();
        assert_eq!(row["stale"], true);
        assert_eq!(row["can_accept"], false);
        assert_eq!(row["can_reject"], true);
        assert_eq!(
            entry
                .check_acceptance(&shared, &after, |_, _, _| Ok(()))
                .unwrap_err()
                .0,
            "conflict"
        );
    }
}

#[test]
fn publication_failure_preserves_the_snapshot_and_success_consumes_it_once() {
    let shared = document(SOURCE);
    let mut reviews = Reviews::default();
    let entry = proposal();
    let id = entry.id.clone();
    reviews.insert(entry).unwrap();
    reviews.insert(proposal()).unwrap();
    assert!(reviews.lookup(&id, "reopened", &shared).is_err());
    let different = document(&SOURCE.replace("velto 1", "velto 1 id other"));
    assert!(reviews.lookup(&id, "open", &different).is_err());
    assert_eq!(
        reviews.finish(&id, Err(conflict())).unwrap_err().0,
        "conflict"
    );
    let retained = &reviews.pending[reviews.lookup(&id, "open", &shared).unwrap()];
    assert_eq!(retained.actor, "actor_one");
    assert_eq!(
        retained.latest.candidate.as_ref(),
        SOURCE.replace("gain -3", "gain -6")
    );
    reviews.finish(&id, Ok(())).unwrap();
    assert!(reviews.lookup(&id, "open", &shared).is_err());
    assert_eq!(reviews.pending.len(), 1);
}

#[test]
fn full_inbox_never_evicts_an_unresolved_snapshot() {
    let mut reviews = Reviews::default();
    reviews.insert(proposal()).unwrap();
    let first = reviews.pending[0].id.clone();
    let mut oversized = proposal();
    let other_bytes = oversized.bytes() - oversized.latest.original.len();
    oversized.latest.original = "x".repeat(MAX_BYTES - other_bytes).into_boxed_str();
    assert_eq!(oversized.bytes(), MAX_BYTES);
    assert!(reviews.insert(oversized).is_err());
    for _ in 1..MAX_REVIEWS {
        reviews.insert(proposal()).unwrap();
    }
    assert!(reviews.insert(proposal()).is_err());
    assert_eq!(reviews.pending.len(), MAX_REVIEWS);
    assert_eq!(reviews.pending[0].id, first);
}

#[test]
fn draft_update_preserves_the_id_and_invalidates_old_acceptance_and_rejection() {
    let shared = document(SOURCE);
    let mut reviews = Reviews::default();
    let first = proposal();
    let id = first.id.clone();
    let decide = |entry: &Review, version, accept| {
        entry.candidate_for_resolution(&shared, version, accept, allow, |actor, _, _| {
            assert_eq!(actor, "actor_one");
            Ok(())
        })
    };
    let original = decide(&first, None, true).unwrap().unwrap();
    assert_eq!(
        decide(&first, Some(1), true).unwrap().unwrap().source,
        original.source
    );
    for version in [0, 2, u64::MAX] {
        assert_eq!(
            decide(&first, Some(version), false).unwrap_err().0,
            "conflict"
        );
    }
    reviews.insert(first).unwrap();
    let index = reviews
        .author_index(&id, "open", &shared, "actor_one", 1)
        .unwrap();
    let mut draft = document(&SOURCE.replace("gain -3", "gain -8"));
    let next = Snapshot::new("Revise A", &shared, &draft).unwrap();
    let ticket = next.ticket;
    reviews.update(index, next).unwrap();
    draft.source.push_str("// private follow-up");
    assert_eq!(reviews.pending.len(), 1);
    let entry = &reviews.pending[index];
    assert_eq!(entry.id, id);
    assert_eq!(entry.latest.ticket, ticket);
    for accept in [true, false] {
        for version in [None, Some(0), Some(1), Some(3)] {
            assert_eq!(decide(entry, version, accept).unwrap_err().0, "conflict");
        }
        let outside_scope = entry.candidate_for_resolution(
            &shared,
            Some(2),
            accept,
            |_, _| Err(denied()),
            |_, _, _| panic!("The reviewer is out of scope"),
        );
        assert_eq!(outside_scope.unwrap_err(), denied());
    }
    let revoked =
        entry.candidate_for_resolution(&shared, Some(2), true, allow, |_, _, _| Err(denied()));
    assert_eq!(revoked.unwrap_err(), denied());
    assert_eq!(
        entry
            .check_acceptance(&shared, &original, |_, _, _| Ok(()))
            .unwrap_err()
            .0,
        "conflict"
    );
    assert!(decide(entry, Some(2), false).unwrap().is_none());
    let accepted = decide(entry, Some(2), true).unwrap().unwrap();
    assert_eq!(accepted.source, SOURCE.replace("gain -3", "gain -8"));
    assert_eq!(shared.source, SOURCE);
    let author = entry
        .summary("actor_one", 10, &shared, false, true, allow)
        .unwrap();
    assert_eq!(author["version"], 2);
    assert_eq!(author["can_accept"], false);
    assert_eq!(author["can_reject"], false);
    assert_eq!(author["versions"][0]["title"], "Adjust A");
    assert_eq!(
        author["versions"][0]["diff"],
        difference(SOURCE, &original.source).unwrap()
    );
    assert_eq!(author["versions"][1]["diff"], author["diff"]);
    assert_eq!(author["versions"][1]["title"], "Revise A");
    assert!(!author.to_string().contains("private follow-up"));
    assert!(reviews.finish(&id, Err(conflict())).is_err());
    assert_eq!(reviews.pending[index].version(), 2);
}

#[test]
fn draft_withdrawal_requires_the_author_and_latest_version_even_when_stale() {
    let mut reviews = Reviews::default();
    let mut shared = document(SOURCE);
    let first = proposal();
    let id = first.id.clone();
    let index = reviews.insert(first).unwrap();
    reviews.update(index, proposal().latest).unwrap();
    let other = proposal();
    let other_id = other.id.clone();
    reviews.insert(other).unwrap();
    shared.revision += 1;
    let own = |actor: &str, version| reviews.author_index(&id, "open", &shared, actor, version);
    assert_eq!(own("actor_two", 2).unwrap_err().0, "denied");
    assert_eq!(own("reviewer", 1).unwrap_err().0, "denied");
    for version in [0, 1, 3] {
        assert_eq!(own("actor_one", version).unwrap_err().0, "conflict");
    }
    assert_eq!(reviews.pending.len(), 2);
    let index = own("actor_one", 2).unwrap();
    let reply = reviews.withdraw(index, 12, shared.revision);
    assert_eq!(reply["proposal_id"], id);
    assert_eq!(reply["version"], 2);
    assert_eq!(reply["versions"].as_array().unwrap().len(), 2);
    assert_eq!(reply["revision"], 12);
    assert_eq!(reply["shared_revision"], 8);
    assert_eq!(reply["withdrawn"], true);
    assert_eq!(reply["changed"], false);
    assert_eq!(shared.source, SOURCE);
    assert_eq!(
        reviews.lookup(&id, "open", &shared).unwrap_err().0,
        "conflict"
    );
    assert_eq!(reviews.pending.len(), 1);
    assert_eq!(reviews.pending[0].id, other_id);
}

#[test]
fn draft_history_checks_each_frozen_delta_and_never_renumbers_visible_versions() {
    let mut reviews = Reviews::default();
    let index = reviews.insert(proposal()).unwrap();
    let mut shared = document(&SOURCE.replace("tempo 120", "tempo 105"));
    shared.revision = 8;
    for (title, gain) in [("Adjust B", "gain -7"), ("Revise B", "gain -9")] {
        let mut draft = document(&shared.source.replace("gain -4", gain));
        draft.revision = shared.revision;
        reviews
            .update(index, Snapshot::new(title, &shared, &draft).unwrap())
            .unwrap();
    }
    let entry = &reviews.pending[index];
    let author = entry
        .summary("actor_one", 9, &shared, false, true, |_, _| Err(denied()))
        .unwrap();
    assert_eq!(author["versions"].as_array().unwrap().len(), 3);
    assert_eq!(author["versions"][0]["shared_revision"], 7);
    assert_eq!(author["versions"][2]["shared_revision"], 8);
    let reviewer = entry
        .summary("reviewer", 9, &shared, true, true, |before, after| {
            if after.source.contains("gain -6") {
                assert_eq!(before.revision, 7);
                assert_eq!(before.source, SOURCE);
                return Err(denied());
            }
            assert_eq!(before.revision, 8);
            assert_eq!(before.source, shared.source);
            Ok(())
        })
        .unwrap();
    assert_eq!(reviewer["version"], 3);
    assert_eq!(
        reviewer["versions"],
        json!([author["versions"][1], author["versions"][2]])
    );
    assert!(!reviewer.to_string().contains("Adjust A"));
    assert!(!reviewer.to_string().contains("gain -6"));
    assert_eq!(reviewer["versions"][0]["version"], 2);
    assert_eq!(reviewer["versions"][1]["version"], 3);
}

#[test]
fn draft_updates_charge_history_without_consuming_another_proposal_slot() {
    let mut reviews = Reviews::default();
    for _ in 0..MAX_REVIEWS {
        reviews.insert(proposal()).unwrap();
    }
    let before = reviews.pending[0].bytes();
    let next = proposal().latest;
    let bytes = next.bytes();
    reviews.update(0, next).unwrap();
    assert_eq!(reviews.pending.len(), MAX_REVIEWS);
    assert_eq!(reviews.pending[0].bytes(), before + bytes);
    let ticket = reviews.pending[0].latest.ticket;
    let mut oversized = proposal().latest;
    let available = MAX_BYTES - reviews.pending.iter().map(Review::bytes).sum::<usize>();
    let other_bytes = oversized.bytes() - oversized.original.len();
    oversized.original = "x".repeat(available + 1 - other_bytes).into_boxed_str();
    assert_eq!(reviews.update(0, oversized).unwrap_err().0, "invalid");
    assert_eq!(reviews.pending[0].version(), 2);
    assert_eq!(reviews.pending[0].latest.ticket, ticket);
    assert_eq!(reviews.pending[0].bytes(), before + bytes);
}
