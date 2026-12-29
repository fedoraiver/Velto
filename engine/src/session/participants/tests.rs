//! In-memory authorization only. No engine, file, device or plug-in is opened.
use super::*;

fn document() -> Document {
    let source = "velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 2\n\
        track a \"A\"\nclip one 1:1 shared\nend\n\
        track b \"B\"\nclip two 1:1 shared\nend\n\
        pattern shared 1\nnote 1:1 C4 1 80\nend\nfinish\n";
    Document {
        file: "test.velto".into(),
        revision: 1,
        project: Some(crate::format::parse(source).unwrap()),
        source: source.into(),
        error: None,
    }
}

fn command(value: Value) -> Command {
    serde_json::from_value(value).unwrap()
}

fn identity(actor_id: &str, role: &str, tracks: &[&str]) -> actors::Identity {
    actors::Identity {
        actor_id: actor_id.into(),
        actor: "Agent".into(),
        credential: None,
        role: role.into(),
        tracks: tracks.iter().map(|id| id.to_string()).collect(),
        capabilities: None,
    }
}

fn participant(doc: &Document, role: &str, tracks: &[&str]) -> Participant {
    let mut clients = Participants::default();
    clients
        .register(1, "test", identity("actor", role, tracks), doc)
        .unwrap();
    clients.connections.remove(&1).unwrap()
}

fn grant(doc: &Document, role: &str, capabilities: &[&str]) -> Outcome<Grant> {
    let caps: Vec<_> = capabilities.iter().map(|s| s.to_string()).collect();
    Grant::new(doc, role, &[], Some(&caps))
}

#[test]
fn display_names_and_reused_sockets_cannot_reclaim_grants() {
    let doc = document();
    let mut clients = Participants::default();
    let mut first = identity("one", "viewer", &[]);
    first.credential = Some("a".repeat(64));
    let reply = clients.register(1, "test", first, &doc).unwrap();
    assert_eq!(reply["credential"], "a".repeat(64));
    let client_id = reply["client_id"].as_str().unwrap();
    assert!(
        clients
            .register(1, "test", identity("two", "owner", &[]), &doc)
            .is_err()
    );
    let second = clients
        .register(2, "test", identity("two", "viewer", &[]), &doc)
        .unwrap();
    assert_ne!(second["actor_id"], reply["actor_id"]);
    assert_ne!(second["client_id"], client_id);
    assert_eq!(second["actor"], reply["actor"]);
    assert_eq!(second["capabilities"], json!([]));
    let row = clients.connections[&1].view(Some(second["client_id"].as_str().unwrap()));
    assert!(row.get("credential").is_none());
    assert_eq!(row["following"], true);
    assert_eq!(row["following_client_id"], second["client_id"]);
    clients.connections.remove(&1);
    let rebound = clients
        .register(1, "test", identity("one", "viewer", &[]), &doc)
        .unwrap();
    assert_ne!(rebound["client_id"], client_id);
    assert!(rebound.get("credential").is_none());
}

#[test]
fn updates_and_revocation_apply_to_every_connection_of_one_actor() {
    let doc = document();
    let mut clients = Participants::default();
    for (connection, actor) in [
        (1, "same"),
        (2, "same"),
        (3, "other"),
        (4, actors::DESKTOP_ID),
    ] {
        clients
            .register(connection, "test", identity(actor, "viewer", &[]), &doc)
            .unwrap();
    }
    assert_eq!(clients.len(), 3);
    let edit = command(json!({"op":"set_track","revision":1,"track":"a","gain":-4}));
    let next = Grant::new(&doc, "contributor", &["a".into()], None).unwrap();
    assert!(clients.update("same", &next).is_empty());
    for connection in [1, 2] {
        clients.connections[&connection].check(&doc, &edit).unwrap();
    }
    assert!(clients.connections[&3].check(&doc, &edit).is_err());
    let revoked = Grant::new(&doc, "revoked", &[], None).unwrap();
    assert_eq!(clients.update("same", &revoked), [1, 2]);
    for connection in [1, 2] {
        assert!(
            clients.connections[&connection]
                .check(&doc, &Command::Get {})
                .is_err()
        );
    }
    assert_eq!(clients.update(actors::DESKTOP_ID, &revoked), [4]);
    assert!(
        clients.connections[&4]
            .check(&doc, &Command::Get {})
            .is_err()
    );
}

#[test]
fn grants_are_atomic_and_proposals_recheck_current_authority() {
    let mut doc = document();
    let mut agent = participant(&doc, "contributor", &["a"]);
    for (role, tracks) in [
        ("unknown", vec![]),
        ("editor", vec!["b".into(), "unknown".into()]),
        ("reviewer", vec!["a".into(), "a".into()]),
    ] {
        assert!(Grant::new(&doc, role, &tracks, None).is_err());
    }
    assert!(grant(&doc, "editor", &["manage"]).is_err());
    assert!(grant(&doc, "owner", &["unknown"]).is_err());
    assert!(grant(&doc, "editor", &["edit", "edit"]).is_err());
    assert!(Grant::new(&doc, "contributor", &[], None).is_err());
    assert!(Grant::new(&doc, "contributor", &[], Some(&[])).is_err());
    assert!(grant(&doc, "revoked", &["propose"]).is_err());
    let edits = vec![json!({"op":"set_track","track":"b","gain":-6})];
    let propose =
        command(json!({"op":"propose_transaction","revision":1,"title":"Gain","edits":edits}));
    let preview = command(json!({"op":"preview_transaction","revision":1,"edits":edits}));
    let commit = command(json!({"op":"transaction","revision":1,"edits":edits}));
    assert!(agent.check(&doc, &propose).is_err());
    agent.grant = Grant::new(
        &doc,
        "contributor",
        &["b".into()],
        Some(&["propose".into()]),
    )
    .unwrap();
    agent.check(&doc, &propose).unwrap();
    agent.check(&doc, &preview).unwrap();
    assert!(agent.check(&doc, &commit).is_err());
    agent.grant = grant(&doc, "editor", &["edit"]).unwrap();
    agent.check(&doc, &commit).unwrap();
    assert!(agent.check(&doc, &propose).is_err());
    agent.grant = grant(&doc, "owner", &[]).unwrap();
    assert!(agent.check(&doc, &commit).is_err());
    assert!(agent.check(&doc, &preview).is_err());
    doc.error = Some("Invalid source".into());
    assert!(Grant::new(&doc, "revoked", &[], None).is_ok());
}

#[test]
fn managers_cannot_delegate_removed_capabilities_or_escape_track_scope() {
    let doc = document();
    let limited = grant(&doc, "owner", &["manage", "edit"]).unwrap();
    let scoped = participant(&doc, "owner", &["a"]);
    let editor = participant(&doc, "editor", &[]);
    assert!(limited.may_grant(&editor.grant).is_err());
    assert!(scoped.grant.may_grant(&editor.grant).is_err());
    limited
        .may_grant(&grant(&doc, "editor", &["edit"]).unwrap())
        .unwrap();
    let request = command(json!({"op":"set_participant","actor_id":"self","role":"owner"}));
    assert!(editor.check(&doc, &request).is_err());
    assert!(scoped.check(&doc, &request).is_err());
    participant(&doc, "owner", &[])
        .check(&doc, &request)
        .unwrap();
}

#[test]
fn recreating_a_track_does_not_restore_write_proposal_or_undo_access() {
    let mut doc = document();
    let mut clients = Participants::default();
    clients
        .register(1, "test", identity("a", "contributor", &["a", "b"]), &doc)
        .unwrap();
    let edits = [json!({"op":"set_track","track":"a","gain":-6})];
    clients.connections[&1]
        .grant
        .check_edits(&doc, &edits)
        .unwrap();
    let project = doc.project.as_mut().unwrap();
    let removed = project.tracks.remove(0);
    clients.reconcile(project);
    project.tracks.push(removed);
    clients.reconcile(project);
    let grant = &clients.connections[&1].grant;
    assert!(!grant.covers("a") && grant.covers("b"));
    assert!(grant.check_edits(&doc, &edits).is_err());
    let project = doc.project.as_ref().unwrap();
    let mut candidate = project.clone();
    candidate.tracks[0].gain_db = -6.;
    candidate.tracks[1].line += 1;
    grant.check_delta(project, &candidate).unwrap();
    candidate.tracks[1].gain_db = -6.;
    assert!(grant.check_delta(project, &candidate).is_err());
}

#[test]
fn losing_the_last_track_downgrades_scoped_grants_and_preserves_bindings() {
    let mut doc = document();
    let mut clients = Participants::default();
    for (connection, role) in [(1, "owner"), (2, "reviewer"), (3, "editor")] {
        clients
            .register(
                connection,
                "test",
                identity(&connection.to_string(), role, &["a"]),
                &doc,
            )
            .unwrap();
    }
    let project = doc.project.as_mut().unwrap();
    project.tracks.remove(0);
    clients.reconcile(project);
    for agent in clients.connections.values() {
        assert_eq!(agent.grant.role, "viewer");
        assert!(agent.grant.capabilities.is_empty());
        agent.check(&doc, &Command::Get {}).unwrap();
    }
}

#[test]
fn returning_to_a_project_does_not_restore_grants() {
    let mut doc = document();
    let mut clients = Participants::default();
    clients
        .register(1, "test", identity("actor", "owner", &[]), &doc)
        .unwrap();
    let project = doc.project.as_mut().unwrap();
    let original = std::mem::replace(&mut project.id, "replacement".into());
    clients.reconcile(project);
    project.id = original;
    clients.reconcile(project);
    assert_eq!(clients.connections[&1].grant.role, "viewer");
}

#[test]
fn pattern_scope_includes_inactive_placements_but_instances_detach() {
    let mut doc = document();
    let agent = participant(&doc, "contributor", &["a"]);
    let mut note = json!({"op":"edit_note","revision":1,"action":"update",
        "track":"a","clip":"one","index":0,"velocity":70});
    agent.check(&doc, &command(note.clone())).unwrap();
    note["scope"] = json!("pattern");
    let pattern = command(note.clone());
    assert!(agent.check(&doc, &pattern).is_err());
    let other = &mut doc.project.as_mut().unwrap().tracks[1];
    other.frozen_clips = std::mem::take(&mut other.clips);
    assert!(agent.check(&doc, &pattern).is_err());
    participant(&doc, "contributor", &["a", "b"])
        .check(&doc, &pattern)
        .unwrap();
    note["scope"] = json!("unknown");
    assert!(agent.check(&doc, &command(note)).is_err());
}

#[test]
fn owners_and_editors_can_extend_an_empty_arrangement_in_one_transaction() {
    let mut doc = document();
    doc.project.as_mut().unwrap().tracks.clear();
    let edits = vec![
        json!({"op":"edit_track","action":"add","name":"Keys"}),
        json!({"op":"edit_clip","action":"add","track":"track1","start":0,"bars":1}),
        json!({"op":"edit_note","action":"add","track":"track1","clip":"clip1","start":0,"midi":64,"velocity":88,"length":1}),
    ];
    let batch = command(json!({"op":"transaction","revision":1,"edits":edits}));
    for role in ["owner", "editor"] {
        let agent = participant(&doc, role, &[]);
        agent.check(&doc, &batch).unwrap();
        for mut edit in edits.clone() {
            edit["revision"] = json!(1);
            agent.check(&doc, &command(edit)).unwrap();
        }
    }
    let mut restricted = participant(&doc, "editor", &[]);
    restricted.grant = grant(&doc, "editor", &["edit"]).unwrap();
    assert!(restricted.check(&doc, &batch).is_err());
    assert!(Grant::new(&doc, "contributor", &[], None).is_err());
}

#[test]
fn every_batch_checks_every_leaf_and_rejects_nested_wrappers() {
    let doc = document();
    let agent = participant(&doc, "contributor", &["a"]);
    let local = json!({"op":"set_parameter","address":"track:a:gain","value":-6});
    for op in [
        "transaction",
        "preview_transaction",
        "propose_transaction",
        "merge_transaction",
    ] {
        let mut batch = json!({"op":op,"revision":1,"edits":[local,{"op":"edit_track","track":"a","action":"update","color":"#abcdef"}]});
        if op == "propose_transaction" {
            batch["title"] = json!("Gain");
        }
        agent.check(&doc, &command(batch.clone())).unwrap();
        for leaf in [
            json!({"op":"set_track","track":"b","gain":-6}),
            json!({"op":"set_track","track":"a","revision":1,"gain":-6}),
            json!({"op":"set_parameter","address":"track:b:gain","value":-6}),
            json!({"op":"set_parameter","address":"plugin:x:gain","value":0}),
            json!({"op":"set_tempo","tempo":90}),
            json!({"op":"edit_track","track":"a","action":"update","output":"b"}),
            json!({"op":"edit_track","track":"a","action":"delete"}),
            json!({"op":"edit_clip","action":"update","track":"a","clip":"one","target_track":"b"}),
            json!({"op":"edit_note","track":"a","action":"delete","clip":"one","scope":"pattern","index":0}),
            json!({"op":op,"edits":[local]}),
            json!({"op":"execute_action","id":"anything"}),
            json!({"op":"set_track","track":"a","gain":-6,"unexpected":true}),
            Value::Null,
        ] {
            batch["edits"][1] = leaf;
            assert!(
                agent.check(&doc, &command(batch.clone())).is_err(),
                "{batch}"
            );
        }
    }
}

#[test]
fn a_writer_has_no_desktop_or_global_privileges() {
    let doc = document();
    let agent = participant(&doc, "contributor", &["a"]);
    for request in [
        json!({"op":"query","entity":"parameters"}),
        json!({"op":"get_parameter","address":"plugin:x:p"}),
        json!({"op":"set_track","revision":1,"track":"a","solo":true}),
        json!({"op":"edit_track","revision":1,"action":"update","track":"a","position":1}),
        json!({"op":"execute_action","id":"anything"}),
        json!({"op":"undo","revision":1}),
        json!({"op":"undo_change","revision":1,"actor":"other"}),
        json!({"op":"apply","revision":1,"source":""}),
        json!({"op":"open_project","revision":1,"path":"other.velto"}),
        json!({"op":"export_wav","path":"file.wav"}),
        json!({"op":"list_audio_devices"}),
        json!({"op":"list_plugins"}),
    ] {
        assert_eq!(
            agent.check(&doc, &command(request)).unwrap_err().0,
            "denied"
        );
    }
}

#[test]
fn moved_media_uses_its_actual_track_for_parameters_and_automation() {
    let mut doc = document();
    doc.source = doc
        .source
        .replace(
            "clip two",
            "media_clip take 1:1 mic 0 1 uid a:take\nclip two",
        )
        .replace("finish", "media mic \"take.mock\" 4\nfinish");
    doc.project = Some(crate::format::parse(&doc.source).unwrap());
    let origin = participant(&doc, "contributor", &["a"]);
    let current = participant(&doc, "contributor", &["b"]);
    for edit in [
        json!({"op":"set_parameter","revision":1,"address":"clip:a:take:gain_db","value":-3}),
        json!({"op":"edit_automation","revision":1,"address":"clip:a:take:gain_db","action":"add","beat":0,"value":-3}),
    ] {
        let request = command(edit);
        assert!(origin.check(&doc, &request).is_err());
        current.check(&doc, &request).unwrap();
    }
}

#[test]
fn shared_curves_and_linked_axes_check_every_affected_track() {
    let mut doc = document();
    doc.source = doc.source.replace(
        "finish",
        concat!(
            "curve_source rise 1\ncurve_point rise p 0 0 linear\n",
            "curve_source own 1\ncurve_point own q 0 0 linear\n",
            "curve_instance lead rise 0 1 track:a:gain scale 0 1\n",
            "curve_instance pad own 0 1 track:b:gain scale2 0 1 link value lead\nfinish"
        ),
    );
    doc.project = Some(crate::format::parse(&doc.source).unwrap());
    let agent = participant(&doc, "contributor", &["a"]);
    let both = participant(&doc, "contributor", &["a", "b"]);
    let retarget = command(json!({"op":"edit_curves","revision":1,"changes":[
        {"action":"update_instance","id":"lead","target":"track:b:pan"}
    ]}));
    assert!(agent.check(&doc, &retarget).is_err());
    let project = doc.project.as_ref().unwrap();
    let mut candidate = project.clone();
    candidate.curves.sources[0].points[0].value = 0.5;
    assert!(agent.grant.check_delta(project, &candidate).is_err());
    both.grant.check_delta(project, &candidate).unwrap();
    let mut shared = project.clone();
    shared.curves.instances[1].link = None;
    shared.curves.instances[1].source = "rise".into();
    candidate = shared.clone();
    candidate.curves.sources[0].points[0].value = 0.5;
    assert!(agent.grant.check_delta(&shared, &candidate).is_err());
}

#[test]
fn inverses_recheck_structure_and_the_actual_note_changes() {
    let doc = document();
    let agent = participant(&doc, "contributor", &["a"]);
    let editor = participant(&doc, "editor", &[]);
    let project = doc.project.as_ref().unwrap();
    let mut changed = project.clone();
    changed.tracks[0].clips[0].notes[0].velocity = 74;
    agent.grant.check_delta(project, &changed).unwrap();
    changed.tracks[1].clips[0].notes[0].velocity = 74;
    assert!(agent.grant.check_delta(project, &changed).is_err());
    changed.tracks.reverse();
    assert!(
        grant(&doc, "editor", &["edit", "undo"])
            .unwrap()
            .check_delta(project, &changed)
            .is_err()
    );
    editor.grant.check_delta(project, &changed).unwrap();
    changed.id = "different".into();
    assert!(editor.grant.check_delta(project, &changed).is_err());
}

#[test]
fn global_history_needs_unrestricted_structure_and_undo_authority() {
    let doc = document();
    let undo = Command::Undo { revision: 1 };
    let own = command(json!({"op":"undo_change","revision":1,"actor":"actor"}));
    let contributor = participant(&doc, "contributor", &["a"]);
    contributor.check(&doc, &own).unwrap();
    assert!(contributor.check(&doc, &undo).is_err());
    let mut editor = participant(&doc, "editor", &[]);
    editor.check(&doc, &undo).unwrap();
    editor.grant = grant(&doc, "editor", &["edit", "structure"]).unwrap();
    assert!(editor.check(&doc, &undo).is_err());
    assert!(editor.check(&doc, &own).is_err());
    let scoped = participant(&doc, "owner", &["a"]);
    assert!(scoped.check(&doc, &undo).is_err());
    let other = command(json!({"op":"undo_change","revision":1,"actor":"other"}));
    assert!(contributor.check(&doc, &other).is_err());
    participant(&doc, "owner", &[]).check(&doc, &other).unwrap();
}

#[test]
fn project_ownership_does_not_grant_private_operations_or_nested_management() {
    let doc = document();
    let owner = participant(&doc, "owner", &[]);
    for request in [
        json!({"op":"get_settings"}),
        json!({"op":"open_project","revision":1,"path":"other.velto"}),
        json!({"op":"export_wav","path":"other.wav"}),
        json!({"op":"execute_action","id":"anything"}),
        json!({"op":"list_audio_devices"}),
        json!({"op":"list_plugins"}),
    ] {
        assert!(owner.check(&doc, &command(request)).is_err());
    }
    for edits in [
        json!([{"op":"set_participant","actor_id":"a","role":"owner"}]),
        json!([{"op":"bind_session","session_id":"test","actor":"Agent"}]),
        json!([{"op":"undo_change","actor":"another"}]),
        json!([{"op":"edit_track","action":"delete","track":"a"},{"op":"edit_track","action":"add"}]),
    ] {
        let batch = command(json!({"op":"transaction","revision":1,"edits":edits}));
        assert!(owner.check(&doc, &batch).is_err());
    }
}
