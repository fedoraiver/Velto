//! Launch the adjacent engine and verify its endpoint before management.
use super::{
    Action, Backend, Directory, Endpoint, Error, OpenMode, Registration, Result, TOKEN,
    engine_command,
    peer::{self, Identity},
    read_line,
    registry::Registry,
};
use serde_json::{Value, json};
use std::{
    io::{self, BufReader},
    net::{Ipv4Addr, TcpStream},
    os::windows::io::AsHandle,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tungstenite::Message;

pub(super) struct Engines<'a> {
    me: &'a Identity,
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

impl<'a> Directory<Engines<'a>> {
    pub(super) fn load(me: &'a Identity) -> Result<Self> {
        let registry = Registry::open()?;
        Ok(Self {
            entries: registry.load()?,
            backend: Engines { me, registry },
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

fn cancel_pending(child: &mut Child, me: &Identity) -> io::Result<()> {
    if child.try_wait()?.is_some() {
        return Ok(());
    }
    // Verify a duplicate of the spawn handle. Never reopen a PID from a
    // startup reply or the registry to terminate a process.
    let handle = child.as_handle().try_clone_to_owned()?;
    if let Err(error) = me.verify_engine(handle).and_then(|_| child.kill()) {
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

impl Backend for Engines<'_> {
    fn same_project(&self, a: &Path, b: &Path) -> bool {
        velto_local::project_lock::same_project(a, b)
    }

    fn gone(&self, entry: &Registration) -> bool {
        matches!(peer::original(entry.endpoint.pid, entry.created), Ok(None))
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
            Ok((endpoint, created))
        })();
        let (endpoint, created) = finish_startup(startup, || cancel_pending(&mut child, self.me))?;
        Ok(Registration {
            endpoint,
            created,
            settings: settings.map(Path::to_owned),
            media_dirs: media_dirs.to_vec(),
            token,
        })
    }

    fn control(&self, entry: &Registration, action: Action) -> Result<Value> {
        let endpoint = &entry.endpoint;
        let handle = peer::original(endpoint.pid, entry.created)?.ok_or_else(Error::stale)?;
        let _process = self.me.verify_engine(handle)?;
        let addr = (Ipv4Addr::LOCALHOST, endpoint.port);
        let stream = TcpStream::connect_timeout(&addr.into(), Duration::from_secs(1))?;
        let timeout = Some(Duration::from_secs(5));
        stream.set_read_timeout(timeout)?;
        stream.set_write_timeout(timeout)?;
        stream.set_nodelay(true)?;
        peer::check_connection(&stream, endpoint.pid)?;
        // The shared Client hides the connected socket. Use the same endpoint
        // on the verified stream, without reconnecting after the PID check.
        let url = format!("ws://127.0.0.1:{}{}", endpoint.port, crate::model::ENDPOINT);
        let (mut ws, _) = tungstenite::client(url, stream).map_err(|_| Error::stale())?;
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
        let project = Path::new(r"C:\Music\Score.veltopack");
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
        let project = Path::new(r"C:\Music\Score.veltopack");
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
