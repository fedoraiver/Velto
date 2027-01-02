//! Private control-thread bridge. A child desktop can narrow an approved
//! frame's map. Only a match returned by that frame can move project history.
use super::super::ara::EditorKeys;
use super::Session;
#[cfg(test)]
use crate::plugins::host::Hosts;
use crate::{
    api::Command,
    model::keyboard::editor::{self, DesktopReply, History, Query, Shortcut},
    plugins::host::{EditorDesktop, Key},
};
use std::{
    io,
    process::{Child, ChildStdin, ChildStdout, Command as Process, Stdio},
    sync::{
        Arc, Mutex, TryLockError,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const LEASE: Duration = Duration::from_millis(400);

fn history_command(
    action: History,
    revision: u64,
    managed: bool,
    authorize: impl FnOnce(&Command) -> super::Outcome<()>,
) -> super::Outcome<Command> {
    let command = match action {
        History::Undo => Command::Undo {
            transaction_id: None,
            revision,
        },
        History::Redo => Command::Redo {
            transaction_id: None,
            revision,
        },
    };
    if managed {
        authorize(&command)?;
    }
    Ok(command)
}

#[test]
fn native_callback_authorizes_the_exact_history_command_before_dispatch() {
    for action in [History::Undo, History::Redo] {
        let check = |command: &Command| {
            assert!(matches!(
                (action, command),
                (
                    History::Undo,
                    Command::Undo {
                        transaction_id: None,
                        revision: 81
                    }
                ) | (
                    History::Redo,
                    Command::Redo {
                        transaction_id: None,
                        revision: 81
                    }
                )
            ));
        };
        let result = history_command(action, 81, true, |command| {
            check(command);
            Err(super::denied())
        });
        assert!(matches!(result, Err(("denied", _))));
        let allowed = history_command(action, 81, true, |command| {
            check(command);
            Ok(())
        });
        check(&allowed.unwrap());
        let direct = history_command(action, 81, false, |_| panic!("No managed participant"));
        check(&direct.unwrap());
    }
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
#[test]
fn audio_unit_default_scope_requires_the_verified_desktop_without_scanning() {
    use serde_json::Value;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.velto");
    std::fs::write(
        &path,
        "velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\nfinish\n",
    )
    .unwrap();
    let mut session = Session::open(path, dir.path().join("settings.json"));
    let pipe = session.simulated_desktop();
    pipe.send(Ok(DesktopReply::Connected(41))).unwrap();
    session.poll_editor_bindings();
    for (source, nonce) in [
        ("cli", Some(41)),
        ("gui", None),
        ("gui", Some(42)),
        ("gui", Some(41)),
    ] {
        let page: Value = serde_json::from_str(&session.dispatch_socket(
            1,
            Command::ListPlugins {
                include_preview: false,
            },
            source,
            nonce,
        ))
        .unwrap();
        let result = &page["result"];
        if source == "gui" && nonce == Some(41) {
            assert_eq!(result["can_discover"], true);
            assert_eq!(result["audio_unit_registry"], true);
            assert!(
                result["search_paths"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|r| matches!(r["format"].as_str(), Some("vst3" | "vst2" | "clap")))
            );
        } else {
            assert!(result.get("can_discover").is_none());
            assert!(result.get("audio_unit_registry").is_none());
        }
        assert!(!session.discovery.busy());
    }
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
#[path = "binding_tests.rs"]
mod tests;

#[test]
fn editor_reconnect_discards_stale_binding_replies() {
    let (tx, requests) = mpsc::sync_channel(1);
    let (replies, rx) = mpsc::sync_channel(1);
    let mut pipe = Desktop {
        tx,
        rx,
        challenge: Some(1),
        midi_challenge: None,
        active: None,
        pending: None,
    };
    let query = Query {
        instance: "fx".into(),
        generation: 7,
        revision: 5,
        desktop: 3,
        track: None,
        clip: None,
        playing: false,
        can_undo: true,
        can_redo: false,
    };
    let mut hosts = Hosts::default();
    let now = Instant::now();
    let mut poll = |pipe: &mut Desktop| {
        assert_eq!(pipe.poll(&mut hosts, Some(query.clone()), now), Ok(None));
        assert_eq!(requests.try_recv().unwrap(), query);
    };
    let reply = || {
        replies
            .try_send(Ok(DesktopReply::Bindings(vec![Shortcut {
                action: History::Undo,
                steps: [1, 0, 0, 0, 0, 0, 0, 0],
            }])))
            .unwrap();
    };
    poll(&mut pipe);
    reply();
    poll(&mut pipe);
    assert!(pipe.active.is_some());
    pipe.expire_bindings(&mut hosts);
    assert!(pipe.active.is_none());
    reply();
    // Even an identical query from the next socket needs a new reply.
    assert_eq!(pipe.poll(&mut hosts, Some(query), now), Ok(None));
    assert!(pipe.active.is_none());
}

struct Active {
    query: Query,
    epoch: u64,
    map: Vec<Shortcut>,
    refreshed: Instant,
}

struct Pending {
    query: Query,
    cancelled: bool,
    sent: Instant,
    hit: Option<Key>,
}

pub(super) struct Desktop {
    tx: mpsc::SyncSender<Query>,
    rx: mpsc::Receiver<Result<DesktopReply, ()>>,
    challenge: Option<u128>,
    midi_challenge: Option<u128>,
    pending: Option<Pending>,
    active: Option<Active>,
}

fn desktop_command(port: u16) -> io::Result<Process> {
    let exe = std::env::current_exe()?
        .with_file_name(format!("velto-gui{}", std::env::consts::EXE_SUFFIX));
    let mut cmd = Process::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.env_remove("VELTO_MANAGER_TOKEN")
        .args(["--port", &port.to_string(), "--editor-bindings"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    Ok(cmd)
}

#[test]
fn managed_desktop_command_uses_the_private_pipe_without_manager_credentials() {
    let command = desktop_command(41739).unwrap();
    assert!(
        command
            .get_args()
            .eq(["--port", "41739", "--editor-bindings"])
    );
    assert!(
        command
            .get_envs()
            .any(|(key, value)| key == "VELTO_MANAGER_TOKEN" && value.is_none())
    );
}

#[test]
fn placement_needs_the_verified_gui_socket_and_a_live_desktop_child() {
    use serde_json::{Value, json};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.velto");
    std::fs::write(
        &path,
        "velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\nfinish\n",
    )
    .unwrap();
    let mut session = Session::open(path, dir.path().join("settings.json"));
    let revision = session.doc.revision;
    let request = json!({"op":"place_plugin_editor","instance":"fx","generation":7,
        "revision":revision,"surface":null});
    let command = || serde_json::from_value::<Command>(request.clone()).unwrap();
    for key in ["hwnd", "pid", "desktop_pid", "trusted_desktop", "parent"] {
        let mut bad = request.clone();
        bad[key] = json!(1);
        assert!(serde_json::from_value::<Command>(bad).is_err());
    }
    let replies = session.simulated_desktop();
    replies.send(Ok(DesktopReply::Connected(41))).unwrap();
    session.poll_editor_bindings();
    assert!(session.desktop_plugin_request(&command(), "gui", Some(41)));
    for (source, challenge) in [
        ("gui", None),
        ("gui", Some(42)),
        ("cli", Some(41)),
        ("mcp", Some(41)),
        ("client", Some(41)),
    ] {
        assert!(!session.desktop_plugin_request(&command(), source, challenge));
    }
    // A simulated pipe has no OS child. Even the matching socket must fail.
    let reply: Value =
        serde_json::from_str(&session.dispatch_socket(1, command(), "gui", Some(41))).unwrap();
    assert_eq!(reply["code"], "denied");
    assert!(session.editor_desktop().unwrap().is_none());
    assert!(!session.hosts.has_editor_surfaces());
    assert_eq!(session.doc.revision, revision);
    assert!(session.undo.is_empty() && session.redo.is_empty());
    replies.send(Err(())).unwrap();
    session.poll_editor_bindings();
    assert!(!session.desktop_plugin_request(&command(), "gui", Some(41)));
}

impl Session {
    // The pipe identifies the socket. Only the engine's retained child handle
    // identifies the process. Never infer either identity from request fields.
    pub(in super::super) fn editor_desktop(&self) -> super::Outcome<Option<EditorDesktop>> {
        let Some(connection) = self.desktop_connection else {
            return Ok(None);
        };
        if self
            .editors
            .desktop
            .as_ref()
            .and_then(|pipe| pipe.challenge)
            .is_none()
        {
            return Ok(None);
        }
        let Some(process) = self.editors.desktop_process.upgrade() else {
            return Ok(None);
        };
        let mut child = match process.try_lock() {
            Ok(child) => child,
            Err(TryLockError::WouldBlock) => {
                return Err(("busy", "Desktop verification in progress.".into()));
            }
            Err(TryLockError::Poisoned(_)) => return Ok(None),
        };
        Ok(matches!(child.try_wait(), Ok(None)).then(|| EditorDesktop {
            connection,
            pid: child.id(),
        }))
    }

    pub(in crate::session) fn desktop_matches(&self, challenge: u128) -> bool {
        self.editors
            .desktop
            .as_ref()
            .is_some_and(|pipe| pipe.challenge == Some(challenge))
    }

    pub(in crate::session) fn desktop_midi_matches(&self, challenge: u128) -> bool {
        self.editors
            .desktop
            .as_ref()
            .is_some_and(|pipe| pipe.midi_challenge == Some(challenge))
    }

    #[cfg(test)]
    pub(in crate::session) fn simulated_desktop(
        &mut self,
    ) -> mpsc::SyncSender<Result<DesktopReply, ()>> {
        let (tx, _) = mpsc::sync_channel(1);
        let (replies, rx) = mpsc::sync_channel(1);
        // The simulated child exits successfully when its pipe closes.
        self.track_desktop_exit(Arc::new(AtomicBool::new(true)));
        self.editors.desktop = Some(Desktop {
            tx,
            rx,
            challenge: None,
            midi_challenge: None,
            pending: None,
            active: None,
        });
        replies
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(crate) fn reopen_desktop(
        &mut self,
        port: u16,
        project: &[u8; 32],
        manifest: Option<&str>,
    ) -> Result<bool, String> {
        // Check the live document here, in the same queue as Open and New.
        if crate::identity::path_key(&self.path) != *project {
            return Err("The running engine has a different project open.".into());
        }
        if !self.desktop_manifest_matches(manifest) {
            return Err("The trusted action manifest changed or its approval was revoked.".into());
        }
        self.show_desktop(|session| session.launch_desktop(port))
            .map_err(|e| format!("Could not reopen the desktop: {e}"))
    }

    pub(in crate::session) fn managed_desktop_pid(&self) -> Option<u32> {
        let process = self.editors.desktop_process.upgrade()?;
        let mut child = process.try_lock().ok()?;
        child.try_wait().ok()?.is_none().then(|| child.id())
    }

    pub(crate) fn managed_desktop_open(&self) -> bool {
        self.editors.desktop.is_some() || self.editors.desktop_process.upgrade().is_some()
    }

    pub(in crate::session) fn editor_request_pending(&self) -> bool {
        self.editors.pending.is_some() || self.editors.opening.is_some()
    }

    pub(in crate::session) fn show_desktop(
        &mut self,
        launch: impl FnOnce(&mut Self) -> io::Result<()>,
    ) -> io::Result<bool> {
        if self.managed_desktop_open() {
            // Foreground activation is best effort. Even a starting window or
            // a child whose pipe has failed still owns this desktop slot.
            #[cfg(all(windows, target_arch = "x86_64"))]
            if let Some(process) = self.editors.desktop_process.upgrade()
                && let Ok(mut child) = process.try_lock()
                && matches!(child.try_wait(), Ok(None))
            {
                crate::desktop_focus::focus(&child);
            }
            return Ok(false);
        }
        launch(self)?;
        Ok(true)
    }

    pub(crate) fn launch_desktop(&mut self, port: u16) -> io::Result<()> {
        let mut command = desktop_command(port)?;
        let (tx, requests) = mpsc::sync_channel(1);
        let (replies, rx) = mpsc::sync_channel(1);
        let closed = replies.clone();
        let success = Arc::new(AtomicBool::new(false));
        let exit = Arc::clone(&success);
        // Reserve both threads before spawning a window. A failed launch
        // drops the senders and leaves no untracked child on a retry.
        let (reader, output) = mpsc::channel::<ChildStdout>();
        let (writer, start) = mpsc::channel::<(Arc<Mutex<Child>>, ChildStdin)>();
        // A connection may arrive when no editor is open or while a map is
        // outstanding. Keep reads independent of the query writer.
        thread::Builder::new()
            .name("desktop-replies".into())
            .spawn(move || {
                let Ok(mut output) = output.recv() else {
                    return;
                };
                loop {
                    let reply = editor::read(&mut output).map_err(|_| ());
                    let failed = reply.is_err();
                    if replies.send(reply).is_err() || failed {
                        break;
                    }
                }
            })?;
        thread::Builder::new()
            .name("desktop-bindings".into())
            .spawn(move || {
                let Ok((process, mut input)) = start.recv() else {
                    return;
                };
                loop {
                    let query = match requests.recv_timeout(LEASE) {
                        Ok(q) => q,
                        Err(mpsc::RecvTimeoutError::Timeout)
                            if matches!(process.lock().unwrap().try_wait(), Ok(None)) =>
                        {
                            continue;
                        }
                        Err(_) => break,
                    };
                    if editor::write(&mut input, &query).is_err() {
                        break;
                    }
                }
                drop(input);
                // Either half of the inherited channel can revoke the grant.
                let _ = closed.send(Err(()));
                // Pipe errors and socket disconnects do not prove that the
                // user closed the project. Only the child can confirm exit.
                if process.lock().unwrap().wait().is_ok_and(|s| s.success()) {
                    exit.store(true, Ordering::Release);
                }
            })?;
        let mut child = command.spawn()?;
        let input = child.stdin.take().unwrap();
        let output = child.stdout.take().unwrap();
        // A broken binding pipe revokes grants, but the window may still be open.
        let process = Arc::new(Mutex::new(child));
        self.editors.desktop_process = Arc::downgrade(&process);
        self.track_desktop_exit(success);
        writer.send((process, input)).unwrap();
        reader.send(output).unwrap();
        self.editors.desktop = Some(Desktop {
            tx,
            rx,
            challenge: None,
            midi_challenge: None,
            pending: None,
            active: None,
        });
        Ok(())
    }

    fn binding_query(&self) -> Option<Query> {
        if self.doc.error.is_some() || self.editors.pending.is_some() {
            return None;
        }
        if let Some(query) = self.ara_binding_query() {
            return Some(query);
        }
        let t = self
            .editors
            .approved
            .iter()
            .find(|t| self.hosts.editor_info(&t.instance, t.generation) == Some(true))?;
        if !self.editors.grants.allows(t.generation, self.draft_epoch()) {
            return None;
        }
        Some(Query {
            instance: t.instance.clone(),
            generation: t.generation,
            revision: self.doc.revision,
            desktop: self.settings.desktop_id()?,
            track: self.state.track.clone(),
            clip: self.state.clip.clone(),
            playing: self.state.playing,
            can_undo: !self.undo.is_empty(),
            can_redo: !self.redo.is_empty(),
        })
    }

    pub(in crate::session) fn poll_editor_bindings(&mut self) {
        self.poll_desktop_replies();
        // Poll even after a disconnect so a hidden editor can be detached.
        // A transient child lock contention just defers the handoff.
        if self.hosts.has_editor_surfaces()
            && let Ok(desktop) = self.editor_desktop()
        {
            self.hosts.poll_editor_surfaces(desktop, self.doc.revision);
        }
    }

    fn poll_desktop_replies(&mut self) {
        self.editors
            .approved
            .retain(|t| self.hosts.editor_info(&t.instance, t.generation).is_some());
        let query = self.binding_query();
        let Some(pipe) = &mut self.editors.desktop else {
            return;
        };
        let previous = pipe.challenge;
        let mut editors = (&mut self.hosts, &mut self.ara);
        match pipe.poll(&mut editors, query, Instant::now()) {
            Err(()) => {
                pipe.revoke(&mut editors);
                self.editors.desktop = None;
                self.editors.approved.clear();
                self.editors.history.clear();
                self.release_desktop_devices();
            }
            Ok(Some((q, action))) => {
                let revision = q.revision;
                self.refresh();
                if self.binding_query().as_ref() != Some(&q) {
                    return;
                }
                let result = history_command(action, revision, self.managed.is_some(), |command| {
                    self.check_native_desktop(command)
                })
                .and_then(|command| self.run_command(command, "gui"));
                // Native frames have no request socket. Only the verified
                // desktop's next sync may consume these bounded receipts.
                let feedback = match &result {
                    Ok(reply) => {
                        serde_json::json!({"ok":true, "result":{"history":reply["history"]}})
                    }
                    Err((code, error)) => {
                        serde_json::json!({"ok":false, "code":code, "error":crate::model::history::diagnostic(error), "revision":revision})
                    }
                };
                if self.editors.history.len() == 20 {
                    self.editors.history.pop_front();
                }
                self.editors.history.push_back(feedback);
                if let Err((_, error)) = result
                    && let Some(t) = self
                        .editors
                        .approved
                        .iter()
                        .find(|t| t.instance == q.instance && t.generation == q.generation)
                {
                    self.editors.failure = Some((
                        super::Target {
                            revision,
                            ..t.clone()
                        },
                        error,
                    ));
                }
            }
            Ok(None) if pipe.challenge != previous => {
                self.editors.history.clear();
                self.release_desktop_devices();
            }
            Ok(None) => {}
        }
    }
}

impl Desktop {
    pub(super) fn expire_bindings(&mut self, hosts: &mut impl EditorKeys) {
        if let Some(pending) = &mut self.pending {
            pending.cancelled = true;
        }
        self.revoke(hosts);
    }

    fn revoke(&mut self, hosts: &mut impl EditorKeys) {
        if let Some(a) = self.active.take() {
            hosts.bind_editor(&a.query.instance, a.query.generation, 0, vec![]);
        }
    }

    fn poll(
        &mut self,
        hosts: &mut impl EditorKeys,
        query: Option<Query>,
        now: Instant,
    ) -> Result<Option<(Query, History)>, ()> {
        if self.active.as_ref().is_some_and(|a| {
            Some(&a.query) != query.as_ref() || now.duration_since(a.refreshed) >= LEASE
        }) {
            self.revoke(hosts);
        }
        if let Some(p) = &mut self.pending
            && query.as_ref() != Some(&p.query)
        {
            // Invalidate a reply even if the same frame regains focus later.
            p.cancelled = true;
        }
        let map = match self.rx.try_recv() {
            Ok(Ok(DesktopReply::Bindings(map))) => Some(map),
            Ok(Ok(DesktopReply::Connected(challenge))) => {
                self.challenge = Some(challenge);
                None
            }
            Ok(Ok(DesktopReply::MidiConnected(challenge))) => {
                self.midi_challenge = Some(challenge);
                None
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Ok(Err(())) | Err(mpsc::TryRecvError::Disconnected) => return Err(()),
        };
        if let Some(map) = map {
            let p = self.pending.take().ok_or(())?;
            if !p.cancelled && now.duration_since(p.sent) < LEASE {
                if map.len() > editor::MAX_SHORTCUTS
                    || map.iter().any(|b| {
                        b.steps[0] == 0
                            || match b.action {
                                History::Undo => !p.query.can_undo,
                                History::Redo => !p.query.can_redo,
                            }
                    })
                {
                    return Err(());
                }
                if self.active.as_ref().is_some_and(|a| a.map != map) {
                    self.revoke(hosts);
                }
                if let Some(a) = &mut self.active {
                    a.refreshed = now;
                    // A fresh desktop resolution *after* the match must agree.
                    // Spend before dispatch, including when the project write fails.
                    if let Some(hit) = p.hit
                        && hit.epoch == a.epoch
                        && let Some(binding) = map.get(hit.index)
                    {
                        self.revoke(hosts);
                        return Ok(Some((p.query, binding.action)));
                    }
                } else if !map.is_empty() {
                    let epoch = rand::random_range(1..=u64::MAX);
                    hosts.bind_editor(
                        &p.query.instance,
                        p.query.generation,
                        epoch,
                        map.iter().map(|b| b.steps).collect(),
                    );
                    self.active = Some(Active {
                        query: p.query,
                        epoch,
                        map,
                        refreshed: now,
                    });
                }
            }
        }
        if self.pending.is_none()
            && let Some(q) = query
        {
            let hit = hosts.editor_keys(&q.instance, q.generation);
            self.tx.try_send(q.clone()).map_err(|_| ())?;
            self.pending = Some(Pending {
                query: q,
                cancelled: false,
                sent: now,
                hit,
            });
        }
        Ok(None)
    }
}
