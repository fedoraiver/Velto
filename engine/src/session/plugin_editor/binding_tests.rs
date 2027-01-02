use super::*;
use crate::session::plugin_editor::Target;
use std::fs;

#[test]
fn only_the_socket_identified_by_the_child_can_request_plugin_access() {
    use serde_json::{Value, json};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.velto");
    fs::write(
        &path,
        "velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\nfinish\n",
    )
    .unwrap();
    let mut session = Session::open(path, dir.path().join("settings.json"));
    let replies = session.simulated_desktop();
    let discover = Command::DiscoverPlugins {
        paths_version: None,
        startup: false,
    };
    assert!(!session.desktop_plugin_request(&discover, "gui", Some(1)));
    replies.send(Ok(DesktopReply::Connected(1))).unwrap();
    session.poll_editor_bindings();
    assert!(session.desktop_plugin_request(&discover, "gui", Some(1)));
    assert!(!session.desktop_plugin_request(&discover, "gui", None));
    assert!(!session.desktop_plugin_request(&discover, "gui", Some(2)));
    for label in ["client", "desktop", "cli", "mcp", "script"] {
        assert!(!session.desktop_plugin_request(&discover, label, Some(1)));
    }
    let command = |request: Value| serde_json::from_value::<Command>(request).unwrap();
    for request in [
        json!({"op":"list_plugins"}),
        json!({"op":"set_plugin_paths","paths_version":"v","paths":[]}),
        json!({"op":"scan_plugin","id":"module","fingerprint":"test"}),
        json!({"op":"control_plugin_host","action":"start","revision":1,"instance":"fx"}),
        json!({"op":"control_plugin_editor","action":"open","revision":1,"instance":"fx","generation":1}),
    ] {
        assert!(session.desktop_plugin_request(&command(request), "gui", Some(1)));
    }
    for request in [
        json!({"op":"execute_action","id":"velto.scan_plugin","origin":"gui"}),
        json!({"op":"set_settings","desktop":{"plugins":{"trusted":true}}}),
    ] {
        assert!(!session.desktop_plugin_request(&command(request), "gui", Some(1)));
    }
    let list = command(json!({"op":"list_plugins"}));
    let page: Value =
        serde_json::from_str(&session.dispatch_socket(1, list, "gui", Some(1))).unwrap();
    let version = page["result"]["paths_version"].as_str().unwrap();
    assert_eq!(
        page["result"].get("check_on_startup").cloned(),
        cfg!(all(windows, target_arch = "x86_64")).then_some(json!(false))
    );
    assert_eq!(page["result"]["can_discover"], crate::plugins::SUPPORTED);
    assert_eq!(
        page["result"]["audio_unit_registry"],
        cfg!(all(target_os = "macos", target_arch = "aarch64"))
    );
    assert!(!session.discovery.busy());
    let write = json!({"op":"set_plugin_paths","paths_version":version,"paths":[]});
    for (client, nonce) in [
        ("mcp", Some(1)),
        ("cli", Some(1)),
        ("gui", None),
        ("gui", Some(3)),
    ] {
        let mut change = write.clone();
        change["check_on_startup"] = json!(true);
        let denied: Value =
            serde_json::from_str(&session.dispatch_socket(1, command(change), client, nonce))
                .unwrap();
        assert_eq!(denied["code"], "denied");
        let page: Value = serde_json::from_str(&session.dispatch_socket(
            1,
            command(json!({"op":"list_plugins"})),
            client,
            nonce,
        ))
        .unwrap();
        assert!(page["result"].get("search_paths").is_none());
        assert!(page["result"].get("can_discover").is_none());
        assert!(page["result"].get("check_on_startup").is_none());
        for startup in [
            json!({"op":"discover_plugins","startup":true}),
            json!({"op":"discover_plugins","startup":true,"paths_version":version}),
        ] {
            let denied: Value =
                serde_json::from_str(&session.dispatch_socket(1, command(startup), client, nonce))
                    .unwrap();
            assert_eq!(denied["code"], "forbidden");
        }
        assert!(!session.discovery.busy());
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        let before = session.doc.revision;
        for (request, code) in [
            (json!({"op":"discover_plugins","startup":true}), "invalid"),
            (
                json!({"op":"discover_plugins","startup":true,"paths_version":"stale"}),
                "conflict",
            ),
        ] {
            let reply: Value =
                serde_json::from_str(&session.dispatch_socket(1, command(request), "gui", Some(1)))
                    .unwrap();
            assert_eq!(reply["code"], code);
            assert!(!session.discovery.busy());
        }
        let saved: Value =
            serde_json::from_str(&session.dispatch_socket(1, command(write), "gui", Some(1)))
                .unwrap();
        assert_eq!(saved["ok"], true);
        assert!(
            saved["result"]["search_paths"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["enabled"] == false)
        );
        assert_eq!(before, session.doc.revision);
    }
    let scan = command(json!({"op":"scan_plugin","id":"unknown","fingerprint":"test"}));
    let reply = session.dispatch_socket(1, scan, "gui", Some(1));
    assert_eq!(
        serde_json::from_str::<Value>(&reply).unwrap()["code"],
        "invalid"
    );
    assert!(!session.trusted_desktop());
    replies.send(Ok(DesktopReply::Connected(2))).unwrap();
    session.poll_editor_bindings();
    assert!(!session.desktop_plugin_request(&discover, "gui", Some(1)));
    assert!(session.desktop_plugin_request(&discover, "gui", Some(2)));
    replies.send(Err(())).unwrap();
    session.poll_editor_bindings();
    assert!(!session.desktop_plugin_request(&discover, "gui", Some(2)));
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn startup_uses_pinned_project_devices_and_rechecks_settings_before_search() {
    use crate::model::plugins::PluginFormat;
    use serde_json::{Value, json};
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.velto");
    let pin = "a".repeat(64);
    let source = format!(
        r#"velto 1
title "Test"
tempo 120
meter 4/4
bars 1
track keys "Keys"
  insert first 0
  insert other 0
end
plugin_device fx keys first clap "org.Example.Case" {pin} bypass
plugin_device unpinned keys other vst2 DEADBEEF - on
finish"#
    );
    fs::write(&path, &source).unwrap();
    let file = dir.path().join("settings.json");
    let mut session = Session::open(path, file.clone());
    session
        .execute(Command::SetTempo {
            revision: session.doc.revision,
            tempo: 125.,
        })
        .unwrap();
    session
        .execute(Command::Undo {
            revision: session.doc.revision,
            transaction_id: None,
        })
        .unwrap();
    assert_eq!(session.redo.len(), 1);
    assert_eq!(
        session.startup_plugin_references(),
        vec![(PluginFormat::Clap, "org.Example.Case".into(), pin)]
    );
    let root = dir.path().join("plugins");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("unlisted.clap"), b"fixture").unwrap();
    session
        .discovery
        .set_roots(vec![(root.clone(), PluginFormat::Clap)]);
    let pipe = session.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(1))).unwrap();
    session.poll_editor_bindings();
    let gui = |session: &mut Session, request: Value| -> Value {
        let command = serde_json::from_value(request).unwrap();
        serde_json::from_str(&session.dispatch_socket(1, command, "gui", Some(1))).unwrap()
    };
    let before = (session.doc.revision, session.undo.len(), session.redo.len());
    let before_source = session.doc.source.clone();
    let page = gui(&mut session, json!({"op":"list_plugins"}));
    let version = &page["result"]["paths_version"];
    let startup = json!({"op":"discover_plugins","startup":true,"paths_version":version});
    let original = fs::read(&file).unwrap();
    fs::write(
        &file,
        r#"{"language":"en","plugin_folders":{"check_on_startup":true}}"#,
    )
    .unwrap();
    assert_eq!(gui(&mut session, startup.clone())["code"], "conflict");
    assert!(!session.discovery.busy());
    fs::write(&file, original).unwrap();
    let result = gui(&mut session, startup.clone());
    assert_eq!(result["ok"], true, "{result}");
    let deadline = Instant::now() + Duration::from_secs(10);
    while session.discovery.busy() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
        session.discovery.poll();
    }
    assert_eq!(session.discovery.list()["modules"], json!([]));
    let change = json!({
        "op":"set_plugin_paths","paths_version":version,
        "paths":[{"path":root,"format":"clap","enabled":true}],
        "check_on_startup":true,"discover":false
    });
    let saved = gui(&mut session, change);
    assert_eq!(saved["result"]["check_on_startup"], true, "{saved}");
    assert!(!session.discovery.busy());
    assert_eq!(gui(&mut session, startup)["code"], "conflict");
    assert_eq!(session.doc.source, before_source);
    assert_eq!(
        before,
        (session.doc.revision, session.undo.len(), session.redo.len())
    );
}

struct Fixture {
    _dir: tempfile::TempDir,
    session: Session,
    requests: mpsc::Receiver<Query>,
    replies: mpsc::SyncSender<Result<DesktopReply, ()>>,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("silent.velto");
        fs::write(&path,format!("velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\ntrack keys \"Keys\"\ninsert s 0\nend\nplugin_device fx keys s vst3 0123456789ABCDEF0123456789ABCDEF {} on\nfinish", "a".repeat(64))).unwrap();
        let mut session = Session::open(path, dir.path().join("settings.json"));
        for tempo in [125., 130.] {
            session
                .execute(Command::SetTempo {
                    revision: session.doc.revision,
                    tempo,
                })
                .unwrap();
        }
        session.hosts.silent_frame(&session.path);
        let (tx, requests) = mpsc::sync_channel(1);
        let (replies, rx) = mpsc::sync_channel(1);
        session.editors.desktop = Some(Desktop {
            tx,
            rx,
            challenge: None,
            midi_challenge: None,
            pending: None,
            active: None,
        });
        session.poll_editor_bindings();
        assert!(
            requests.try_recv().is_err(),
            "An open view alone grants no shortcuts"
        );
        session.editors.approved.push(Target {
            format: crate::model::plugins::PluginFormat::Vst3,
            instance: "fx".into(),
            generation: 7,
            module_id: "module".into(),
            class_id: "0123456789ABCDEF0123456789ABCDEF".into(),
            fingerprint: "a".repeat(64),
            revision: session.doc.revision,
        });
        session.poll_editor_bindings();
        Self {
            _dir: dir,
            session,
            requests,
            replies,
        }
    }

    fn reply(&mut self, action: Option<History>) {
        let q = self.requests.try_recv().unwrap();
        assert_eq!(q.generation, 7);
        let map = action
            .map(|action| Shortcut {
                action,
                steps: [0x41, 0, 0, 0, 0, 0, 0, 0],
            })
            .into_iter()
            .collect();
        self.replies
            .try_send(Ok(DesktopReply::Bindings(map)))
            .unwrap();
        self.session.poll_editor_bindings();
    }

    fn epoch(&self) -> u64 {
        self.session
            .editors
            .desktop
            .as_ref()
            .unwrap()
            .active
            .as_ref()
            .unwrap()
            .epoch
    }
}

#[test]
fn editor_launch_status_matches_the_device_page_without_authorizing_a_new_target() {
    use serde_json::json;
    let mut fixture = Fixture::new();
    let session = &mut fixture.session;
    let revision = session.doc.revision;
    let page = session.list_plugin_devices().unwrap();
    let read = || serde_json::from_value(json!({"op":"list_plugin_editors"})).unwrap();
    let status = session.execute(read()).unwrap();
    assert_eq!(
        status,
        json!({
            "project_id":page["project_id"], "revision":revision,
            "busy":false, "editors":page["editors"]
        })
    );
    let fx = &status["editors"]["fx"];
    assert_eq!(fx["generation"], 7);
    assert_eq!(fx["editor_open"], true);
    assert_eq!(fx["editor_metrics"]["width"], 640);
    assert_eq!(fx["placement_pending"], false);
    assert_eq!(fx["auto_save"], false);
    assert!(fx.get("parameters").is_none() && fx.get("fingerprint").is_none());
    assert!(session.editor_target(revision, "fx", 8).is_err());
    let project = session.doc.project.as_mut().unwrap();
    let device = project.tracks[0].inserts[0].device.as_mut().unwrap();
    device.fingerprint = Some("b".repeat(64));
    assert_eq!(session.execute(read()).unwrap()["editors"], json!({}));
    assert!(session.editor_target(revision, "fx", 7).is_err());
    assert_eq!(session.doc.revision, revision);
    assert_eq!((session.undo.len(), session.redo.len()), (2, 0));
    assert!(session.editors.pending.is_none() && session.editors.opening.is_none());
}

#[test]
#[ignore = "silent editor status benchmark"]
fn editor_launch_status_benchmark() {
    use std::hint::black_box;
    let fixture = Fixture::new();
    let session = &fixture.session;
    let full = || session.list_plugin_devices().unwrap();
    let compact = || session.list_plugin_editors().unwrap();
    assert_eq!(full()["editors"], compact()["editors"]);
    for (name, query) in [
        (
            "list_plugin_devices",
            &full as &dyn Fn() -> serde_json::Value,
        ),
        ("list_plugin_editors", &compact),
    ] {
        let bytes = serde_json::to_vec(&query()).unwrap().len();
        let mut samples = Vec::new();
        for _ in 0..101 {
            let start = Instant::now();
            black_box(serde_json::to_vec(&query()).unwrap());
            samples.push(start.elapsed());
        }
        samples.sort_unstable();
        eprintln!(
            "silent status build + JSON {name} bytes={bytes} median={:?} p95={:?}",
            samples[50], samples[95]
        );
    }
}

#[test]
fn one_private_match_moves_the_existing_project_timeline_once() {
    let mut f = Fixture::new();
    let revision = f.session.doc.revision;
    f.reply(Some(History::Undo));
    let epoch = f.epoch();
    f.session.hosts.simulate_match(epoch);
    let list = f.session.hosts.list(revision);
    let row = &list["hosts"][0]["instances"][0];
    for field in ["keys", "bindings", "epoch", "match", "hit"] {
        assert!(row.get(field).is_none());
    }
    f.reply(Some(History::Undo));
    assert_eq!(f.session.doc.revision, revision);
    f.reply(Some(History::Undo));
    assert_eq!(f.session.doc.revision, revision + 1);
    assert_eq!(f.session.doc.project.as_ref().unwrap().tempo, 125.);
    assert_eq!((f.session.undo.len(), f.session.redo.len()), (1, 1));
    f.session.poll_editor_bindings();
    f.reply(Some(History::Redo));
    f.session.hosts.simulate_match(epoch);
    f.reply(Some(History::Redo));
    f.reply(Some(History::Redo));
    assert_eq!(f.session.doc.revision, revision + 1);
    f.session.hosts.simulate_match(f.epoch());
    f.reply(Some(History::Redo));
    f.reply(Some(History::Redo));
    assert_eq!(f.session.doc.revision, revision + 2);
    assert_eq!(f.session.doc.project.as_ref().unwrap().tempo, 130.);
    assert_eq!((f.session.undo.len(), f.session.redo.len()), (2, 0));
}

#[test]
fn private_matches_restore_the_first_gesture_without_recording_an_echo() {
    let mut f = Fixture::new();
    let initial = f.session.doc.source.clone();
    let revision = f.session.doc.revision;
    f.reply(Some(History::Undo));
    let old = f.epoch();
    f.session.hosts.silent_input(0, "move");
    f.session.hosts.silent_input(0, "end");
    f.session.poll_hosts();
    let changed = f.session.doc.source.clone();
    assert_ne!(changed, initial);
    assert_eq!(f.session.doc.revision, revision + 1);

    // The gesture invalidates the previous revision's map and any old hit.
    f.session.hosts.simulate_match(old);
    f.reply(Some(History::Undo));
    f.reply(Some(History::Undo));
    assert_eq!(f.session.doc.revision, revision + 1);
    for (action, expected, undo, redo) in [
        (History::Undo, initial, 2, 1),
        (History::Redo, changed, 3, 0),
    ] {
        let before = f.session.doc.revision;
        f.session.hosts.simulate_match(f.epoch());
        f.reply(Some(action));
        assert_eq!(f.session.doc.revision, before);
        f.reply(Some(action));
        f.session.hosts.silent_input(0, "end");
        f.session.poll_hosts();
        assert!(f.session.hosts.contains("fx", 7));
        assert_eq!(f.session.doc.revision, before + 1);
        assert_eq!(f.session.doc.source, expected);
        assert_eq!(fs::read_to_string(&f.session.path).unwrap(), expected);
        assert_eq!((f.session.undo.len(), f.session.redo.len()), (undo, redo));
        if redo != 0 {
            f.session.poll_editor_bindings();
            f.reply(Some(History::Redo));
        }
    }
}

#[test]
fn losing_the_private_desktop_revokes_a_pending_match_and_the_grant() {
    let mut f = Fixture::new();
    let revision = f.session.doc.revision;
    f.reply(Some(History::Undo));
    f.session.hosts.simulate_match(f.epoch());
    f.reply(Some(History::Undo));
    drop(f.replies);
    f.session.poll_editor_bindings();
    assert!(f.session.editors.desktop.is_none());
    assert!(f.session.editors.approved.is_empty());
    assert_eq!(f.session.doc.revision, revision);
    assert_eq!(f.session.doc.project.as_ref().unwrap().tempo, 130.);
}

#[test]
fn stale_maps_rebinding_and_close_discard_uncommitted_matches() {
    let mut f = Fixture::new();
    let revision = f.session.doc.revision;
    f.reply(Some(History::Undo));
    f.session.hosts.simulate_match(f.epoch());
    f.reply(Some(History::Undo));
    f.reply(None);
    assert_eq!(f.session.doc.revision, revision);
    f.reply(Some(History::Undo));
    f.session.hosts.simulate_match(f.epoch());
    f.reply(Some(History::Undo));
    f.session
        .execute(Command::SetTempo {
            revision,
            tempo: 135.,
        })
        .unwrap();
    f.reply(Some(History::Undo));
    assert_eq!(f.session.doc.revision, revision + 1);
    f.reply(Some(History::Undo));
    f.session.hosts.simulate_match(f.epoch());
    f.reply(Some(History::Undo));
    f.session.hosts.editor("fx", 7, "close").unwrap();
    f.reply(Some(History::Undo));
    assert!(f.session.editors.approved.is_empty());
    assert_eq!(f.session.doc.revision, revision + 1);
    assert_eq!(f.session.doc.project.as_ref().unwrap().tempo, 135.);
}
