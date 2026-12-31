use super::*;

#[test]
fn ara_menu_handoff_checks_revision_and_project_and_consumes_only_once() {
    let (doc, _) = crate::media::tests::document();
    let ctx = Context::default();
    for (project, revision, accepted) in [
        ("other", 3, false),
        ("example", 2, false),
        ("example", 3, true),
    ] {
        ctx.data_mut(|d| {
            d.insert_temp(
                menu_id(),
                MenuTarget {
                    project: project.into(),
                    revision,
                    uid: "original:take".into(),
                },
            )
        });
        assert_eq!(take_target(&ctx, &doc).is_some(), accepted);
        assert!(take_target(&ctx, &doc).is_none());
    }
}

#[test]
fn ara_candidate_identity_is_only_sent_for_the_first_open() {
    let candidate: Candidate = serde_json::from_value(json!({
        "name":"Example","module_id":"module","class_id":"class"
    }))
    .unwrap();
    assert!(!candidate.verified);
    let uid = "original:take";
    for action in ["open", "open_embedded"] {
        assert_eq!(
            command(3, uid, action, Some(&candidate)),
            json!({"op":"edit_ara_clip","revision":3,"clip_uid":uid,"action":action,
                "module_id":"module","class_id":"class"})
        );
    }
    for action in [
        "open",
        "open_embedded",
        "focus",
        "save",
        "bypass",
        "enable",
        "remove",
        "close",
    ] {
        assert_eq!(
            command(4, uid, action, None),
            json!({"op":"edit_ara_clip","revision":4,"clip_uid":uid,"action":action})
        );
    }
}
