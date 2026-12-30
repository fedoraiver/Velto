//! Exercise parsed documents and simulated actor records only.
use super::*;

fn check(scope: &DeltaScope<'_>, base: &Document, candidate: &str) -> Outcome<()> {
    let before = base.project.as_ref().unwrap();
    let after = crate::format::parse_with_id(candidate, &before.id).unwrap();
    scope.check_delta(before, &after)?;
    scope.check_source_rows(before, &base.source, &after, candidate)
}

fn with_source(source: String) -> Document {
    Document {
        project: Some(crate::format::parse(&source).unwrap()),
        source,
        ..document()
    }
}

#[test]
fn package_commands_distinguish_private_edits_proposals_and_publication() {
    let doc = document();
    let save = Command::SavePackage {
        message: None,
        revision: 1,
    };
    let submit = command(json!({"op":"submit_draft","revision":1,"title":"Pan"}));
    let mut author = participant(&doc, "contributor", &["a"]);
    let own = command(json!({"op":"set_track","revision":1,"track":"a","pan":0.3}));
    let other = command(json!({"op":"set_track","revision":1,"track":"b","pan":0.3}));
    author.check_draft_command(&doc, &own).unwrap();
    assert!(author.check_draft_command(&doc, &other).is_err());
    author.check_draft_command(&doc, &submit).unwrap();
    assert!(author.check_draft_command(&doc, &save).is_err());
    author.grant = Grant::new(&doc, "editor", &["a".into()], Some(&["edit".into()])).unwrap();
    assert!(author.check_draft_command(&doc, &save).is_err());
    author.grant = Grant::new(
        &doc,
        "editor",
        &["a".into()],
        Some(&["edit".into(), "save".into()]),
    )
    .unwrap();
    author.check_draft_command(&doc, &save).unwrap();
    assert!(author.check_draft_command(&doc, &submit).is_err());
    assert!(author.check_draft_command(&doc, &other).is_err());
    author.grant = grant(&doc, "owner", &["files"]).unwrap();
    assert!(author.check_draft_command(&doc, &save).is_err());
}

#[test]
fn revocation_blocks_draft_access_on_every_connection() {
    let doc = document();
    let mut clients = Participants::default();
    for id in [1, 2] {
        clients
            .register(id, "test", identity("same", "owner", &[]), &doc)
            .unwrap();
    }
    let requests = [
        Command::DraftStatus {},
        Command::SharedSnapshot {},
        Command::KeepDraft { revision: 1 },
        Command::DiscardDraft {
            revision: 1,
            only_mine: false,
        },
        command(json!({"op":"submit_draft","revision":1,"title":"Changes"})),
        Command::SavePackage {
            message: None,
            revision: 1,
        },
        Command::Undo {
            transaction_id: None,
            revision: 1,
        },
    ];
    for request in &requests {
        clients.connections[&1]
            .check_draft_command(&doc, request)
            .unwrap();
    }
    clients.update("same", &grant(&doc, "revoked", &[]).unwrap());
    for client in clients.connections.values() {
        for request in &requests {
            assert_eq!(
                client.check_draft_command(&doc, request).unwrap_err().0,
                "denied"
            );
        }
    }
}

#[test]
fn offline_author_uses_current_role_capabilities_and_remaining_tracks() {
    let doc = document();
    let before = doc.project.as_ref().unwrap();
    let mut record = identity("offline", "contributor", &["a"]);
    let change = doc.source.replace("clip one", "gain -3\nclip one");
    assert!(Grant::draft_author(before, &record, false).is_err());
    record.capabilities = Some(vec!["propose".into()]);
    let author = Grant::draft_author(before, &record, true).unwrap();
    check(&author.delta_scope(), &doc, &change).unwrap();
    record.tracks = vec!["b".into()];
    let narrowed = Grant::draft_author(before, &record, true).unwrap();
    assert!(check(&narrowed.delta_scope(), &doc, &change).is_err());
    record.capabilities = Some(vec!["edit".into()]);
    assert!(Grant::draft_author(before, &record, true).is_err());
    record.role = "editor".into();
    assert!(Grant::draft_author(before, &record, false).is_err());
    record.capabilities = Some(vec!["edit".into(), "save".into()]);
    Grant::draft_author(before, &record, false).unwrap();
    record.tracks = vec!["missing".into()];
    assert!(Grant::draft_author(before, &record, false).is_err());
    record = identity("offline", "revoked", &[]);
    for proposal in [false, true] {
        assert!(Grant::draft_author(before, &record, proposal).is_err());
    }
}

#[test]
fn private_history_requires_edit_and_undo_and_never_targets_another_actor() {
    let doc = document();
    let mut client = participant(&doc, "contributor", &["a"]);
    let undo = Command::Undo {
        transaction_id: None,
        revision: 1,
    };
    let redo = Command::Redo {
        transaction_id: None,
        revision: 1,
    };
    let own = command(json!({"op":"undo_change","revision":1,"actor":"actor"}));
    for request in [&undo, &redo, &own] {
        client.check_draft_command(&doc, request).unwrap();
    }
    assert!(client.check(&doc, &undo).is_err());
    for caps in [["edit"], ["undo"]] {
        client.grant = grant(&doc, "editor", &caps).unwrap();
        for request in [&undo, &redo, &own] {
            assert!(client.check_draft_command(&doc, request).is_err());
        }
    }
    let other = command(json!({"op":"undo_change","revision":1,"actor":"other"}));
    let manager = participant(&doc, "owner", &[]);
    assert!(manager.check_draft_command(&doc, &other).is_err());
    manager.check(&doc, &other).unwrap();
}

#[test]
fn exact_rows_cover_frozen_users_unplaced_patterns_and_equal_spellings() {
    let doc = with_source(
        document()
            .source
            .replace("clip two", "media_clip take 1:1 mic 0 1\nfrozen_clip two")
            .replace(
                "finish",
                "media mic \"take.mock\" 4\npattern unused 1\nend\nfinish",
            )
            .replace("end\n", "end// close\n")
            .replace('\n', "\r\n"),
    );
    let author = participant(&doc, "editor", &["a"]);
    let reviewer = participant(&doc, "reviewer", &["a"]);
    let detached = doc
        .source
        .replace(
            "1:1 shared\r\nend// close\r\ntrack b",
            "1:1 local\r\nend// close\r\ntrack b",
        )
        .replace(
            "finish",
            "pattern local 1\r\nnote 1:1 C4 1 75\r\nend\r\nfinish",
        );
    for scope in [
        author.grant.delta_scope(),
        reviewer.grant.review_scope().unwrap(),
    ] {
        check(&scope, &doc, &detached).unwrap();
        for change in [
            doc.source.replace("C4 1 80", "C4 1 75"),
            doc.source.replace("C4 1 80", "60 1 80"),
            doc.source.replace("pattern unused 1", "pattern unused 2"),
            doc.source.replace("track b", "track  b"),
            doc.source.replace("track b", "// global\r\ntrack b"),
            doc.source.replace("clip one", "solo false\r\nclip one"),
            doc.source.replace("take.mock", "other.mock"),
        ] {
            assert_eq!(check(&scope, &doc, &change).unwrap_err().0, "denied");
        }
    }
    let both = participant(&doc, "contributor", &["a", "b"]);
    check(
        &both.grant.delta_scope(),
        &doc,
        &doc.source.replace("C4 1 80", "C4 1 75"),
    )
    .unwrap();
}

#[test]
fn raw_curve_and_send_edits_cover_linked_tracks_and_destinations() {
    let doc = with_source(
        document()
            .source
            .replace("clip one", "send aux post b -6\nclip one")
            .replace(
                "finish",
                concat!(
                    "curve_source rise 1\ncurve_point rise p 0 0 linear\n",
                    "curve_source own 1\ncurve_point own q 0 0 linear\n",
                    "curve_instance lead rise 0 1 track:a:gain scale 0 1\n",
                    "curve_instance pad own 0 1 track:b:gain scale2 0 1 link value lead\nfinish"
                ),
            ),
    );
    let limited = participant(&doc, "editor", &["a"]);
    let both = participant(&doc, "editor", &["a", "b"]);
    for change in [
        doc.source.replace("b -6", "b -3"),
        doc.source.replace("b -6", "b -6.00"),
        doc.source.replace("p 0 0", "p 0 0.5"),
        doc.source.replace("p 0 0", "p 0 0.00"),
        doc.source.replace("pad own", "pad  own"),
    ] {
        assert!(check(&limited.grant.delta_scope(), &doc, &change).is_err());
        check(&both.grant.delta_scope(), &doc, &change).unwrap();
    }
}

#[test]
fn reviewers_need_review_and_scope_while_authors_recheck_sensitive_changes() {
    let doc = document();
    let reviewer = grant(&doc, "reviewer", &["review"]).unwrap();
    let limited = participant(&doc, "reviewer", &["a"]);
    assert!(
        grant(&doc, "reviewer", &["propose"])
            .unwrap()
            .review_scope()
            .is_err()
    );
    let edit = grant(&doc, "editor", &["edit"]).unwrap();
    let structure = participant(&doc, "editor", &[]);
    let owner = participant(&doc, "owner", &[]);
    let tempo = doc.source.replace("tempo 120", "tempo 110");
    let media = doc
        .source
        .replace("finish", "media mic \"take.mock\" 4\nfinish");
    let plugin = doc
        .source
        .replace("clip one", "insert slot 0\nclip one")
        .replace(
            "finish",
            "plugin_device fx a slot vst2 DEADBEEF - on\nfinish",
        );
    let checkpoint = doc.source.replace(
        "finish",
        &format!(
            "plugin_state fx vst2_deadbeef 1 sha256:1:{}\nfinish",
            "a".repeat(64)
        ),
    );
    for change in [&tempo, &media, &plugin, &checkpoint] {
        check(&reviewer.review_scope().unwrap(), &doc, change).unwrap();
        check(&owner.grant.delta_scope(), &doc, change).unwrap();
        assert!(check(&limited.grant.review_scope().unwrap(), &doc, change).is_err());
        assert!(check(&edit.delta_scope(), &doc, change).is_err());
    }
    check(&structure.grant.delta_scope(), &doc, &tempo).unwrap();
    for change in [&media, &plugin, &checkpoint] {
        assert!(check(&structure.grant.delta_scope(), &doc, change).is_err());
    }
    let state_writer = grant(&doc, "owner", &["edit", "plugins"]).unwrap();
    check(&state_writer.delta_scope(), &doc, &checkpoint).unwrap();
    assert!(check(&state_writer.delta_scope(), &doc, &plugin).is_err());
}
