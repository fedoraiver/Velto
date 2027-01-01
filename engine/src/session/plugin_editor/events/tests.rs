use super::*;
use crate::session::plugin_editor::Launch;
use velto_protocol::editor_surface::ScaleStatus;

fn watch(now: Instant) -> Watch {
    Watch {
        connection: 7,
        project_id: "project".into(),
        epoch: 0,
        revision: 42,
        instance: "fx".into(),
        generation: Some(9),
        ticket: Some(Ticket {
            external: false,
            connection: 7,
            id: 31,
        }),
        sent_window: false,
        pending: None,
        expires: now + Duration::from_secs(1),
    }
}

#[test]
fn editor_events_require_the_original_desktop_ticket_revision_and_generation() {
    let now = Instant::now();
    let mut editors = Editors::default();
    let w = watch(now);
    assert!(!w.current(&editors, Some(7), 42, now));
    editors.launches.push(Launch {
        instance: "fx".into(),
        generation: 9,
        ticket: w.ticket.unwrap(),
        embedded: true,
        desktop: true,
        cancelled: false,
    });
    assert!(w.current(&editors, Some(7), 42, now));
    for owner in [None, Some(8)] {
        assert!(!w.current(&editors, owner, 42, now));
    }
    assert!(!w.current(&editors, Some(7), 43, now));
    assert!(!w.current(&editors, Some(7), 42, w.expires));
    editors.launches[0].generation = 10;
    assert!(!w.current(&editors, Some(7), 42, now));
    editors.launches[0].generation = 9;
    editors.launches[0].ticket.id += 1;
    assert!(!w.current(&editors, Some(7), 42, now));
    editors.launches[0].ticket = w.ticket.unwrap();
    editors.launches[0].cancelled = true;
    assert!(!w.current(&editors, Some(7), 42, now));
    editors.release("fx", 9);
    assert!(!w.current(&editors, Some(7), 42, now));
    assert!(editors.pending.is_none() && editors.opening.is_none() && editors.approved.is_empty());
}

#[test]
fn editor_events_coalesce_only_valid_settled_client_measurements() {
    let m = EditorMetrics {
        width: 800,
        height: 500,
        dpi: 144,
        scale: 1.,
        scale_status: ScaleStatus::Unrequested,
    };
    let mut w = watch(Instant::now());
    assert!(w.take(11).is_none());
    w.observe_window(None, false);
    w.observe_window(Some(EditorMetrics { width: 0, ..m }), false);
    w.observe_window(Some(m), true);
    assert_eq!(
        w.take(11).unwrap(),
        json!({
            "watch":11, "project_id":"project", "revision":42, "instance":"fx",
            "generation":9, "embed_ticket":31, "phases":["window_created"]
        })
    );
    w.observe_window(Some(m), true);
    assert!(w.take(11).is_none());
    w.observe_window(Some(m), false);
    assert_eq!(w.take(11).unwrap()["phases"], json!(["client_measured"]));
    assert!(w.take(11).is_none());

    let mut w = watch(Instant::now());
    w.observe_window(None, false);
    w.observe_window(Some(m), false);
    assert_eq!(
        w.take(12).unwrap()["phases"],
        json!(["window_created", "client_measured"])
    );
}

#[test]
fn editor_events_host_ready_contains_no_window_permission_or_measurement() {
    let mut w = Watch {
        generation: None,
        ticket: None,
        pending: Some(Change::Host(9)),
        ..watch(Instant::now())
    };
    assert_eq!(
        w.take(8).unwrap(),
        json!({
            "watch":8, "project_id":"project", "revision":42, "instance":"fx",
            "generation":9, "embed_ticket":null, "phases":["host_ready"]
        })
    );
    assert!(w.take(8).is_none());
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn editor_events_and_plugin_trust_require_a_direct_verified_desktop() {
    use crate::{model::keyboard::editor::DesktopReply, reload::Watcher, settings::SettingsStore};
    let dir = tempfile::tempdir().unwrap();
    let mut s = Session::empty(
        dir.path().join("mock.velto"),
        SettingsStore::passive(dir.path().join("settings.json")),
        Watcher::passive(),
    );
    s.doc.source = "velto 1 id demo\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\ntrack fx \"Test\"\nend\nfinish\n".into();
    std::fs::write(&s.path, &s.doc.source).unwrap();
    s.doc.project = Some(crate::format::parse(&s.doc.source).unwrap());
    let rev = s.doc.revision;
    let pipe = s.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(42))).unwrap();
    s.poll_editor_bindings();
    for (embed, external) in [(1, 2), (0, 1), (2, 0)] {
        let invalid = json!({"op":"control_plugin_editor","revision":rev,"generation":1,
            "instance":"fx","action":"open","embed_ticket":embed,"external_ticket":external});
        assert_eq!(
            s.socket_reply(7, "gui", Some(42), invalid)["code"],
            "invalid"
        );
    }
    let list = json!({"op":"list_plugin_trust"});
    let revoke = json!({"op":"revoke_plugin_trust", "id":"absent"});
    let sync = json!({"op":"sync","since":rev});
    assert_eq!(
        s.socket_reply(7, "gui", Some(42), list.clone())["result"]["entries"],
        json!([])
    );
    assert_eq!(
        s.socket_reply(7, "gui", Some(42), revoke.clone())["code"],
        "invalid"
    );
    let mut pending = Watch {
        project_id: s.doc.project.as_ref().unwrap().id.clone(),
        revision: rev,
        generation: None,
        ticket: None,
        pending: Some(Change::Host(9)),
        ..watch(Instant::now())
    };
    assert!(s.watch_current(&pending));
    pending.project_id.push('x');
    assert!(!s.watch_current(&pending));
    pending.project_id.pop();
    pending.epoch += 1;
    assert!(!s.watch_current(&pending));
    pending.epoch -= 1;
    s.editors.events.current = Some(pending);
    for (client, nonce) in [
        ("gui", None),
        ("gui", Some(17)),
        ("script", Some(42)),
        ("cli", Some(42)),
        ("mcp", None),
    ] {
        for request in [list.clone(), revoke.clone()] {
            assert_eq!(s.socket_reply(8, client, nonce, request)["code"], "denied");
        }
        assert!(
            s.socket_reply(8, client, nonce, sync.clone())["result"]
                .get("plugin_editor_events")
                .is_none()
        );
    }
    let reply = s.socket_reply(7, "gui", Some(42), sync.clone());
    assert_eq!(
        reply["result"]["plugin_editor_events"]["phases"],
        json!(["host_ready"])
    );
    assert!(
        s.socket_reply(7, "gui", Some(42), sync)["result"]
            .get("plugin_editor_events")
            .is_none()
    );
    for op in [
        "list_plugin_trust",
        "revoke_plugin_trust",
        "control_plugin_editor",
        "control_plugin_host",
        "edit_ara_clip",
    ] {
        let id = format!("velto.{op}");
        assert!(s.automation.describe(&id, false).is_err());
        assert!(s.automation.describe(&id, true).is_err());
    }
    for request in [
        json!({"op":"execute_action","id":"velto.list_plugin_trust","origin":"gui"}),
        json!({"op":"execute_action","id":"velto.revoke_plugin_trust","origin":"gui"}),
        json!({"op":"transaction","revision":rev,"edits":[revoke]}),
        json!({"op":"preview_transaction","revision":rev,"edits":[list]}),
    ] {
        let command = serde_json::from_value(request).unwrap();
        assert!(!s.desktop_plugin_request(&command, "gui", Some(42)));
        let reply: Value =
            serde_json::from_str(&s.dispatch_socket(7, command, "gui", Some(42))).unwrap();
        assert_eq!(reply["ok"], false, "{reply}");
    }
    assert!(s.plugin_trust_settings().is_none());
    assert_eq!((s.doc.revision, s.undo.len(), s.redo.len()), (rev, 0, 0));
}
