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
    Review::new(
        "open",
        "actor_one",
        "Adjust A",
        &document(SOURCE),
        &document(&SOURCE.replace("gain -3", "gain -6")),
    )
    .unwrap()
}

#[test]
fn only_author_and_in_scope_reviewers_see_the_submitted_text() {
    let shared = document(SOURCE);
    let mut draft = document(&SOURCE.replace("gain -3", "gain -6"));
    let entry = Review::new("open", "actor_one", "Adjust A", &shared, &draft).unwrap();
    draft.source.push_str("// later private edit");
    assert!(entry.id.starts_with("draft-"));
    assert!(
        entry
            .summary("actor_two", 8, &shared, false, true)
            .is_none()
    );
    let author = entry.summary("actor_one", 9, &shared, false, true).unwrap();
    assert_eq!(author["kind"], "draft");
    assert_eq!(author["actor"], "actor_one");
    assert_eq!(author["title"], "Adjust A");
    assert_eq!(author["revision"], 9);
    assert_eq!(author["shared_revision"], 7);
    assert_eq!(author["can_accept"], false);
    assert_eq!(author["can_reject"], false);
    assert_eq!(author["count"], 0);
    assert_eq!(author["edits"], json!([]));
    let review = entry.summary("reviewer", 10, &shared, true, true).unwrap();
    assert_eq!(review["revision"], 10);
    assert_eq!(review["stale"], false);
    assert_eq!(review["can_accept"], true);
    assert_eq!(review["can_reject"], true);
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
    let frozen = entry.reviewed_candidate(&shared, |_, _| Ok(())).unwrap();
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
    assert!(
        Review::new(
            "open",
            "actor_one",
            "Large",
            &document(SOURCE),
            &document(&large)
        )
        .is_err()
    );
}

#[test]
fn acceptance_rechecks_the_stable_author_reviewer_and_exact_diff() {
    let shared = document(SOURCE);
    let mut entry = proposal();
    let refusal = entry.reviewed_candidate(&shared, |_, _| Err(invalid("Private track name")));
    assert_eq!(refusal.unwrap_err(), denied());
    let after = entry
        .reviewed_candidate(&shared, |a, b| {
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
    let row = entry.summary("reviewer", 8, &shared, true, false).unwrap();
    assert_eq!(row["stale"], false);
    assert_eq!(row["can_accept"], false);
    assert_eq!(row["can_reject"], true);
    entry
        .check_acceptance(&shared, &after, |_, _, _| Ok(()))
        .unwrap();
    entry.diff = "incomplete".into();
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
            .reviewed_candidate(&shared, |before, after| {
                assert_eq!(before.revision, 7);
                assert_eq!(before.source, SOURCE);
                assert_eq!(after.source, SOURCE.replace("gain -3", "gain -6"));
                Ok(())
            })
            .unwrap();
        let row = entry.summary("reviewer", 8, &shared, true, true).unwrap();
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
    let retained = reviews.lookup(&id, "open", &shared).unwrap();
    assert_eq!(retained.actor, "actor_one");
    assert_eq!(
        retained.candidate.as_ref(),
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
    let other_bytes = oversized.bytes() - oversized.original.len();
    oversized.original = "x".repeat(MAX_BYTES - other_bytes).into_boxed_str();
    assert_eq!(oversized.bytes(), MAX_BYTES);
    assert!(reviews.insert(oversized).is_err());
    for _ in 1..MAX_REVIEWS {
        reviews.insert(proposal()).unwrap();
    }
    assert!(reviews.insert(proposal()).is_err());
    assert_eq!(reviews.pending.len(), MAX_REVIEWS);
    assert_eq!(reviews.pending[0].id, first);
}
