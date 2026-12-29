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

fn writer(doc: &Document) -> Participants {
    let mut clients = Participants::default();
    clients.bind(1, "test", "Agent").unwrap();
    clients
        .connections
        .get_mut(&1)
        .unwrap()
        .grant(doc, "write", &["a".into()])
        .unwrap();
    clients
}

#[test]
fn display_names_and_reused_sockets_cannot_reclaim_grants() {
    let doc = document();
    let mut clients = Participants::default();
    for probe in [Command::Describe {}, Command::Status {}] {
        clients.check(1, &doc, &probe).unwrap();
    }
    assert!(clients.check(1, &doc, &Command::Get {}).is_err());
    assert!(clients.bind(1, "test", "  ").is_err());
    let first = clients.bind(1, "test", "Agent").unwrap().actor_id.clone();
    assert!(clients.bind(1, "other", "Agent").is_err());
    clients
        .connections
        .get_mut(&1)
        .unwrap()
        .grant(&doc, "write", &["a".into()])
        .unwrap();
    let second = clients.bind(2, "test", "Agent").unwrap();
    assert_ne!(second.actor_id, first);
    assert_eq!(
        second.view(&doc),
        json!({
            "actor_id":second.actor_id, "actor":"Agent", "session_id":"test",
            "project":"test.velto", "role":"read", "tracks":[], "following":false
        })
    );
    let write = command(json!({"op":"set_track","revision":1,"track":"a","gain":-4}));
    clients.check(1, &doc, &write).unwrap();
    clients.check(2, &doc, &Command::Get {}).unwrap();
    for read in [
        json!({"op":"get_context"}),
        json!({"op":"select","track":"b"}),
        json!({"op":"sync","since":1}),
        json!({"op":"query","entity":"notes"}),
        json!({"op":"list_changes"}),
        json!({"op":"list_proposals"}),
    ] {
        clients.check(2, &doc, &command(read)).unwrap();
    }
    assert!(clients.check(2, &doc, &write).is_err());
    clients.connections.remove(&1);
    assert_eq!(clients.len(), 1);
    assert_ne!(clients.bind(1, "test", "Agent").unwrap().actor_id, first);
    assert!(clients.check(1, &doc, &write).is_err());
}

#[test]
fn grants_are_atomic_and_proposals_recheck_current_authority() {
    let mut doc = document();
    let mut clients = writer(&doc);
    let agent = clients.connections.get_mut(&1).unwrap();
    for (role, tracks) in [
        ("owner", vec![]),
        ("write", vec![]),
        ("write", vec!["b".into(), "unknown".into()]),
        ("propose", vec!["a".into(), "a".into()]),
    ] {
        assert!(agent.grant(&doc, role, &tracks).is_err());
    }
    assert_eq!(agent.view(&doc)["tracks"], json!(["a"]));
    let edits = vec![json!({"op":"set_track","track":"b","gain":-6})];
    assert!(agent.check_edits(&doc, &edits).is_err());
    agent.grant(&doc, "propose", &[]).unwrap();
    let propose =
        command(json!({"op":"propose_transaction","revision":1,"title":"Gain","edits":edits}));
    let preview = command(json!({"op":"preview_transaction","revision":1,"edits":edits}));
    let commit = command(json!({"op":"transaction","revision":1,"edits":edits}));
    clients.check(1, &doc, &propose).unwrap();
    clients.check(1, &doc, &preview).unwrap();
    assert!(clients.check(1, &doc, &commit).is_err());
    let agent = clients.connections.get_mut(&1).unwrap();
    agent.grant(&doc, "propose", &["a".into()]).unwrap();
    assert!(agent.check_edits(&doc, &edits).is_err());
    agent.grant(&doc, "write", &["b".into()]).unwrap();
    agent.check_edits(&doc, &edits).unwrap();
    doc.project.as_mut().unwrap().id = "replacement".into();
    assert!(agent.check_edits(&doc, &edits).is_err());
    doc.error = Some("Invalid source".into());
    agent.grant(&doc, "read", &[]).unwrap();
    assert!(agent.check_edits(&doc, &edits).is_err());
    assert!(clients.check(1, &doc, &propose).is_err());
}

#[test]
fn recreating_a_track_does_not_restore_write_proposal_or_undo_access() {
    let mut doc = document();
    let mut clients = writer(&doc);
    let agent = clients.connections.get_mut(&1).unwrap();
    agent
        .grant(&doc, "write", &["a".into(), "b".into()])
        .unwrap();
    let edits = [json!({"op":"set_track","track":"a","gain":-6})];
    let addresses = [String::from("track:b:pan"), String::from("track:a:gain")];
    agent.check_edits(&doc, &edits).unwrap();
    agent
        .check_inverse_scope(&doc, &agent.actor_id, addresses.iter())
        .unwrap();

    let project = doc.project.as_mut().unwrap();
    let removed = project.tracks.remove(0);
    clients.reconcile(project);
    project.tracks.push(removed);
    clients.reconcile(project);

    let agent = &clients.connections[&1];
    assert_eq!(agent.view(&doc)["tracks"], json!(["b"]));
    assert!(agent.check_edits(&doc, &edits).is_err());
    assert!(
        agent
            .check_inverse_scope(&doc, &agent.actor_id, addresses.iter())
            .is_err()
    );
    agent
        .check_inverse_scope(&doc, &agent.actor_id, addresses[..1].iter())
        .unwrap();
    let write =
        |track: &str| command(json!({"op":"set_track","revision":1,"track":track,"gain":-4}));
    assert!(clients.check(1, &doc, &write("a")).is_err());
    clients.check(1, &doc, &write("b")).unwrap();
}

#[test]
fn losing_the_last_track_downgrades_scoped_grants_and_preserves_bindings() {
    let mut doc = document();
    let mut clients = writer(&doc);
    for (connection, tracks) in [(2, vec!["a".into()]), (3, vec![])] {
        clients.bind(connection, "test", "Agent").unwrap();
        clients
            .connections
            .get_mut(&connection)
            .unwrap()
            .grant(&doc, "propose", &tracks)
            .unwrap();
    }
    let agent = clients.connections.get_mut(&1).unwrap();
    agent.following = true;
    let actor = agent.actor_id.clone();
    let project = doc.project.as_mut().unwrap();
    project.tracks.remove(0);
    clients.reconcile(project);

    let edits = [json!({"op":"set_track","track":"b","gain":-6})];
    for connection in [1, 2] {
        let agent = &clients.connections[&connection];
        assert_eq!(agent.view(&doc)["role"], "read");
        assert!(agent.tracks.is_empty());
        assert!(agent.project_id.is_none());
        assert!(agent.check_edits(&doc, &edits).is_err());
        clients.check(connection, &doc, &Command::Get {}).unwrap();
    }
    assert_eq!(clients.connections[&1].actor_id, actor);
    assert!(clients.connections[&1].following);
    clients.connections[&3].check_edits(&doc, &edits).unwrap();
}

#[test]
fn returning_to_a_project_does_not_restore_grants() {
    let mut doc = document();
    let mut clients = writer(&doc);
    clients.bind(2, "test", "Agent").unwrap();
    clients
        .connections
        .get_mut(&2)
        .unwrap()
        .grant(&doc, "propose", &[])
        .unwrap();
    let project = doc.project.as_mut().unwrap();
    let original = std::mem::replace(&mut project.id, "replacement".into());
    clients.reconcile(project);
    project.id = original;
    clients.reconcile(project);

    let edits = [json!({"op":"set_track","track":"a","gain":-6})];
    for agent in clients.connections.values() {
        assert_eq!(agent.view(&doc)["role"], "read");
        assert!(agent.tracks.is_empty());
        assert!(agent.project_id.is_none());
        assert!(agent.check_edits(&doc, &edits).is_err());
    }
}

#[test]
fn pattern_scope_includes_inactive_placements_but_instances_detach() {
    let mut doc = document();
    let mut clients = writer(&doc);
    let mut note = json!({"op":"edit_note","revision":1,"action":"update",
        "track":"a","clip":"one","index":0,"velocity":70});
    clients.check(1, &doc, &command(note.clone())).unwrap();
    note["scope"] = json!("pattern");
    let pattern = command(note.clone());
    assert!(clients.check(1, &doc, &pattern).is_err());
    let other = &mut doc.project.as_mut().unwrap().tracks[1];
    other.frozen_clips = std::mem::take(&mut other.clips);
    assert!(clients.check(1, &doc, &pattern).is_err());
    clients
        .connections
        .get_mut(&1)
        .unwrap()
        .grant(&doc, "write", &["a".into(), "b".into()])
        .unwrap();
    clients.check(1, &doc, &pattern).unwrap();
    note["scope"] = json!("unknown");
    assert!(clients.check(1, &doc, &command(note)).is_err());
}

#[test]
fn every_batch_checks_every_leaf_and_rejects_nested_wrappers() {
    let doc = document();
    let clients = writer(&doc);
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
        if op == "merge_transaction" {
            batch["preview"] = json!(false);
        }
        clients.check(1, &doc, &command(batch.clone())).unwrap();
        for leaf in [
            json!({"op":"set_track","track":"b","gain":-6}),
            json!({"op":"set_track","track":"a","revision":1,"gain":-6}),
            json!({"op":"set_parameter","address":"track:b:gain","value":-6}),
            json!({"op":"set_parameter","address":"plugin:x:gain","value":0}),
            json!({"op":"set_tempo","tempo":90}),
            json!({"op":"edit_track","track":"a","action":"update","output":"b"}),
            json!({"op":"edit_track","track":"a","action":"delete"}),
            json!({"op":"edit_note","track":"a","action":"delete","clip":"one","scope":"pattern","index":0}),
            json!({"op":op,"edits":[local]}),
            json!({"op":"execute_action","id":"anything"}),
            json!({"op":"set_track","track":"a","gain":-6,"unexpected":true}),
            Value::Null,
        ] {
            batch["edits"][1] = leaf;
            assert!(
                clients.check(1, &doc, &command(batch.clone())).is_err(),
                "{batch}"
            );
        }
    }
}

#[test]
fn a_writer_has_no_desktop_or_global_privileges() {
    let doc = document();
    let clients = writer(&doc);
    for request in [
        json!({"op":"sync","view":{}}),
        json!({"op":"query","entity":"parameters"}),
        json!({"op":"get_parameter","address":"plugin:x:p"}),
        json!({"op":"set_track","revision":1,"track":"a","solo":true}),
        json!({"op":"edit_track","revision":1,"action":"update","track":"a","position":1}),
        json!({"op":"execute_action","id":"anything"}),
        json!({"op":"undo","revision":1}),
        json!({"op":"apply","revision":1,"source":""}),
        json!({"op":"open_project","revision":1,"path":"other.velto"}),
        json!({"op":"export_wav","path":"file.wav"}),
        json!({"op":"list_audio_devices"}),
        json!({"op":"list_plugins"}),
    ] {
        assert_eq!(
            clients.check(1, &doc, &command(request)).unwrap_err().0,
            "denied"
        );
    }
}
