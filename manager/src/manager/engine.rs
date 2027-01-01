//! Launch the adjacent engine and verify its endpoint before management.
use super::{
    Action, Backend, Directory, Endpoint, Error, OpenMode, Registration, Result, TOKEN,
    engine_command, read_line, registry::Registry,
};
use serde_json::{Value, json};
use std::{
    io::{self, BufReader},
    net::{Ipv4Addr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tungstenite::Message;

#[cfg(windows)]
use super::peer::{self, Identity};
#[cfg(windows)]
use std::os::windows::io::AsHandle;
#[cfg(target_os = "macos")]
use velto_local::manager::{self as local, Program};

pub(super) struct Engines {
    #[cfg(windows)]
    me: Identity,
    #[cfg(target_os = "macos")]
    children: std::cell::RefCell<Vec<Child>>,
    registry: Registry,
}

impl OpenMode {
    fn launch_flags(self) -> &'static [&'static str] {
        match self {
            Self::Open => &[],
            Self::Create => &["--create"],
            Self::ClaimOwner => &["--create", "--claim-owner"],
        }
    }
}

impl Directory<Engines> {
    pub(super) fn load(#[cfg(windows)] me: &Identity) -> Result<Self> {
        let registry = Registry::open()?;
        Ok(Self {
            entries: registry.load()?,
            backend: Engines {
                #[cfg(windows)]
                me: me.clone(),
                #[cfg(target_os = "macos")]
                children: std::cell::RefCell::new(Vec::new()),
                registry,
            },
            dirty: false,
        })
    }
}

fn success(mut reply: Value) -> Result<Value> {
    match reply["ok"].as_bool() {
        Some(true) if reply.get("result").is_some() => Ok(reply["result"].take()),
        Some(false) => Err(Error::new(
            reply["code"].as_str().unwrap_or("engine_error"),
            reply["error"]
                .as_str()
                .unwrap_or("The engine refused this request."),
        )),
        _ => Err(Error::stale()),
    }
}

fn ready(
    line: Value,
    matches_project: impl FnOnce(&Path) -> bool,
    id: &str,
    pid: u32,
) -> Result<Endpoint> {
    let result = if line.get("ok").is_some() {
        success(line)?
    } else {
        line
    };
    let endpoint: Endpoint = serde_json::from_value(result).map_err(|_| Error::stale())?;
    if endpoint.build != crate::model::build_info() {
        return Err(Error::build());
    }
    if endpoint.session_id != id
        || endpoint.port == 0
        || endpoint.pid != pid
        || !endpoint.project.is_absolute()
        || !matches_project(&endpoint.project)
    {
        return Err(Error::stale());
    }
    Ok(endpoint)
}

fn startup_line(rx: mpsc::Receiver<Result<Value>>, timeout: Duration) -> Result<Value> {
    match rx.recv_timeout(timeout) {
        Ok(line) => line,
        Err(mpsc::RecvTimeoutError::Timeout) => Err(Error::new(
            "timeout",
            "Timed out waiting for the managed engine.",
        )),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(Error::new(
            "manager_io",
            "The managed engine startup reader disconnected.",
        )),
    }
}

fn finish_startup<T>(result: Result<T>, cancel: impl FnOnce() -> io::Result<()>) -> Result<T> {
    result.map_err(|mut error| {
        if let Err(failure) = cancel() {
            error
                .message
                .push_str(&format!(" Managed engine cleanup failed: {failure}"));
        }
        error
    })
}

fn cancel_pending(child: &mut Child, #[cfg(windows)] me: &Identity) -> io::Result<()> {
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    // Verify a duplicate of the spawn handle. Never reopen a PID from a
    // startup reply or the registry to terminate a process.
    #[cfg(windows)]
    let killed = me
        .verify_engine(child.as_handle().try_clone_to_owned()?)
        .and_then(|_| child.kill());
    // Only this Child can reap the spawned Unix process. Its PID cannot be
    // recycled while it is still pending, even if it has already exited.
    #[cfg(target_os = "macos")]
    let killed = child.kill();
    if let Err(error) = killed {
        // The child may have exited while reporting a startup error.
        return match child.try_wait()? {
            Some(_) => Ok(()),
            None => Err(error),
        };
    }
    // Windows terminates asynchronously. Wait for the lock to be released,
    // but do not stall the manager indefinitely on pending kernel I/O.
    let deadline = Instant::now() + Duration::from_secs(2);
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
impl Engines {
    pub(super) fn reap(&self) {
        self.children
            .borrow_mut()
            .retain_mut(|child| !matches!(child.try_wait(), Ok(Some(_))));
    }
}

impl Backend for Engines {
    #[cfg(target_os = "macos")]
    fn case_sensitive(&self, parent: &Path) -> bool {
        velto_local::manager::case_sensitive(parent)
    }
    fn same_project(&self, a: &Path, b: &Path) -> bool {
        velto_local::project_lock::same_project(a, b)
    }

    fn gone(&self, entry: &Registration) -> bool {
        #[cfg(windows)]
        let gone = matches!(peer::original(entry.endpoint.pid, entry.created), Ok(None));
        #[cfg(target_os = "macos")]
        let gone = matches!(
            local::original(entry.endpoint.pid, entry.created),
            Ok(false)
        );
        gone
    }

    fn save(&self, entries: &[Registration]) -> Result<()> {
        Ok(self.registry.save(entries)?)
    }

    fn launch(
        &self,
        project: &Path,
        settings: Option<&Path>,
        mode: OpenMode,
        media_dirs: &[PathBuf],
    ) -> Result<Registration> {
        let id = format!("s_{:032x}", rand::random::<u128>());
        let token = format!(
            "{:032x}{:032x}",
            rand::random::<u128>(),
            rand::random::<u128>()
        );
        let mut command = engine_command()?;
        crate::model::manager::verify_engine_build(Path::new(command.get_program()))
            .map_err(|_| Error::build())?;
        command
            .arg(project)
            .args(["--managed", &id, "--port", "0"])
            .args(mode.launch_flags())
            .env(TOKEN, &token)
            .stdout(Stdio::piped());
        if let Some(path) = settings {
            command.arg("--settings").arg(path);
        }
        for dir in media_dirs {
            command.arg("--media-dir").arg(dir);
        }
        let mut child = command.spawn()?;
        let startup = (|| {
            #[cfg(windows)]
            let created = peer::created(&child)?;
            let stdout = child.stdout.take().ok_or_else(Error::stale)?;
            let (tx, rx) = mpsc::channel();
            thread::Builder::new()
                .name("engine-ready".into())
                .spawn(move || {
                    let _ = tx.send(read_line(BufReader::new(stdout)));
                })?;
            let line = startup_line(rx, Duration::from_secs(30))?;
            let endpoint = ready(
                line,
                |actual| {
                    // A new target already has a canonical parent. A redirect
                    // during startup must not authorize a different path.
                    (mode != OpenMode::ClaimOwner || project == actual)
                        && self.same_project(project, actual)
                },
                &id,
                child.id(),
            )?;
            #[cfg(target_os = "macos")]
            let created = local::verify(child.id(), Program::Engine, Some(std::process::id()))?;
            Ok((endpoint, created))
        })();
        let (endpoint, created) = finish_startup(startup, || {
            #[cfg(windows)]
            let result = cancel_pending(&mut child, &self.me);
            #[cfg(target_os = "macos")]
            let result = cancel_pending(&mut child);
            result
        })?;
        #[cfg(target_os = "macos")]
        self.children.borrow_mut().push(child);
        Ok(Registration {
            endpoint,
            created,
            settings: settings.map(Path::to_owned),
            media_dirs: media_dirs.to_vec(),
            token,
        })
    }

    #[cfg(target_os = "macos")]
    fn confirm_desktop(&self, engine: u32, desktop: u32, saved_as: bool) -> Result<()> {
        let unconfirmed = || {
            Error::new(
                "desktop_unconfirmed",
                "The project window could not be confirmed.",
            )
        };
        let start =
            local::verify(desktop, Program::Desktop, Some(engine)).map_err(|_| unconfirmed())?;
        // Save As sends its own identity-bound request from the original GUI.
        if !saved_as && !crate::model::manager::macos::focus(desktop, None).unwrap_or(false) {
            return Err(unconfirmed());
        }
        if local::verify(desktop, Program::Desktop, Some(engine)).ok() != Some(start) {
            return Err(unconfirmed());
        }
        Ok(())
    }

    fn control(&self, entry: &Registration, action: Action) -> Result<Value> {
        let endpoint = &entry.endpoint;
        #[cfg(windows)]
        let _process = {
            let handle = peer::original(endpoint.pid, entry.created)?.ok_or_else(Error::stale)?;
            self.me.verify_engine(handle)?
        };
        #[cfg(target_os = "macos")]
        if local::verify(endpoint.pid, Program::Engine, None)? != entry.created {
            return Err(Error::stale());
        }
        let addr = (Ipv4Addr::LOCALHOST, endpoint.port);
        let stream = TcpStream::connect_timeout(&addr.into(), Duration::from_secs(1))?;
        let timeout = Some(Duration::from_secs(5));
        stream.set_read_timeout(timeout)?;
        stream.set_write_timeout(timeout)?;
        stream.set_nodelay(true)?;
        #[cfg(windows)]
        peer::check_connection(&stream, endpoint.pid)?;
        // The shared Client hides the connected socket. Use the same endpoint
        // on the verified stream, without reconnecting after the PID check.
        let url = format!("ws://127.0.0.1:{}{}", endpoint.port, crate::model::ENDPOINT);
        let (mut ws, _) = tungstenite::client(url, stream).map_err(|_| Error::stale())?;
        #[cfg(target_os = "macos")]
        crate::model::manager::macos::check_connection(
            ws.get_ref(),
            endpoint.pid,
            Some(entry.created),
        )?;
        let request = json!({
            "op":"manage_session",
            "session_id":endpoint.session_id,
            "token":entry.token,
            "action":match action {
                Action::Status => "status",
                Action::ClaimOwner => "claim_owner",
                Action::ValidatePackage => "validate_package",
                Action::Show => "show",
                Action::Close => "close",
            }
        });
        // Do not include the frame or tungstenite's send error in diagnostics.
        ws.send(Message::text(request.to_string()))
            .map_err(|_| Error::stale())?;
        let Ok(Message::Text(text)) = ws.read() else {
            return Err(Error::new(
                "unavailable",
                "The managed engine did not respond.",
            ));
        };
        success(serde_json::from_str(&text).map_err(|_| Error::stale())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_owner_creation_enables_the_startup_claim() {
        assert!(OpenMode::Open.launch_flags().is_empty());
        assert_eq!(OpenMode::Create.launch_flags(), ["--create"]);
        assert_eq!(
            OpenMode::ClaimOwner.launch_flags(),
            ["--create", "--claim-owner"]
        );
    }

    #[test]
    fn timeout_cancels_pending_startup_before_a_late_reply() {
        let (tx, rx) = mpsc::channel();
        let mut cancelled = false;
        let err = finish_startup(startup_line(rx, Duration::ZERO), || {
            cancelled = true;
            Ok(())
        })
        .unwrap_err();
        assert_eq!(err.code, "timeout");
        assert!(cancelled);
        assert!(tx.send(Ok(json!({"ok":true}))).is_err());
    }

    #[test]
    fn startup_distinguishes_disconnection_from_timeout_and_preserves_errors() {
        let (tx, rx) = mpsc::channel();
        drop(tx);
        let err = finish_startup(startup_line(rx, Duration::ZERO), || {
            Err(io::ErrorKind::PermissionDenied.into())
        })
        .unwrap_err();
        assert_eq!(err.code, "manager_io");
        assert!(err.message.contains("disconnected"));
        assert!(err.message.contains("cleanup failed"));

        let (tx, rx) = mpsc::channel();
        let reply = json!({"ok":false,"code":"open_failed","error":"In use."});
        tx.send(Ok(reply)).unwrap();
        let result = startup_line(rx, Duration::ZERO).and_then(success);
        let err = finish_startup(result, || Ok(())).unwrap_err();
        assert_eq!(err.code, "open_failed");
        assert_eq!(err.message, "In use.");
    }

    #[test]
    fn queued_ready_reply_transfers_ownership_even_at_the_deadline() {
        let (tx, rx) = mpsc::channel();
        let project = super::super::tests::score();
        let row = json!({"project":project,"pid":13,"session_id":"s_test","port":54500,
            "build":crate::model::build_info()});
        tx.send(Ok(row)).unwrap();
        let result = startup_line(rx, Duration::ZERO)
            .and_then(|line| ready(line, |path| path == project, "s_test", 13));
        let endpoint = finish_startup(result, || panic!("Cancelled a ready engine")).unwrap();
        assert_eq!(endpoint.port, 54500);
    }

    #[test]
    fn startup_requires_a_matching_live_child_and_allocated_port() {
        let project = super::super::tests::score();
        let row = json!({"project":project,"pid":13,"session_id":"s_test","port":54500,
            "build":crate::model::build_info(),"desktop":false});
        let matches = |actual: &Path| actual == project;
        assert_eq!(
            ready(row.clone(), matches, "s_test", 13).unwrap().port,
            54500
        );
        for (field, value) in [
            ("pid", json!(14)),
            ("session_id", json!("stale")),
            ("port", json!(0)),
            ("port", json!(65536)),
            ("build", json!({"id":"older"})),
            ("project", json!("other.veltopack")),
        ] {
            let mut altered = row.clone();
            altered[field] = value;
            assert!(ready(altered, matches, "s_test", 13).is_err());
        }
        assert!(ready(json!({"ok":false,"result":row}), matches, "s_test", 13).is_err());
        assert!(success(json!({"result":true})).is_err());
        assert!(success(json!({"ok":true})).is_err());
        assert_eq!(
            success(json!({"ok":false,"code":"busy","error":"In use."}))
                .unwrap_err()
                .code,
            "busy"
        );
    }
}
