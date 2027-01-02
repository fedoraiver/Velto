//! In-memory authorization checks. The track group dispatch tests use a temporary document.
#[path = "track_groups.rs"]
mod track_groups;
#[path = "track_versions.rs"]
mod track_versions;
use super::*;

#[path = "drafts/tests.rs"]
mod drafts;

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

#[test]
fn hosted_freeze_requires_all_four_local_capabilities() {
    let doc = document();
    let freeze = |request| {
        command(json!({
            "op":"freeze_track","revision":1,"track":"a","request_plugin_hosts":request
        }))
    };
    let required = ["files", "structure", "edit", "plugins"];
    let full = grant(&doc, "owner", &required).unwrap();
    full.check_local(&doc, &freeze(true)).unwrap();
    for missing in required {
        let subset: Vec<_> = required.into_iter().filter(|&key| key != missing).collect();
        let restricted = grant(&doc, "owner", &subset).unwrap();
        assert_eq!(
            restricted.check_local(&doc, &freeze(true)).unwrap_err().0,
            "denied"
        );
        assert_eq!(
            restricted.check_local(&doc, &freeze(false)).is_ok(),
            missing == "plugins"
        );
    }
    let remote = participant(&doc, "owner", &[]);
    assert_eq!(remote.check(&doc, &freeze(true)).unwrap_err().0, "denied");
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

impl EditorScope {
    pub(in crate::session) fn simulated(session: &str) -> Self {
        let doc = document();
        let mut clients = Participants::default();
        clients
            .register(1, session, identity(actors::DESKTOP_ID, "owner", &[]), &doc)
            .unwrap();
        clients.editor_scope(1, session, &doc).unwrap()
    }
}

#[test]
fn editor_reconnect_distinguishes_a_new_socket_from_an_offline_regrant() {
    let doc = document();
    let mut clients = Participants::default();
    let desktop = || identity(actors::DESKTOP_ID, "owner", &[]);
    let scope = |clients: &Participants, connection| clients.editor_scope(connection, "test", &doc);
    clients.register(1, "test", desktop(), &doc).unwrap();
    let original = scope(&clients, 1).unwrap();
    clients.connections.remove(&1);
    clients.register(2, "test", desktop(), &doc).unwrap();
    assert!(scope(&clients, 2).as_ref() == Some(&original));
    assert!(clients.editor_scope(2, "other", &doc).is_none());
    clients.independent.insert(2);
    assert!(scope(&clients, 2).is_none());
    clients.independent.remove(&2);
    clients
        .register(3, "test", identity("gui", "owner", &[]), &doc)
        .unwrap();
    assert!(scope(&clients, 3).is_none());
    let mut replacement = doc.clone();
    replacement
        .project
        .as_mut()
        .unwrap()
        .id
        .push_str("_changed");
    assert!(clients.editor_scope(2, "test", &replacement).is_none());

    clients.connections.remove(&2);
    clients.update(
        actors::DESKTOP_ID,
        &Grant::new(&doc, "revoked", &[], None).unwrap(),
    );
    clients.update(
        actors::DESKTOP_ID,
        &Grant::new(&doc, "owner", &[], None).unwrap(),
    );
    clients.register(4, "test", desktop(), &doc).unwrap();
    assert!(scope(&clients, 4).unwrap() != original);
    clients.update(
        actors::DESKTOP_ID,
        &grant(&doc, "owner", &["plugins"]).unwrap(),
    );
    assert!(scope(&clients, 4).is_none());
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
    candidate.tracks[0].gain_db -= 1.;
    candidate.tracks[1].line += 1;
    grant.check_delta(project, &candidate).unwrap();
    candidate.tracks[1].gain_db -= 1.;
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
        json!({"op":"set_plugin_paths","paths_version":"test","paths":[]}),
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
    let undo = Command::Undo {
        transaction_id: None,
        revision: 1,
    };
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
        json!({"op":"set_plugin_paths","paths_version":"test","paths":[]}),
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

#[test]
fn levels_reset_requires_global_transport_access() {
    let doc: Document = serde_json::from_value(json!({
        "file":"", "source":"", "revision":1,
        "project":{"id":"demo", "id_persisted":true, "title":"Demo", "tempo":120,
            "meter":[4,4], "bars":1, "sections":[], "tracks":[]}
    }))
    .unwrap();
    let mut client = Participant {
        actor_id: "actor".into(),
        actor: String::new(),
        session_id: String::new(),
        client_id: String::new(),
        grant: grant(&doc, "owner", &["transport"]).unwrap(),
    };
    for target in [None, Some("a")] {
        let reset = command(json!({"op":"reset_levels","project":"demo","track":target}));
        client.check(&doc, &reset).unwrap();
        client.grant.tracks.insert("a".into());
        assert_eq!(client.check(&doc, &reset), Err(denied()));
        client.grant.tracks.clear();
        client.grant.capabilities.clear();
        assert_eq!(client.check(&doc, &reset), Err(denied()));
        client.grant.capabilities.insert("transport");
    }
}

#[test]
fn transport_grants_do_not_open_outputs_or_perform_live_input() {
    let doc = document();
    let mut client = participant(&doc, "owner", &[]);
    let editor = participant(&doc, "editor", &[]);
    let scoped = participant(&doc, "owner", &["a"]);
    client.grant = grant(&doc, "owner", &["transport"]).unwrap();
    for request in [
        json!({"op":"pause"}),
        json!({"op":"stop"}),
        json!({"op":"stop_sounds"}),
        json!({"op":"stop_sounds","track":"a"}),
        json!({"op":"loop","enabled":true}),
        json!({"op":"seek","beat":1.0}),
        json!({"op":"set_transport","metronome":true}),
    ] {
        let request = command(request);
        client.check(&doc, &request).unwrap();
        assert!(editor.check(&doc, &request).is_err());
        assert!(scoped.check(&doc, &request).is_err());
    }
    let play = Command::Play {};
    assert!(client.check(&doc, &play).is_err());
    let owner = participant(&doc, "owner", &[]);
    assert!(owner.check(&doc, &play).is_err());
    client.actor_id = actors::DESKTOP_ID.into();
    assert!(client.check(&doc, &play).is_err());
    client.grant = grant(&doc, "owner", &["devices"]).unwrap();
    assert!(client.check(&doc, &play).is_err());
    client.grant = grant(&doc, "owner", &["transport", "devices"]).unwrap();
    client.check(&doc, &play).unwrap();
}

#[test]
fn private_commands_require_both_the_desktop_and_the_effective_capability() {
    let doc = document();
    let owner = participant(&doc, "owner", &[]);
    let mut desktop = participant(&doc, "owner", &[]);
    desktop.actor_id = actors::DESKTOP_ID.into();
    for (request, keys) in [
        (json!({"op":"list_audio_devices"}), vec!["devices"]),
        (json!({"op":"list_midi_ports"}), vec!["devices"]),
        (
            json!({"op":"midi_recording","action":"start"}),
            vec!["devices", "edit"],
        ),
        (
            json!({"op":"audio_recording","action":"stop"}),
            vec!["devices", "edit", "files"],
        ),
        (json!({"op":"list_plugins"}), vec!["plugins"]),
        (json!({"op":"list_plugin_trust"}), vec!["plugins", "files"]),
        (
            json!({"op":"revoke_plugin_trust","id":"opaque"}),
            vec!["plugins", "files"],
        ),
        (
            json!({"op":"discover_plugins","paths_version":"v"}),
            vec!["plugins", "files"],
        ),
        (
            json!({"op":"place_plugin_editor","revision":1,"instance":"i","generation":1,"surface":null}),
            vec!["plugins"],
        ),
        (
            json!({"op":"set_plugin_paths","paths_version":"test","paths":[]}),
            vec!["plugins", "files"],
        ),
        (
            json!({"op":"control_plugin_host","revision":1,"instance":"i","action":"save_state"}),
            vec!["plugins", "edit"],
        ),
        (json!({"op":"export_wav","path":"mix.wav"}), vec!["files"]),
    ] {
        let command = command(request);
        assert!(owner.check(&doc, &command).is_err());
        desktop.grant = grant(&doc, "owner", &keys).unwrap();
        desktop.check(&doc, &command).unwrap();
        for missing in &keys {
            let reduced = keys
                .iter()
                .copied()
                .filter(|key| key != missing)
                .collect::<Vec<_>>();
            desktop.grant = grant(&doc, "owner", &reduced).unwrap();
            assert!(desktop.check(&doc, &command).is_err());
        }
    }
    desktop.grant = Grant::new(&doc, "viewer", &[], None).unwrap();
    desktop.check(&doc, &Command::GetSettings {}).unwrap();
    desktop
        .check(&doc, &Command::ListActions { origin: None })
        .unwrap();
    desktop.grant = Grant::new(&doc, "revoked", &[], None).unwrap();
    assert!(desktop.check(&doc, &Command::GetSettings {}).is_err());
}

#[test]
fn saving_the_bound_package_requires_global_files_and_edit() {
    let doc = document();
    let mut client = participant(&doc, "owner", &["a"]);
    let save = Command::SavePackage {
        message: None,
        revision: 1,
    };
    assert!(client.check(&doc, &save).is_err());
    for keys in [&["edit"], &["files"]] {
        client.grant = grant(&doc, "owner", keys).unwrap();
        assert!(client.check(&doc, &save).is_err());
    }
    client.grant = grant(&doc, "owner", &["edit", "files"]).unwrap();
    client.check(&doc, &save).unwrap();
    assert!(client.check(&doc, &Command::ListBackups {}).is_err());
    assert!(
        client
            .check(
                &doc,
                &command(json!({"op":"set_participant","actor_id":"one","role":"viewer"}))
            )
            .is_err()
    );
}

#[test]
fn private_plugin_edits_cannot_be_laundered_through_proposals_or_batches() {
    let doc = document();
    let owner = participant(&doc, "owner", &[]);
    let mut desktop = participant(&doc, "owner", &[]);
    desktop.actor_id = actors::DESKTOP_ID.into();
    let edit = json!({"op":"set_parameter","address":"plugin:i:p","value":0.4});
    for op in ["transaction", "merge_transaction", "preview_transaction"] {
        let request = command(json!({"op":op,"revision":1,"edits":[edit]}));
        assert!(owner.check(&doc, &request).is_err());
        desktop.check(&doc, &request).unwrap();
        let mut limited = participant(&doc, "editor", &[]);
        limited.actor_id = actors::DESKTOP_ID.into();
        assert!(limited.check(&doc, &request).is_err());
    }
    let proposal =
        command(json!({"op":"propose_transaction","revision":1,"title":"Adjust","edits":[edit]}));
    assert!(desktop.check(&doc, &proposal).is_err());
}

#[test]
fn score_files_check_the_same_global_grants_for_commands_and_builtin_actions() {
    let doc = document();
    let runtime = crate::session::automation::Runtime::default();
    let remote = participant(&doc, "owner", &[]);
    let mut desktop = participant(&doc, "owner", &[]);
    desktop.actor_id = actors::DESKTOP_ID.into();
    for (op, args) in [
        ("preview_music_xml", json!({"path":"part.xml"})),
        (
            "import_music_xml",
            json!({"path":"part.xml","fingerprint":"a".repeat(64)}),
        ),
        ("export_music_xml", json!({"path":"copy.xml"})),
        (
            "export_score_print",
            json!({"path":"score.html","track":"a"}),
        ),
    ] {
        let info = runtime.describe(&format!("velto.{op}"), false).unwrap();
        assert_eq!(info["handler"], op);
        let edit = crate::model::command(op, args.clone()).unwrap();
        let mut direct = edit.clone();
        direct["revision"] = json!(doc.revision);
        let direct = command(direct);
        assert!(remote.check_draft_command(&doc, &direct).is_err());
        let leaf = desktop
            .grant
            .action_command(&info, Some(&args), doc.revision)
            .unwrap()
            .unwrap();
        assert!(remote.check(&doc, &leaf).is_err());
        assert!(
            desktop
                .grant
                .action_command(&info, Some(&json!({"op":"get"})), 1)
                .is_err()
        );
        for (caps, allow_file, allow_import) in [
            (&["edit", "structure"][..], false, false),
            (&["files"][..], true, false),
            (&["files", "edit"][..], true, false),
            (&["files", "structure"][..], true, false),
            (&["files", "edit", "structure"][..], true, true),
        ] {
            desktop.grant = grant(&doc, "owner", caps).unwrap();
            let allowed = if op == "import_music_xml" {
                allow_import
            } else {
                allow_file
            };
            for cmd in [&direct, &leaf] {
                assert_eq!(desktop.check(&doc, cmd).is_ok(), allowed, "{op} {caps:?}");
                assert_eq!(desktop.check_draft_command(&doc, cmd).is_ok(), allowed);
            }
        }
        for wrapper in [
            "transaction",
            "preview_transaction",
            "merge_transaction",
            "propose_transaction",
        ] {
            let mut batch = json!({"op":wrapper,"revision":1,"edits":[edit]});
            if wrapper == "propose_transaction" {
                batch["title"] = json!("Score");
            }
            assert!(desktop.check(&doc, &command(batch)).is_err());
        }
        desktop.grant = Grant::new(&doc, "owner", &["a".into()], None).unwrap();
        assert!(desktop.check(&doc, &leaf).is_err());
    }
}

#[test]
fn builtins_resolve_their_real_command_and_scripts_need_full_authority() {
    let doc = document();
    let limited = grant(&doc, "owner", &["transport"]).unwrap();
    let full = participant(&doc, "owner", &[]);
    let script = json!({"kind":"script","handler":"python"});
    assert!(limited.action_command(&script, None, 1).is_err());
    assert!(
        full.grant
            .action_command(&script, None, 1)
            .unwrap()
            .is_none()
    );
    let info = json!({"kind":"builtin","handler":"transaction","inputSchema":{"properties":{"revision":{}}}});
    let args = json!({"edits":[{"op":"set_track","track":"b","gain":-4}]});
    let inner = limited
        .action_command(&info, Some(&args), 1)
        .unwrap()
        .unwrap();
    assert!(matches!(inner, Command::Transaction { revision: 1, .. }));
    let writer = participant(&doc, "contributor", &["a"]);
    assert!(writer.check(&doc, &inner).is_err());
    assert!(
        limited
            .action_command(&info, Some(&json!({"op":"play"})), 1)
            .is_err()
    );
}

#[test]
fn failed_reconciliation_remembers_removed_ids_across_recreation() {
    let mut clients = Participants::default();
    let original = document().project.unwrap();
    let mut removed = original.clone();
    removed.tracks.remove(0);
    clients.reconciled(&removed, Err(denied()));
    assert!(clients.reconciliation_failed);
    let retry = clients.reconciliation_scope(&original);
    assert_eq!(retry.tracks.len(), 1);
    assert_eq!(retry.tracks[0].id, "b");
    clients.reconciled(&retry, Ok(()));
    assert!(!clients.reconciliation_failed);
    assert_eq!(clients.reconciliation_scope(&original).tracks.len(), 2);
}

#[test]
fn inverse_text_rows_check_all_owners_even_when_parsed_values_match() {
    let doc = document();
    let limited = participant(&doc, "contributor", &["a"]).grant;
    let editor = participant(&doc, "editor", &[]).grant;
    let mut owners = BTreeSet::from(["a".to_owned()]);
    limited.check_text_scope(&owners, false).unwrap();
    assert!(limited.check_text_scope(&owners, true).is_err());
    owners.insert("b".to_owned());
    assert!(limited.check_text_scope(&owners, false).is_err());
    editor.check_text_scope(&owners, true).unwrap();
}

#[test]
fn instance_key_maps_require_plugins_for_direct_nested_and_inverse_changes() {
    let doc = document();
    let editor = participant(&doc, "editor", &[]);
    let owner = participant(&doc, "owner", &[]);
    let mut edit = json!({"op":"set_key_map","track":"a","map":{"keys":[]}});
    editor.grant.check_edits(&doc, &[edit.clone()]).unwrap();
    edit["instance"] = json!("p");
    assert!(editor.grant.check_edits(&doc, &[edit.clone()]).is_err());
    edit["revision"] = json!(1);
    let command = command(edit);
    assert!(editor.check(&doc, &command).is_err());
    owner.check(&doc, &command).unwrap();
    let before = doc.project.unwrap();
    let mut after = before.clone();
    after.tracks[0]
        .key_maps
        .instances
        .entry("p".into())
        .or_default();
    assert!(editor.grant.check_delta(&before, &after).is_err());
    owner.grant.check_delta(&before, &after).unwrap();
}

#[test]
fn scoped_mute_cannot_implicitly_remove_global_solo() {
    let mut doc = document();
    doc.source = doc
        .source
        .replace("clip one", "mute true\nsolo true\nclip one");
    doc.project = Some(crate::format::parse(&doc.source).unwrap());
    let limited = participant(&doc, "editor", &["a"]);
    for leaf in [
        json!({"op":"set_track","track":"a","mute":false}),
        json!({"op":"set_parameter","address":"track:a:mute","value":false}),
    ] {
        assert!(limited.grant.check_edits(&doc, &[leaf]).is_err());
    }
    let mut doc = document();
    doc.project.as_mut().unwrap().tracks[0].solo = true;
    let local = participant(&doc, "contributor", &["a"]);
    let owner = participant(&doc, "owner", &[]);
    for mut leaf in [
        json!({"op":"set_track","track":"a","mute":true}),
        json!({"op":"set_parameter","address":"track:a:mute","value":true}),
    ] {
        let batch = command(json!({"op":"transaction","revision":1,"edits":[leaf]}));
        leaf["revision"] = json!(1);
        for cmd in [command(leaf), batch] {
            assert!(local.check(&doc, &cmd).is_err());
            owner.check(&doc, &cmd).unwrap();
        }
    }
}

#[test]
fn transient_pages_require_current_global_desktop_files_even_through_actions() {
    let doc = document();
    let arguments = json!({"clip_uid":"a:one","threshold_dbfs":-24,"media_generation":7});
    let action = crate::session::automation::Runtime::default()
        .describe("velto.read_media_transients", true)
        .unwrap();
    let direct = command(json!({"op":"read_media_transients","revision":doc.revision,
        "clip_uid":"a:one","threshold_dbfs":-24,"media_generation":7}));
    for (actor, tracks, capabilities, allowed) in [
        (actors::DESKTOP_ID, vec![], vec!["files"], true),
        (actors::DESKTOP_ID, vec![], vec![], false),
        (actors::DESKTOP_ID, vec!["a"], vec!["files"], false),
        ("remote", vec![], vec!["files", "edit"], false),
    ] {
        let mut owner = identity(actor, "owner", &tracks);
        owner.capabilities = Some(capabilities.into_iter().map(str::to_owned).collect());
        let mut clients = Participants::default();
        clients.register(1, "test", owner, &doc).unwrap();
        let client = &clients.connections[&1];
        let inner = client
            .grant
            .action_command(&action, Some(&arguments), doc.revision)
            .unwrap()
            .unwrap();
        for request in [&direct, &inner] {
            assert_eq!(client.check(&doc, request).is_ok(), allowed);
            assert_eq!(client.check_draft_command(&doc, request).is_ok(), allowed);
        }
    }
}

#[test]
fn chain_presets_restricted_participants_cannot_use_the_desktop_library_or_write_state() {
    use crate::{reload::Watcher, session::managed::Managed, settings::SettingsStore};
    use std::fs;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("project.velto");
    let text = "velto 1 id synthetic\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\ntrack a \"A\"\ninsert slot 0\nend\nplugin_device fx a slot clap org.test.Fx - on\nfinish";
    fs::write(&path, text).unwrap();
    let mut s = Session::empty(
        path.clone(),
        SettingsStore::passive(root.join("unused.json")),
        Watcher::passive(),
    );
    s.doc.source = text.into();
    s.doc.project = Some(crate::format::parse(text).unwrap());
    s.managed = Some(Managed::for_track_group_tests(path.clone()));
    s.desktop_connection = Some(1);
    for (id, actor) in [
        (1, identity(actors::DESKTOP_ID, "owner", &[])),
        (2, identity("limited", "contributor", &["a"])),
        (3, identity("other", "owner", &[])),
    ] {
        s.participants
            .register(id, "groups", actor, &s.doc)
            .unwrap();
    }
    let revision = s.doc.revision;
    for (op, args) in [
        ("list_chain_presets", json!({})),
        (
            "save_chain_preset",
            json!({"track":"a","name":"Restricted","revision":revision}),
        ),
        (
            "preview_chain_preset",
            json!({"track":"a","preset":"a".repeat(64),"revision":revision}),
        ),
        (
            "apply_chain_preset",
            json!({"track":"a","preset":"a".repeat(64),"revision":revision,"confirmation":"stale"}),
        ),
    ] {
        let direct = crate::model::command(op, args.clone()).unwrap();
        let action = json!({"op":"execute_action","id":format!("velto.{op}"),"arguments":args});
        for body in [direct, action] {
            let leaf = command(body.clone());
            s.check_participant(1, &leaf).unwrap();
            for id in [2, 3] {
                let err = s
                    .dispatch_scoped(id, command(body.clone()), "client", false, false)
                    .unwrap_err();
                assert_eq!(err.0, "denied", "{body}");
            }
            for missing in ["plugins", "files", "structure", "edit"] {
                let grant = &mut s.participants.connections.get_mut(&1).unwrap().grant;
                grant.capabilities.remove(missing);
                assert_eq!(
                    s.check_participant(1, &leaf).is_err(),
                    matches!(missing, "plugins" | "files") || op == "apply_chain_preset"
                );
                s.participants
                    .connections
                    .get_mut(&1)
                    .unwrap()
                    .grant
                    .capabilities
                    .insert(missing);
            }
        }
    }
    assert_eq!(s.doc.revision, revision);
    assert_eq!(s.doc.source, text);
    assert_eq!(fs::read_to_string(path).unwrap(), text);
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    assert!(s.undo.is_empty() && s.redo.is_empty() && s.plugins.index.is_empty());
}

#[test]
fn batch_relink_desktop_grant_replacement_and_draft_switch_never_revive_a_ticket() {
    use crate::{reload::Watcher, session::managed::Managed, settings::SettingsStore};
    use std::fs;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("project.velto");
    let folder = root.join("found");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("missing.wav"), b"marker").unwrap();
    let source = "velto 1 id synthetic\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 2\nmedia a \"missing.wav\" 1\ntrack a \"A\"\nend\nfinish";
    fs::write(&path, source).unwrap();
    let mut s = Session::empty(
        path.clone(),
        SettingsStore::passive(root.join("unused.json")),
        Watcher::passive(),
    );
    s.external(Ok(source.into()));
    s.allow_media_dirs(vec![folder.clone()]).unwrap();
    s.managed = Some(Managed::for_track_group_tests(path.clone()));
    s.package_path = Some(root.join("synthetic.veltopack"));
    s.connection = Some(17);
    s.desktop_connection = Some(17);
    s.actor_id = actors::DESKTOP_ID.into();
    s.participants
        .register(
            17,
            "groups",
            identity(actors::DESKTOP_ID, "owner", &[]),
            &s.doc,
        )
        .unwrap();
    let rev = s.doc.revision;
    let start = command(json!({"op":"preview_media_relink", "revision":rev, "directory":folder}));
    let apply = command(
        json!({"op":"apply_media_relink", "revision":rev,"preview_id":"ticket","choices":{"a":1}}),
    );
    let files = grant(&s.doc, "owner", &["files"]).unwrap();
    let full = grant(&s.doc, "owner", &["files", "edit", "structure"]).unwrap();
    let revoked = Grant::new(&s.doc, "revoked", &[], None).unwrap();
    assert!(files.check_local(&s.doc, &start).is_ok());
    assert!(files.check_local(&s.doc, &apply).is_err());
    assert!(full.check_local(&s.doc, &apply).is_ok());
    assert!(
        participant(&s.doc, "owner", &[])
            .check(&s.doc, &start)
            .is_err()
    );
    for switch in [false, true] {
        let reply = s
            .preview_media_relink(rev, folder.to_str().unwrap())
            .unwrap();
        let id = reply["preview_id"].as_str().unwrap();
        assert_eq!(s.relink_preview_id(), Some(id));
        let mut page = reply.clone();
        while page["state"] == "searching" {
            std::thread::yield_now();
            page = s.poll_media_relink(id).unwrap();
        }
        assert_eq!(page["items"][0]["candidates"], json!([1]));
        if switch {
            s.use_independent(17, true);
            assert!(s.relink_preview_id().is_none());
            s.use_independent(17, false);
        } else {
            // Exercise the epoch guard even if a cancellation notification was missed.
            s.participants.update(actors::DESKTOP_ID, &revoked);
            assert!(s.relink_preview_id().is_none());
            assert!(s.check_participant(17, &start).is_err());
            s.participants.update(actors::DESKTOP_ID, &full);
        }
        assert!(s.relink_preview_id().is_none());
        assert!(s.poll_media_relink(id).is_err());
        assert!(
            s.apply_media_relink(rev, id, BTreeMap::from([("a".into(), 1)]))
                .is_err()
        );
    }
    assert_eq!(s.doc.revision, rev);
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    assert!(s.undo.is_empty() && s.redo.is_empty());
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
}

#[test]
fn parameter_macros_check_mapped_group_members_solo_and_desktop_grants() {
    let mut doc = document();
    doc.source = doc
        .source
        .replace("track b \"B\"", "track b \"B\"\nsolo true")
        .replace(
            "finish",
            &format!(
                "track_group pair active gain,mute a b\n\
            parameter_macro level 0 \"Level\"\nmacro_target level track:a:gain -12 0 forward\n\
            parameter_macro cut 0 \"Cut\"\nmacro_target cut track:a:mute 0 1 reverse\n\
            parameter_macro pan 0 \"Pan\"\nmacro_target pan track:a:pan -1 1 forward\n\
            parameter_macro fx 0 \"Effect\"\nmacro_target fx plugin:fx:level 0 1 forward {0}\n\
            plugin_state fx mock_state 1 sha256:1:{0}\nfinish",
                "a".repeat(64)
            ),
        );
    doc.project = Some(crate::format::parse(&doc.source).unwrap());
    let one = participant(&doc, "contributor", &["a"]);
    let pair = participant(&doc, "contributor", &["a", "b"]);
    let global = participant(&doc, "editor", &[]);
    let owner = participant(&doc, "owner", &[]);
    let write = |id: &str, position: f64| json!({"op":"set_parameter","address":format!("macro:{id}"),"value":position});
    let check = |caller: &Participant, edit: Value, ok: bool| {
        let mut direct = edit.clone();
        direct["revision"] = json!(1);
        for body in [
            direct,
            json!({"op":"transaction","revision":1,"edits":[edit]}),
            json!({"op":"preview_transaction","revision":1,"edits":[edit]}),
        ] {
            let result = caller.check(&doc, &command(body.clone()));
            if ok {
                result.unwrap()
            } else {
                assert_eq!(result.unwrap_err().0, "denied", "{body}");
            }
        }
    };
    check(&one, write("level", 0.25), false);
    check(&one, write("pan", 0.25), true);
    check(&pair, write("level", 0.25), true);
    check(&pair, write("cut", 0.), false);
    check(&pair, write("cut", 1.), true);
    check(&global, write("cut", 0.), true);
    check(&owner, write("fx", 0.5), false);
    let rename = json!({"op":"edit_parameter_macro","change":{"action":"rename","id":"level","name":"Gain"}});
    check(&pair, rename.clone(), false);
    check(&global, rename, true);
    let delete = json!({"op":"edit_parameter_macro","change":{"action":"delete","id":"fx"}});
    check(&owner, delete, false);
    let mut without_fx = doc.project.clone().unwrap();
    without_fx.parameter_macros.pop();
    assert!(
        global
            .grant
            .check_delta(doc.project.as_ref().unwrap(), &without_fx)
            .is_err()
    );
}

#[test]
fn modulation_and_vca_recheck_global_writes_and_scoped_history() {
    let mut doc = document();
    let patch = json!({"nodes":[{"id":"osc","source":{"kind":"lfo","waveform":"sine",
        "rate_hz":1,"phase":0,"amplitude":1}}],
        "connections":[{"id":"wire","source":"osc","target":"track:b:pan","depth":0.5,
            "inverted":false,"bypass":false}]});
    doc.source = doc.source.replace(
        "finish",
        &format!(
            "modulation {patch}\nvca g \"Kit\" -4 active live\nmember a\nmember b\nend\nfinish"
        ),
    );
    doc.project = Some(crate::format::parse(&doc.source).unwrap());
    let editor = participant(&doc, "editor", &[]);
    let scoped = participant(&doc, "editor", &["a"]);
    let both = participant(&doc, "editor", &["a", "b"]);
    let viewer = participant(&doc, "viewer", &[]);
    let runtime = crate::session::automation::Runtime::default();
    for op in ["edit_vca", "edit_modulation"] {
        let info = runtime.describe(&format!("velto.{op}"), false).unwrap();
        assert_eq!(info["permissions"], json!(["project.write"]));
        assert_eq!(info["undo"], "single");
        assert!(info["inputSchema"]["properties"]["revision"].is_object());
    }
    for mut row in [
        json!({"op":"edit_modulation","modulation":patch}),
        json!({"op":"edit_vca","id":"g","action":"delete"}),
        json!({"op":"set_parameter","address":"vca:g:gain","value":-7}),
        json!({"op":"set_parameter","address":"modulator:osc:rate_hz","value":2}),
        json!({"op":"set_parameter","address":"modulation:wire:bypass","value":true}),
        json!({"op":"edit_automation","address":"vca:g:gain","action":"add","beat":0,"value":1}),
    ] {
        for wrapper in ["transaction", "preview_transaction", "propose_transaction"] {
            let body = json!({"op":wrapper,"revision":1,"edits":[row]});
            if wrapper == "propose_transaction" {
                assert!(scoped.grant.check_edits(&doc, &[row.clone()]).is_err());
                continue;
            }
            let cmd = command(body);
            editor.check(&doc, &cmd).unwrap();
            assert!(scoped.check(&doc, &cmd).is_err());
        }
        row["revision"] = 1.into();
        let cmd = command(row);
        editor.check(&doc, &cmd).unwrap();
        for denied in [&scoped, &both, &viewer] {
            assert!(denied.check(&doc, &cmd).is_err());
        }
    }
    let project = doc.project.as_ref().unwrap();
    for address in [
        "vca:g:gain",
        "modulator:osc:rate_hz",
        "modulation:wire:bypass",
    ] {
        viewer
            .check(
                &doc,
                &command(json!({"op":"get_parameter","address":address})),
            )
            .unwrap();
        viewer
            .check(
                &doc,
                &command(json!({"op":"query","entity":"parameters","filter":{"address":address}})),
            )
            .unwrap();
    }
    for candidate in [
        doc.source.replace("-4 active", "-7 active"),
        doc.source.replace("member b\n", ""),
        doc.source.replace("track:b:pan", "track:a:pan"),
        doc.source.replace("\"bypass\":false", "\"bypass\":true"),
    ] {
        let after = crate::format::parse_with_id(&candidate, &project.id).unwrap();
        editor.grant.check_delta(project, &after).unwrap();
        assert!(scoped.grant.check_delta(project, &after).is_err());
    }
    let shifted = crate::format::parse_with_id(
        &doc.source.replace("track a", "// annotation\ntrack a"),
        &project.id,
    )
    .unwrap();
    scoped.grant.check_delta(project, &shifted).unwrap();
}

#[test]
fn midi_chain_scope_covers_actions_transactions_and_inverse_edits() {
    let doc = document();
    let writer = participant(&doc, "contributor", &["a"]);
    let viewer = participant(&doc, "viewer", &[]);
    let runtime = crate::session::automation::Runtime::default();
    let info = runtime.describe("velto.set_midi_chain", true).unwrap();
    assert_eq!(info["permissions"], json!(["project.write"]));
    assert_eq!(info["undo"], "single");
    for track in ["a", "b"] {
        let args = json!({"track":track,"processors":[]});
        let request = writer
            .grant
            .action_command(&info, Some(&args), 1)
            .unwrap()
            .unwrap();
        assert!(matches!(request, Command::SetMidiChain { revision: 1, .. }));
        assert_eq!(writer.check(&doc, &request).is_ok(), track == "a");
        assert!(viewer.check(&doc, &request).is_err());
        let leaf = crate::model::command("set_midi_chain", args).unwrap();
        for op in ["preview_transaction", "transaction", "propose_transaction"] {
            let mut batch = json!({"op":op,"revision":1,"edits":[leaf]});
            if op == "propose_transaction" {
                batch["title"] = json!("Chain");
            }
            let batch = command(batch);
            assert_eq!(writer.check(&doc, &batch).is_ok(), track == "a", "{op}");
        }
    }
    let before = doc.project.as_ref().unwrap();
    let mut after = before.clone();
    after.tracks[1].midi_chain = serde_json::from_value(json!([
        {"id":"x","operation":{"kind":"transpose","semitones":5}}
    ]))
    .unwrap();
    assert!(writer.grant.check_delta(before, &after).is_err());
    assert!(
        participant(&doc, "editor", &[])
            .grant
            .check_delta(before, &after)
            .is_ok()
    );
}

#[test]
fn midi_console_requires_global_desktop_device_and_edit_grants() {
    let doc = document();
    let leaf = json!({"op":"midi_console","action":"connect","input":"in",
        "output":"out","protocol":"mackie_control"});
    let cmd = command(leaf.clone());
    let mut owner = participant(&doc, "owner", &[]);
    assert!(owner.check(&doc, &cmd).is_err());
    owner.actor_id = actors::DESKTOP_ID.into();
    for caps in [vec!["edit"], vec!["devices"], vec!["edit", "devices"]] {
        owner.grant = grant(&doc, "owner", &caps).unwrap();
        assert_eq!(owner.check(&doc, &cmd).is_ok(), caps.len() == 2);
        assert_eq!(
            owner.check_draft_command(&doc, &cmd).is_ok(),
            caps.len() == 2
        );
    }
    assert!(owner.grant.check_edits(&doc, &[leaf]).is_err());
    owner.grant.tracks.insert("a".into());
    assert!(owner.check(&doc, &cmd).is_err());
    let runtime = crate::session::automation::Runtime::default();
    for mcp in [false, true] {
        assert!(runtime.describe("velto.midi_console", mcp).is_err());
    }
}
