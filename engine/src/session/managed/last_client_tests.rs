//! Exercise managed exit through package leases, simulated sockets and the desktop pipe.
//! Poll only the components under test, without running the engine or opening devices.
use crate::{
    identity,
    model::keyboard::editor::DesktopReply,
    package_workspace::Workspace,
    project_lock::ProjectLock,
    session::{Session, files},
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
    let (_dir, mut s) = package(files::EMPTY, Some("temporary"));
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
    close(&mut s, pipe);
    s.disconnect(2);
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
        let (_dir, mut s, pipe) = hosted();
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
            json!({"revision":rev,"other_clients":false,"blocker":null})
        );
        assert!(s.hosts.contains("fx", 7));
        // A native edit after a clean probe must still block actual release.
        for action in ["open", "silent_controller", "close"] {
            s.hosts.silent_input(0, action);
        }
        bind(&mut s, 2, None);
        let result = gui(&mut s, request.clone());
        assert_eq!(result["other_clients"], true);
        assert!(result["blocker"].is_null());
        s.disconnect(2);
        let result = gui(&mut s, request);
        assert!(
            result["blocker"].as_str().is_some_and(|s| s.contains("fx")),
            "{result}"
        );
        close(&mut s, pipe);
        assert!(!s.managed_exit());
        assert!(s.hosts.contains("fx", 7));
        assert_eq!(s.doc.revision, rev);
        assert!(s.undo.is_empty() && s.redo.is_empty());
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
        let revision = s.doc.revision;
        bind(&mut s, 2, None);
        close(&mut s, pipe);
        assert!(!s.managed_exit());
        assert!(s.hosts.contains("fx", 7));
        s.pending_midi.reserve(1).unwrap();
        s.disconnect(2);
        assert!(!s.managed_exit());
        assert!(s.hosts.contains("fx", 7));
        s.pending_midi.unreserve();
        expect_release(&mut s);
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
