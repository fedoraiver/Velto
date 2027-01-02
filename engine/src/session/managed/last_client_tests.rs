//! Exercise managed exit through package leases, simulated sockets and the desktop pipe.
//! Poll only the components under test, without running the engine or opening devices.
use crate::{
    identity,
    model::keyboard::editor::DesktopReply,
    package_workspace::Workspace,
    project_lock::ProjectLock,
    session::{
        Session, files,
        midi_ports::tests::{Fake, IN, OUT},
    },
};
use serde_json::{Value, json};
use std::{fs, path::Path, sync::mpsc::SyncSender};
use tempfile::TempDir;

const GUI: u64 = 1;
type Pipe = SyncSender<Result<DesktopReply, ()>>;

fn open(path: &Path, id: Option<&str>) -> Session {
    let lease = ProjectLock::acquire(path).unwrap();
    let workspace = Workspace::open(path).unwrap();
    let mut s = Session::open(
        workspace.project().to_owned(),
        path.with_extension("settings.json"),
    );
    let credentials = id.map(|id| (id.to_owned(), "private".into()));
    s.attach_project(path.to_owned(), lease, Some(workspace), credentials, 0);
    assert_eq!(s.doc.error, None);
    assert_eq!(s.private_view(), id.is_some());
    s
}

fn package(source: &str, id: Option<&str>) -> (TempDir, Session) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("Test.veltopack");
    files::write_package(&path, source, None, || Ok(())).unwrap();
    (dir, open(&path, id))
}

fn managed() -> (TempDir, Session) {
    package(&identity::independent(files::EMPTY), Some("test"))
}

#[track_caller]
fn ok(mut reply: Value) -> Value {
    assert_eq!(reply["ok"], true, "{}", reply["error"]);
    reply["result"].take()
}

fn bind(s: &mut Session, connection: u64, credential: Option<&Value>) -> Value {
    let body = json!({"op":"bind_session","session_id":s.managed_id(),"actor":"Reader",
        "workspace":"independent","credential":credential});
    ok(s.socket_reply(connection, "mcp", None, body))
}

#[track_caller]
fn gui(s: &mut Session, mut body: Value) -> Value {
    if body.get("revision") == Some(&Value::Null) {
        body["revision"] = json!(s.doc.revision);
    }
    ok(s.socket_reply(GUI, "gui", Some(GUI.into()), body))
}

fn connect(s: &mut Session, pipe: &Pipe, connection: u64) {
    let nonce = u128::from(connection);
    pipe.send(Ok(DesktopReply::Connected(nonce))).unwrap();
    s.poll_editor_bindings();
    ok(s.socket_reply(connection, "gui", Some(nonce), json!({"op":"get"})));
    assert_eq!(s.desktop_connection, Some(connection));
}

fn desktop(s: &mut Session) -> Pipe {
    let pipe = s.simulated_desktop();
    connect(s, &pipe, GUI);
    pipe
}

fn close(s: &mut Session, pipe: Pipe) {
    s.disconnect(GUI);
    drop(pipe);
    s.poll_editor_bindings();
    assert!(!s.managed_desktop_open());
}

fn midi_pair(s: &mut Session, shared: bool) -> Fake {
    let fake = Fake::install(s, &[IN, OUT]);
    // A startup grant keeps the simulated pair alive past desktop revocation.
    if shared {
        s.allow_midi_ports(vec![IN.into(), OUT.into()]).unwrap();
    }
    gui(s, json!({"op":"connect_midi_port","port":OUT}));
    gui(
        s,
        json!({"op":"connect_midi_port","port":IN,"targets":[OUT]}),
    );
    fake
}

fn probe(s: &mut Session) -> Value {
    gui(s, json!({"op":"check_plugin_exit","revision":null}))
}

#[cfg(any(
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
mod catalog {
    use super::*;
    use std::time::{Duration, Instant};
    use velto_protocol::plugins::{PluginCatalog, PluginFormat, PluginModule, PluginSource};

    pub(super) fn discover(s: &mut Session, dir: &TempDir) {
        let root = dir.path().join("plugins");
        fs::create_dir(&root).unwrap();
        s.discovery.set_roots(vec![(root, PluginFormat::Clap)]);
        let page = gui(s, json!({"op":"list_plugins"}));
        let job = gui(
            s,
            json!({"op":"discover_plugins","paths_version":page["paths_version"]}),
        );
        assert_eq!(job["busy"], true);
    }

    // Joining the worker in poll clears busy, even if the job finished earlier.
    pub(super) fn finish(s: &mut Session) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.discovery.busy() {
            assert!(Instant::now() < deadline, "Catalog job did not finish");
            std::thread::sleep(Duration::from_millis(5));
            s.discovery.poll();
        }
    }

    #[test]
    fn plugin_exit_discovery_outlives_the_desktop_and_only_managed_engines_exit() {
        for id in [Some("test"), None] {
            let (dir, mut s) = package(&identity::independent(files::EMPTY), id);
            let pipe = desktop(&mut s);
            let rev = s.doc.revision;
            discover(&mut s, &dir);
            if id.is_some() {
                assert_eq!(
                    probe(&mut s),
                    json!({"revision":rev,"other_clients":false,"blocker":null,"blocker_kind":null})
                );
            }
            close(&mut s, pipe);
            assert!(s.discovery.busy());
            assert!(s.managed_idle_blocked());
            assert!(s.managed_busy().unwrap().contains("discovery"));
            assert!(!s.managed_exit());
            finish(&mut s);
            assert!(s.discovery.catalog().discovered);
            assert!(s.discovery.catalog().error.is_none());
            assert_eq!(s.managed_exit(), id.is_some());
            assert_eq!(s.doc.revision, rev);
            assert!(s.undo.is_empty() && s.redo.is_empty());
        }
    }

    #[test]
    fn plugin_exit_waits_for_the_other_client_after_discovery_finishes() {
        let (dir, mut s) = managed();
        let pipe = desktop(&mut s);
        bind(&mut s, 2, None);
        discover(&mut s, &dir);
        assert_eq!(probe(&mut s)["other_clients"], true);
        close(&mut s, pipe);
        assert!(!s.managed_exit());
        finish(&mut s);
        assert!(!s.managed_exit());
        s.disconnect(2);
        assert!(s.managed_exit());
    }

    #[test]
    fn plugin_exit_discovery_does_not_mask_a_recording() {
        let (dir, mut s) = managed();
        let _pipe = desktop(&mut s);
        let _fake = midi_pair(&mut s, true);
        let project = s.project().unwrap().id.clone();
        let take = gui(
            &mut s,
            json!({"op":"midi_recording","action":"start","project_id":project,"revision":null,
                "input_port":IN,"beat":0,"time_us":100,"targets":[{"track":"keys","clip_uid":"keys:first"}]}),
        );
        discover(&mut s, &dir);
        for done in [false, true] {
            if done {
                finish(&mut s);
            }
            let result = probe(&mut s);
            assert_eq!(result["blocker_kind"], "work");
            assert_eq!(
                result["blocker"],
                "Finish or cancel the MIDI recording first."
            );
            assert!(s.recording_active());
        }
        gui(
            &mut s,
            json!({"op":"midi_recording","action":"cancel","take_id":take["take_id"]}),
        );
        assert!(probe(&mut s)["blocker"].is_null());
    }

    #[test]
    fn plugin_exit_rechecks_after_a_failed_scan_without_another_request() {
        let (dir, mut s) = managed();
        let pipe = desktop(&mut s);
        // A missing module fails validation before any native code can load.
        let module = PluginModule {
            format: PluginFormat::Clap,
            id: "a".repeat(64),
            path: dir.path().join("missing.clap").to_str().unwrap().into(),
            fingerprint: Some("b".repeat(64)),
            source: PluginSource::File,
            classes: vec![],
            duplicates: vec![],
            error: None,
            scan: None,
        };
        let request = json!({"op":"scan_plugin","id":module.id,"fingerprint":module.fingerprint});
        s.discovery.set_test_catalog(PluginCatalog {
            discovered: true,
            modules: vec![module],
            ..Default::default()
        });
        assert_eq!(gui(&mut s, request)["busy"], true);
        s.pending_midi.reserve(1).unwrap();
        let result = probe(&mut s);
        assert_eq!(result["blocker_kind"], "work");
        assert!(result["blocker"].as_str().unwrap().contains("MIDI notes"));
        s.pending_midi.unreserve();
        assert!(probe(&mut s)["blocker"].is_null());
        close(&mut s, pipe);
        assert!(!s.managed_exit());
        finish(&mut s);
        assert!(s.discovery.catalog().error.is_some());
        assert!(s.discovery.catalog().modules[0].error.is_some());
        assert!(s.managed_exit());
    }
}

#[test]
fn plugin_exit_waits_for_the_worker_receipt_without_suggesting_a_state_save() {
    let (_dir, mut s) = managed();
    let pipe = desktop(&mut s);
    let _fake = midi_pair(&mut s, true);
    let done = s.hosts.simulate_pending_exit("old");
    let result = probe(&mut s);
    assert_eq!(result["blocker_kind"], "work");
    assert_eq!(
        result["blocker"],
        "old [stage=exit] Waiting for the plugin worker to exit."
    );
    fs::write(&s.path, "unobserved edit").unwrap();
    assert_eq!(probe(&mut s)["blocker_kind"], "verification");
    fs::write(&s.path, &s.doc.source).unwrap();
    close(&mut s, pipe);
    assert!(!s.managed_exit());
    assert!(s.ports.has_connections());
    done.send(()).unwrap();
    let pipe = desktop(&mut s);
    assert!(probe(&mut s)["blocker_kind"].is_null());
    close(&mut s, pipe);
    assert!(s.managed_exit());
    assert!(!s.ports.has_connections());
}

#[test]
fn idle_midi_probe_and_cancellation_preserve_the_route_and_reconnect_preference() {
    let (_dir, mut s) = managed();
    let path = s.output_base().to_owned();
    let original = fs::read(&path).unwrap();
    let pipe = desktop(&mut s);
    let rev = s.doc.revision;
    let fake = midi_pair(&mut s, false);
    let remembered = gui(
        &mut s,
        json!({"op":"remember_midi_input","port":IN,"targets":[OUT],"reconnect":true}),
    );
    let stream = s.ports.input_stream(IN, true).unwrap();
    // Stay open is local to the desktop. A second probe must see the same session.
    for _ in 0..2 {
        assert_eq!(
            probe(&mut s),
            json!({"revision":rev,"other_clients":false,"blocker":null,"blocker_kind":null})
        );
        assert!(!s.managed_exit());
        assert_eq!(s.ports.input_stream(IN, true).unwrap(), stream);
        assert!(s.ports.output_ready(OUT, true).is_ok());
        assert!(fake.take(OUT).is_empty());
    }
    close(&mut s, pipe);
    assert!(!s.ports.has_connections(), "Private desktop grant ended");
    assert!(s.managed_exit());
    assert_eq!(s.doc.revision, rev);
    assert!(s.undo.is_empty() && s.redo.is_empty());
    drop(s);
    assert_eq!(fs::read(&path).unwrap(), original);

    let mut reopened = open(&path, Some("reopened"));
    let _pipe = desktop(&mut reopened);
    Fake::install(&mut reopened, &[IN, OUT]);
    let status = gui(&mut reopened, json!({"op":"connect_midi_port","port":OUT}));
    assert_eq!(status["remembered"], remembered["remembered"]);
    let restored = gui(
        &mut reopened,
        json!({"op":"connect_midi_port","port":IN,"targets":[OUT],"automatic":true}),
    );
    assert_eq!(restored["ports"][0]["targets"], json!([OUT]));
    assert_eq!(restored["ports"][0]["connected"], true);
}

#[test]
fn session_midi_waits_for_the_last_client_and_the_current_desktop_exit_receipt() {
    use std::sync::{Arc, atomic::AtomicBool};

    let (_dir, mut s) = managed();
    let pipe = desktop(&mut s);
    let _fake = midi_pair(&mut s, true);
    let stream = s.ports.input_stream(IN, true).unwrap();
    let closed = Arc::new(AtomicBool::new(false));
    s.track_desktop_exit(Arc::clone(&closed));
    bind(&mut s, 2, None);
    let result = probe(&mut s);
    assert_eq!(result["other_clients"], true);
    assert_eq!(result["blocker"], Value::Null);
    assert_eq!(result["blocker_kind"], Value::Null);
    close(&mut s, pipe);
    assert!(!s.managed_exit());
    s.disconnect(2);
    assert!(!s.managed_exit());
    assert_eq!(s.ports.input_stream(IN, true).unwrap(), stream);
    assert!(s.ports.output_ready(OUT, true).is_ok());
    bind(&mut s, 3, None);
    closed.store(true, std::sync::atomic::Ordering::Release);
    assert!(!s.managed_exit());
    assert_eq!(s.ports.input_stream(IN, true).unwrap(), stream);
    s.disconnect(3);
    assert!(s.managed_exit());
    assert!(!s.ports.has_connections());
    assert_eq!(s.realtime_status()["owns_devices"], false);
}

#[test]
fn midi_work_blocks_the_probe_and_is_rechecked_without_a_plugin_host() {
    let (_dir, mut s) = managed();
    let pipe = desktop(&mut s);
    let fake = midi_pair(&mut s, true);
    let project = s.project().unwrap().id.clone();
    let take = gui(
        &mut s,
        json!({"op":"midi_recording","action":"start","project_id":project,"revision":null,
            "input_port":IN,"beat":0,"time_us":100,"targets":[{"track":"keys","clip_uid":"keys:first"}]}),
    );
    let result = probe(&mut s);
    assert_eq!(result["blocker_kind"], "work");
    assert_eq!(
        result["blocker"],
        "Finish or cancel the MIDI recording first."
    );
    assert!(s.recording_active());
    gui(
        &mut s,
        json!({"op":"midi_recording","action":"cancel","take_id":take["take_id"]}),
    );
    s.pending_midi.reserve(1).unwrap();
    assert_eq!(probe(&mut s)["blocker_kind"], "work");
    s.pending_midi.unreserve();
    assert!(probe(&mut s)["blocker"].is_null());

    // A physical input can play an external output without owning an audio voice.
    fake.emit(IN, &[0x90, 60, 90]);
    assert_eq!(probe(&mut s)["blocker_kind"], "work");
    assert!(
        fake.take(OUT).is_empty(),
        "A probe must not drain the queue"
    );
    close(&mut s, pipe);
    assert!(!s.managed_exit());
    s.poll_midi_ports();
    assert_eq!(fake.take(OUT), vec![vec![0x90, 60, 90]]);
    assert!(!s.managed_exit());
    fake.emit(IN, &[0xb0, 64, 127]);
    fake.emit(IN, &[0x80, 60, 0]);
    s.poll_midi_ports();
    assert!(!s.managed_exit(), "Sustain is still down");
    fake.emit(IN, &[0xb0, 64, 0]);
    fake.emit(IN, &[0xb0, 1, 12]);
    s.poll_midi_ports();
    assert!(s.managed_exit(), "A latched controller is not a live note");
    assert!(!s.ports.has_connections());
    assert!(s.audio.is_none());
}

#[test]
fn startup_probes_and_headless_short_requests_do_not_close_the_session() {
    let (_dir, mut s) = managed();
    assert!(!s.managed_exit());
    ok(s.socket_reply(2, "client", None, json!({"op":"status"})));
    s.disconnect(2);
    assert!(!s.managed_exit());
    let reader = bind(&mut s, 3, None);
    s.disconnect(3);
    assert!(!s.managed_exit());
    let resumed = bind(&mut s, 4, Some(&reader["credential"]));
    assert_eq!(resumed["actor_id"], reader["actor_id"]);
    s.disconnect(4);
    assert!(!s.managed_exit());
}

#[test]
fn clean_desktop_exit_needs_no_idle_timeout_and_leaves_direct_sessions_alone() {
    let (_managed_dir, mut s) = managed();
    let (_direct_dir, mut direct) = package(files::EMPTY, None);
    let direct_pipe = desktop(&mut direct);
    let pipe = s.simulated_desktop();
    assert!(!s.managed_exit());
    connect(&mut s, &pipe, GUI);
    assert!(!s.managed_exit());
    // The desktop can close its pipe before the socket disconnect reaches the queue.
    drop(pipe);
    s.poll_editor_bindings();
    assert!(s.managed_exit());
    assert!(direct.managed_desktop_open());
    gui(&mut direct, json!({"op":"get"}));
    close(&mut direct, direct_pipe);
    assert!(!direct.managed_exit());
}

#[test]
fn a_socket_reconnect_and_a_late_disconnect_do_not_close_the_window() {
    let (_dir, mut s) = managed();
    let pipe = desktop(&mut s);
    s.disconnect(GUI);
    assert!(s.managed_desktop_open());
    assert!(!s.managed_exit());
    connect(&mut s, &pipe, 2);
    s.disconnect(GUI);
    assert_eq!(s.desktop_connection, Some(2));
    assert!(!s.managed_exit());
    s.disconnect(2);
    assert!(!s.managed_exit());
    drop(pipe);
    s.poll_editor_bindings();
    assert!(s.managed_exit());
}

#[test]
fn every_bound_connection_counts_even_when_the_actor_is_the_same() {
    let (_dir, mut s) = managed();
    let pipe = desktop(&mut s);
    let reader = bind(&mut s, 2, None);
    close(&mut s, pipe);
    assert!(!s.managed_exit());
    let second = bind(&mut s, 3, Some(&reader["credential"]));
    assert_eq!(second["actor_id"], reader["actor_id"]);
    assert_ne!(second["client_id"], reader["client_id"]);
    s.drop_participant(2);
    assert!(!s.managed_exit());
    ok(s.socket_reply(3, "mcp", None, json!({"op":"get"})));
    s.disconnect(3);
    assert!(s.managed_exit());
}

#[test]
fn finishing_pending_work_retries_exit_without_another_disconnect() {
    let (_dir, mut s) = managed();
    let pipe = desktop(&mut s);
    // Reserve queue capacity only. No note or device is created.
    s.pending_midi.reserve(1).unwrap();
    close(&mut s, pipe);
    assert!(!s.managed_exit());
    assert!(s.pending_midi.has_notes());
    s.pending_midi.unreserve();
    assert!(s.managed_exit());
    assert!(s.audio.is_none());
}

#[test]
fn cancelling_close_after_keep_preserves_the_draft_and_undo_on_reopen() {
    let (_dir, mut s) = managed();
    let path = s.output_base().to_owned();
    let original = fs::read(&path).unwrap();
    let pipe = desktop(&mut s);
    gui(
        &mut s,
        json!({"op":"set_track","revision":null,"track":"keys","gain":-12}),
    );
    let edited = gui(&mut s, json!({"op":"get"}));
    assert!(edited["status"]["undo_id"].is_u64());
    gui(&mut s, json!({"op":"keep_draft","revision":null}));
    assert!(!s.unshelved());
    // Stay open is local to the window, even if a pending Keep has succeeded.
    assert!(!s.managed_exit());
    let close_request =
        json!({"op":"manage_session","session_id":"test","token":"private","action":"close"});
    assert_eq!(
        s.socket_reply(2, "client", None, close_request)["code"],
        "busy"
    );
    s.disconnect(2);
    assert!(!s.managed_exit());
    assert_eq!(gui(&mut s, json!({"op":"draft_status"}))["dirty"], true);
    close(&mut s, pipe);
    assert!(s.managed_exit());
    drop(s);
    assert_eq!(fs::read(&path).unwrap(), original);

    let mut reopened = open(&path, Some("reopened"));
    let _pipe = desktop(&mut reopened);
    let restored = gui(&mut reopened, json!({"op":"get"}));
    assert_eq!(restored["document"]["source"], edited["document"]["source"]);
    assert_eq!(restored["status"]["undo_id"], edited["status"]["undo_id"]);
    gui(&mut reopened, json!({"op":"undo","revision":null}));
    assert!(!reopened.package_dirty);
}

#[test]
fn deleting_track_with_an_offline_insert_keeps_undo_after_reopening_the_draft() {
    let source = identity::independent(
        "velto 1\ntitle \"Offline\"\ntempo 120\nmeter 4/4\nbars 1\n\
         track keys \"Keys\"\nend\ntrack spare \"Spare\"\ninsert slot 0\nend\n\
         plugin_device fx spare slot vst3 0123456789ABCDEF0123456789ABCDEF - on\nfinish\n",
    );
    let (_dir, mut s) = package(&source, Some("delete"));
    let path = s.output_base().to_owned();
    let pipe = desktop(&mut s);
    gui(
        &mut s,
        json!({"op":"edit_track","revision":null,"track":"spare","action":"delete"}),
    );
    let after = gui(&mut s, json!({"op":"get"}));
    assert_eq!(
        after["document"]["project"]["tracks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    gui(&mut s, json!({"op":"keep_draft","revision":null}));
    close(&mut s, pipe);
    drop(s);

    let mut reopened = open(&path, Some("reopened"));
    let _pipe = desktop(&mut reopened);
    let restored = gui(&mut reopened, json!({"op":"get"}));
    assert_eq!(restored["document"]["source"], after["document"]["source"]);
    gui(&mut reopened, json!({"op":"undo","revision":null}));
    assert_eq!(
        gui(&mut reopened, json!({"op":"get"}))["document"]["source"],
        source
    );
    gui(&mut reopened, json!({"op":"redo","revision":null}));
    assert_eq!(
        gui(&mut reopened, json!({"op":"get"}))["document"]["source"],
        after["document"]["source"]
    );
}

#[test]
fn an_unretained_independent_edit_survives_its_last_socket() {
    // Without a persistent project ID the independent workspace has no journal.
    let (dir, mut s) = package(files::EMPTY, Some("temporary"));
    let pipe = desktop(&mut s);
    let reader = bind(&mut s, 2, None);
    gui(
        &mut s,
        json!({"op":"set_participant","actor_id":reader["actor_id"],"role":"editor"}),
    );
    let before = ok(s.socket_reply(2, "mcp", None, json!({"op":"get"})));
    let edit = json!({"op":"set_track","revision":before["revision"],"track":"keys","gain":-12});
    ok(s.socket_reply(2, "mcp", None, edit));
    let edited = ok(s.socket_reply(2, "mcp", None, json!({"op":"get"})));
    assert_ne!(edited["document"]["source"], before["document"]["source"]);
    assert!(edited["status"]["undo_id"].is_u64());
    assert_eq!(edited["draft"]["workspace"], "independent");
    assert!(!s.package_dirty);
    #[cfg(all(windows, target_arch = "x86_64"))]
    catalog::discover(&mut s, &dir);
    close(&mut s, pipe);
    s.disconnect(2);
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        assert!(!s.managed_exit());
        catalog::finish(&mut s);
    }
    assert!(s.unshelved());
    assert!(!s.managed_exit());

    let resumed = bind(&mut s, 3, Some(&reader["credential"]));
    assert_eq!(resumed["role"], "editor");
    let restored = ok(s.socket_reply(3, "mcp", None, json!({"op":"get"})));
    assert_eq!(restored["document"]["source"], edited["document"]["source"]);
    assert_eq!(restored["status"]["undo_id"], edited["status"]["undo_id"]);
}

#[cfg(all(windows, target_arch = "x86_64"))]
mod hosts {
    use super::*;
    use crate::plugin_state::resources::Store;
    use std::time::{Duration, Instant};

    fn hosted() -> (TempDir, Session, Pipe) {
        let source = format!(
            "velto 1\ntitle \"Silent\"\ntempo 120\nmeter 4/4\nbars 1\n\
             track keys \"Keys\"\ninsert a 0\nend\n\
             plugin_device fx keys a vst3 0123456789ABCDEF0123456789ABCDEF {} on\nfinish\n",
            "a".repeat(64)
        );
        let (dir, mut s) = package(&identity::independent(&source), Some("hosted"));
        let pipe = desktop(&mut s);
        assert!(s.draft_authority().is_some());
        s.hosts
            .silent_chain(s.doc.project.as_ref().unwrap(), &s.plugins.index, &s.path);
        assert!(s.hosts.contains("fx", 7));
        (dir, s, pipe)
    }

    #[test]
    fn plugin_exit_probe_is_desktop_only_and_never_commits_or_stops() {
        let (dir, mut s, pipe) = hosted();
        let _fake = midi_pair(&mut s, true);
        let rev = s.doc.revision;
        let request = json!({"op":"check_plugin_exit","revision":rev});
        assert_ne!(s.socket_reply(8, "gui", None, request.clone())["ok"], true);
        s.disconnect(8);
        assert_ne!(
            s.socket_reply(
                GUI,
                "gui",
                Some(GUI.into()),
                json!({"op":"check_plugin_exit","revision":rev+1})
            )["ok"],
            true
        );
        let result = gui(&mut s, request.clone());
        assert_eq!(
            result,
            json!({"revision":rev,"other_clients":false,"blocker":null,"blocker_kind":null})
        );
        assert!(s.hosts.contains("fx", 7));
        assert!(s.ports.has_connections());
        fs::write(&s.path, "external edit").unwrap();
        assert_eq!(probe(&mut s)["blocker_kind"], "verification");
        fs::write(&s.path, &s.doc.source).unwrap();
        // A native edit after a clean probe must still block actual release.
        for action in ["open", "silent_controller", "close"] {
            s.hosts.silent_input(0, action);
        }
        catalog::discover(&mut s, &dir);
        bind(&mut s, 2, None);
        let result = gui(&mut s, request.clone());
        assert_eq!(result["other_clients"], true);
        assert!(result["blocker"].is_null());
        assert!(result["blocker_kind"].is_null());
        s.disconnect(2);
        // A different worker's pending exit must not hide this unsaved state.
        let _done = s.hosts.simulate_pending_exit("old");
        let result = gui(&mut s, request);
        assert_eq!(result["blocker_kind"], "plugin_state");
        assert!(
            result["blocker"].as_str().is_some_and(|s| s.contains("fx")),
            "{result}"
        );
        close(&mut s, pipe);
        assert!(!s.managed_exit());
        catalog::finish(&mut s);
        assert!(!s.managed_exit());
        assert!(s.hosts.contains("fx", 7));
        assert!(s.ports.has_connections());
        assert_eq!(s.doc.revision, rev);
        assert!(s.undo.is_empty() && s.redo.is_empty());
    }

    #[test]
    fn plugin_exit_after_stop_reports_work_until_the_silent_worker_exits() {
        let (_dir, mut s, pipe) = hosted();
        let _fake = midi_pair(&mut s, true);
        close(&mut s, pipe);
        // Stop moves the group out of service. No poll has observed its exit yet.
        assert!(!s.managed_exit());
        assert!(!s.hosts.contains("fx", 7));
        let pipe = desktop(&mut s);
        let result = probe(&mut s);
        assert_eq!(result["blocker_kind"], "work");
        assert_eq!(
            result["blocker"],
            "fx [stage=exit] Stop sent. Waiting for the plugin worker to exit."
        );
        assert!(s.ports.has_connections());
        close(&mut s, pipe);
        expect_release(&mut s);
        assert!(!s.ports.has_connections());
    }

    fn expect_release(s: &mut Session) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !s.managed_exit() {
            assert!(Instant::now() < deadline, "Host did not finish closing");
            s.poll_hosts();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!s.hosts.has_live_groups());
        assert!(!s.hosts.busy());
        assert_eq!(s.host_status()["failed"], json!([]));
        assert!(s.audio.is_none());
    }

    #[test]
    fn clean_host_waits_for_the_last_reader_and_pending_work_then_releases() {
        let (_dir, mut s, pipe) = hosted();
        let _fake = midi_pair(&mut s, true);
        let revision = s.doc.revision;
        bind(&mut s, 2, None);
        close(&mut s, pipe);
        assert!(!s.managed_exit());
        assert!(s.hosts.contains("fx", 7));
        s.pending_midi.reserve(1).unwrap();
        s.disconnect(2);
        assert!(!s.managed_exit());
        assert!(s.hosts.contains("fx", 7));
        assert!(s.ports.has_connections());
        s.pending_midi.unreserve();
        expect_release(&mut s);
        assert!(!s.ports.has_connections());
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty() && s.redo.is_empty());
    }

    #[test]
    fn a_clean_host_survives_reconnect_and_an_unobserved_checkout_change() {
        let (_dir, mut s, pipe) = hosted();
        s.disconnect(GUI);
        assert!(!s.managed_exit());
        assert!(s.hosts.contains("fx", 7));
        connect(&mut s, &pipe, 2);
        // Race the watcher. No request has accepted this edit yet.
        let changed = s.doc.source.replace("Silent", "External");
        assert_ne!(changed, s.doc.source);
        fs::write(&s.path, &changed).unwrap();
        s.disconnect(2);
        drop(pipe);
        s.poll_editor_bindings();
        assert!(!s.managed_exit());
        assert!(s.hosts.contains("fx", 7));
        assert_eq!(fs::read_to_string(&s.path).unwrap(), changed);
        fs::write(&s.path, &s.doc.source).unwrap();
        let pipe = desktop(&mut s);
        close(&mut s, pipe);
        expect_release(&mut s);
    }

    #[test]
    fn an_unreported_controller_change_requires_authorized_save_before_exit() {
        let (_dir, mut s, pipe) = hosted();
        let revision = s.doc.revision;
        for action in ["open", "silent_controller", "close"] {
            s.hosts.silent_input(0, action);
        }
        close(&mut s, pipe);
        assert!(!s.managed_exit());
        assert!(s.hosts.contains("fx", 7));
        assert_eq!(s.doc.revision, revision);
        assert!(s.undo.is_empty());
        let save = json!({"op":"control_plugin_host","revision":revision,
            "action":"save_state","instance":"fx","generation":7});
        assert_eq!(
            s.socket_reply(2, "gui", None, save.clone())["code"],
            "denied"
        );
        let pipe = desktop(&mut s);
        gui(&mut s, save);
        assert!(s.hosts.contains("fx", 7));
        assert_eq!(s.undo.len(), 1);
        gui(&mut s, json!({"op":"keep_draft","revision":null}));
        close(&mut s, pipe);
        expect_release(&mut s);
        assert_eq!(s.undo.len(), 1);
        let saved = s.plugins.index["fx"].load(&Store::beside(&s.path)).unwrap();
        assert_eq!(saved.controller, Some(vec![42]));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_interrupted_independent_workspace_reopens_only_for_the_enrolled_actor() {
    let (_dir, mut s) = managed();
    let package = s.output_base().to_owned();
    let original = fs::read(&package).unwrap();
    let pipe = desktop(&mut s);
    let actor = bind(&mut s, 2, None);
    gui(
        &mut s,
        json!({"op":"set_participant","actor_id":actor["actor_id"],"role":"editor"}),
    );
    let before = ok(s.socket_reply(2, "mcp", None, json!({"op":"get"})));
    let edit = json!({"op":"set_track","revision":before["revision"],"track":"keys","gain":-12});
    ok(s.socket_reply(2, "mcp", None, edit));
    let edited = ok(s.socket_reply(2, "mcp", None, json!({"op":"get"})));
    assert_ne!(edited["document"]["source"], before["document"]["source"]);
    assert!(edited["status"]["undo_id"].is_u64());
    // End the session with no Keep, Save or disconnect request.
    drop((s, pipe));

    let mut s = open(&package, Some("new"));
    let guest = bind(&mut s, 3, None);
    assert_eq!(guest["role"], "viewer");
    assert_ne!(guest["actor_id"], actor["actor_id"]);
    let clean = ok(s.socket_reply(3, "mcp", None, json!({"op":"get"})));
    assert_eq!(clean["document"]["source"], before["document"]["source"]);
    assert_eq!(clean["status"]["can_undo"], false);
    let resumed = bind(&mut s, 4, Some(&actor["credential"]));
    assert_eq!(resumed["role"], "editor");
    assert_eq!(resumed["actor_id"], actor["actor_id"]);
    assert!(resumed.get("credential").is_none());
    let restored = ok(s.socket_reply(4, "mcp", None, json!({"op":"get"})));
    assert_eq!(restored["document"]["source"], edited["document"]["source"]);
    assert_eq!(restored["status"]["undo_id"], edited["status"]["undo_id"]);
    assert_eq!(restored["draft"]["workspace"], "independent");
    assert_eq!(restored["package"]["dirty"], true);
    let denied = s.socket_reply(
        4,
        "mcp",
        None,
        json!({"op":"save_package","revision":restored["revision"]}),
    );
    assert_eq!(denied["code"], "denied");
    assert_eq!(fs::read(package).unwrap(), original);
}
