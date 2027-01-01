//! Per-user session discovery. Business operations and final close
//! authorization stay in the engine that owns the project.
mod engine;
#[cfg(windows)]
mod peer;
#[cfg_attr(target_os = "macos", path = "manager/macos/pipe.rs")]
mod pipe;
#[cfg_attr(target_os = "macos", path = "manager/macos/registry.rs")]
mod registry;
#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::{
    env,
    io::{self, BufRead, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

type Result<T> = std::result::Result<T, Error>;
const TOKEN: &str = "VELTO_MANAGER_TOKEN";

#[derive(Debug)]
struct Error {
    code: String,
    message: String,
}

impl Error {
    fn new(code: &str, message: &str) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    fn build() -> Self {
        Self::new(
            "build_mismatch",
            "The running Velto process belongs to a different build.",
        )
    }

    fn stale() -> Self {
        Self::new(
            "stale_session",
            "The registered engine identity could not be verified.",
        )
    }

    fn exists() -> Self {
        Self::new(
            "already_exists",
            "Creation requires a new .veltopack path with no existing session.",
        )
    }

    fn reply(self) -> Value {
        json!({"ok":false, "code":self.code, "error":self.message})
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::new("manager_io", &error.to_string())
    }
}

fn reply(result: Result<Value>) -> Value {
    match result {
        Ok(result) => json!({"ok":true, "result":result}),
        Err(error) => error.reply(),
    }
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    ListSessions {},
    OpenSession {
        project: PathBuf,
        expected_project_id: Option<String>,
        desktop: bool,
        #[serde(default)]
        create: bool,
        #[serde(default)]
        claim_owner: bool,
        settings: Option<PathBuf>,
        #[serde(default)]
        media_dirs: Vec<PathBuf>,
    },
    ShowSession {
        session_id: String,
    },
    CloseSession {
        session_id: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Endpoint {
    session_id: String,
    project: PathBuf,
    port: u16,
    pid: u32,
    build: Value,
}

// Only public session data belongs here. A successful owner claim adds its
// credential to the individual open reply, never to a status or registration.
#[derive(Serialize, Deserialize)]
struct Status {
    #[serde(flatten)]
    endpoint: Endpoint,
    project_id: Option<String>,
    desktop_pid: Option<u32>,
    desktop: bool,
    idle: bool,
    participants: u64,
    active: bool,
}

#[derive(Serialize, Deserialize)]
struct Registration {
    endpoint: Endpoint,
    created: u64,
    settings: Option<PathBuf>,
    media_dirs: Vec<PathBuf>,
    token: String,
}

fn background_command(path: &Path) -> Command {
    let mut command = Command::new(path);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command
        .env_remove(TOKEN)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

#[cfg(windows)]
const ENGINE: &str = "velto-engine.exe";
#[cfg(target_os = "macos")]
const ENGINE: &str = "velto-engine";
fn engine_command() -> io::Result<Command> {
    Ok(background_command(
        &env::current_exe()?.with_file_name(ENGINE),
    ))
}

fn start_server() -> io::Result<()> {
    background_command(&env::current_exe()?)
        .arg("--serve")
        .spawn()?;
    Ok(())
}

fn read_line(reader: impl BufRead) -> Result<Value> {
    const LIMIT: u64 = 512 * 1024;
    let mut line = Vec::new();
    reader.take(LIMIT + 1).read_until(b'\n', &mut line)?;
    if line.is_empty() || line.len() > LIMIT as usize {
        return Err(Error::new("bad_request", "Expected one bounded JSON line."));
    }
    serde_json::from_slice(&line).map_err(|_| Error::new("bad_request", "Expected a JSON object."))
}

pub(crate) fn request() -> std::result::Result<(), String> {
    #[cfg(windows)]
    velto_local::isolate_standard_pipes()?;
    let answer = read_line(io::stdin().lock())
        .and_then(|value| {
            serde_json::from_value(value)
                .map_err(|_| Error::new("bad_request", "Invalid session management request."))
        })
        .and_then(pipe::exchange)
        .unwrap_or_else(Error::reply);
    writeln!(io::stdout().lock(), "{answer}").map_err(|e| e.to_string())
}

pub(crate) fn run() -> std::result::Result<(), String> {
    #[cfg(windows)]
    let result = pipe::run(&peer::Identity::current().map_err(|e| e.to_string())?);
    #[cfg(target_os = "macos")]
    let result = pipe::run();
    result.map_err(|e| e.message)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenMode {
    Open,
    Create,
    ClaimOwner,
}

impl OpenMode {
    fn from_flags(desktop: bool, create: bool, claim_owner: bool) -> Result<Self> {
        match (desktop, create, claim_owner) {
            (false, true, true) => Ok(Self::ClaimOwner),
            (_, _, true) => Err(Error::new(
                "bad_request",
                "claim_owner requires create: true and desktop: false.",
            )),
            (_, true, false) => Ok(Self::Create),
            (_, false, false) => Ok(Self::Open),
        }
    }
}

fn check_package_path(path: &Path) -> Result<()> {
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("veltopack"))
        || path.components().any(|part| {
            matches!(part, Component::ParentDir)
                || matches!(part, Component::Normal(name) if name.as_encoded_bytes().contains(&b':'))
        })
        || velto_local::internal(path)
    {
        return Err(Error::new(
            "bad_request",
            "Expected an absolute .veltopack path outside private workspaces without traversal or streams.",
        ));
    }
    Ok(())
}

fn project_path(path: &Path, mode: OpenMode) -> Result<PathBuf> {
    check_package_path(path)?;
    let resolved = if mode == OpenMode::Open {
        let file = path.canonicalize()?;
        if !file.is_file() {
            return Err(Error::new("bad_request", "Expected a project file."));
        }
        file
    } else {
        // Reject even dangling links. Only the engine's exclusive create can
        // decide a race after this check. Never follow a new leaf to open it.
        match path.symlink_metadata() {
            Ok(_) => return Err(Error::exists()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let parent = path
            .parent()
            .ok_or_else(|| Error::new("bad_request", "Missing project directory."))?;
        let file = path
            .file_name()
            .ok_or_else(|| Error::new("bad_request", "Missing project name."))?;
        parent.canonicalize()?.join(file)
    };
    check_package_path(&resolved)?;
    velto_local::check_destination(&resolved).map_err(|e| Error::new("bad_request", &e))?;
    Ok(resolved)
}

fn media_roots(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    let mut roots = Vec::with_capacity(paths.len());
    for path in paths {
        if !path.is_absolute() || !path.is_dir() {
            return Err(Error::new(
                "bad_request",
                "Expected absolute media directory paths.",
            ));
        }
        roots.push(path.canonicalize()?);
    }
    roots.sort();
    roots.dedup();
    Ok(roots)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    Status,
    ClaimOwner,
    ValidatePackage,
    Show,
    Close,
}

trait Backend {
    fn same_project(&self, a: &Path, b: &Path) -> bool;
    #[cfg(target_os = "macos")]
    fn case_sensitive(&self, parent: &Path) -> bool;
    fn gone(&self, entry: &Registration) -> bool;
    fn save(&self, entries: &[Registration]) -> Result<()>;
    fn launch(
        &self,
        project: &Path,
        settings: Option<&Path>,
        mode: OpenMode,
        media_dirs: &[PathBuf],
    ) -> Result<Registration>;
    fn control(&self, entry: &Registration, action: Action) -> Result<Value>;
    #[cfg(target_os = "macos")]
    fn confirm_desktop(&self, engine: u32, desktop: u32, saved_as: bool) -> Result<()>;
}

struct Directory<B> {
    backend: B,
    entries: Vec<Registration>,
    dirty: bool,
}

impl<B: Backend> Directory<B> {
    fn persist(&mut self) -> Result<()> {
        if self.dirty {
            self.backend.save(&self.entries)?;
            self.dirty = false;
        }
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        let before = self.entries.len();
        self.entries.retain(|entry| !self.backend.gone(entry));
        self.dirty |= before != self.entries.len();
        self.persist()
    }

    fn handle(&mut self, request: Request) -> Result<Value> {
        self.refresh()?;
        match request {
            Request::ListSessions {} => {
                // One unresponsive or incompatible engine cannot disclose an
                // unverified endpoint or suppress the other healthy sessions.
                let sessions: Vec<_> = self
                    .entries
                    .iter()
                    .filter_map(|entry| self.status(entry, Action::Status).ok())
                    .collect();
                Ok(json!({"sessions":sessions}))
            }
            Request::OpenSession {
                project,
                expected_project_id,
                desktop,
                create,
                claim_owner,
                settings,
                media_dirs,
            } => {
                let mode = OpenMode::from_flags(desktop, create, claim_owner)?;
                if expected_project_id
                    .as_ref()
                    .is_some_and(|id| !desktop || create || !crate::model::identifier(id))
                {
                    return Err(Error::new(
                        "bad_request",
                        "An expected project ID requires opening an existing package on the desktop.",
                    ));
                }
                if settings.as_ref().is_some_and(|path| {
                    !path.is_absolute()
                        || !path
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
                }) {
                    return Err(Error::new(
                        "bad_request",
                        "Expected an absolute .json settings path.",
                    ));
                }
                self.open(
                    project_path(&project, mode)?,
                    desktop,
                    mode,
                    settings,
                    media_roots(media_dirs)?,
                    expected_project_id.as_deref(),
                )
            }
            Request::ShowSession { session_id } => self.show(self.find(&session_id)?, None),
            Request::CloseSession { session_id } => {
                let entry = self.find(&session_id)?;
                let status = self.status(entry, Action::Status)?;
                if !status.idle || status.active || status.participants != 0 {
                    return Err(Error::new("busy", "The session is still in use."));
                }
                // The engine rechecks at dispatch. Keep the record until
                // process exit is confirmed, including after a lost reply.
                self.backend.control(entry, Action::Close)?;
                Ok(json!({"session_id":session_id,"closing":true}))
            }
        }
    }

    fn find(&self, id: &str) -> Result<&Registration> {
        self.entries
            .iter()
            .find(|entry| entry.endpoint.session_id == id)
            .ok_or_else(|| Error::new("not_found", "No managed session has this ID."))
    }

    fn status(&self, entry: &Registration, action: Action) -> Result<Status> {
        if entry.endpoint.build != crate::model::build_info() {
            return Err(Error::build());
        }
        check_package_path(&entry.endpoint.project).map_err(|_| Error::stale())?;
        let result = self.backend.control(entry, action)?;
        let status: Status = serde_json::from_value(result).map_err(|_| Error::stale())?;
        if status.endpoint != entry.endpoint {
            return Err(Error::stale());
        }
        Ok(status)
    }

    fn show(&self, entry: &Registration, expected: Option<&str>) -> Result<Value> {
        let verify = |status: &Status| -> Result<()> {
            if expected.is_some() && status.project_id.as_deref() != expected {
                return Err(Error::new(
                    "project_mismatch",
                    "The package no longer has the expected project ID.",
                ));
            }
            Ok(())
        };
        verify(&self.status(entry, Action::Status)?)?;
        let shown = self.status(entry, Action::Show)?;
        verify(&shown)?;
        if (expected.is_some() || cfg!(target_os = "macos"))
            && (!shown.desktop || shown.desktop_pid.unwrap_or(0) == 0)
        {
            return Err(Error::new(
                "desktop_unconfirmed",
                "The new project window could not be confirmed.",
            ));
        }
        #[cfg(target_os = "macos")]
        self.backend.confirm_desktop(
            shown.endpoint.pid,
            shown.desktop_pid.ok_or_else(Error::stale)?,
            expected.is_some(),
        )?;
        Ok(json!(shown))
    }

    fn claim_owner(&self, entry: &Registration) -> Result<Value> {
        // The verified engine consumes this request once. Never retry a
        // lost reply or expose private control errors and extra fields.
        let failed = || Error::new("claim_failed", "Could not confirm project ownership.");
        let mut claim = self
            .backend
            .control(entry, Action::ClaimOwner)
            .map_err(|_| failed())?;
        let credential = claim["credential"].as_str().ok_or_else(failed)?;
        if credential == entry.token
            || credential.len() != 64
            || !credential
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(failed());
        }
        Ok(claim["credential"].take())
    }

    fn open(
        &mut self,
        project: PathBuf,
        desktop: bool,
        mode: OpenMode,
        settings: Option<PathBuf>,
        media_dirs: Vec<PathBuf>,
        expected: Option<&str>,
    ) -> Result<Value> {
        let mut reused = false;
        let entry = if let Some(entry) = self.entries.iter().find(|entry| {
            // A live registration can outlast a deleted project file.
            let registered = &entry.endpoint.project;
            if self.backend.same_project(registered, &project) {
                return true;
            }
            if mode == OpenMode::Open {
                return false;
            }
            #[cfg(target_os = "macos")]
            if let Some(parent) = project.parent() {
                return registered == &project
                    || (registered.parent() == Some(parent)
                        && registered
                            .as_os_str()
                            .eq_ignore_ascii_case(project.as_os_str())
                        && !self.backend.case_sensitive(parent));
            }
            registered
                .as_os_str()
                .eq_ignore_ascii_case(project.as_os_str())
        }) {
            if mode != OpenMode::Open {
                return Err(Error::exists());
            }
            reused = true;
            if entry.media_dirs != media_dirs {
                return Err(Error::new(
                    "permissions_mismatch",
                    "The session has different approved media directories.",
                ));
            }
            if let Some(requested) = &settings
                && *requested
                    != entry
                        .settings
                        .clone()
                        .unwrap_or_else(velto_local::default_settings_path)
            {
                return Err(Error::new(
                    "settings_mismatch",
                    "This project uses a different settings file.",
                ));
            }
            self.status(entry, Action::ValidatePackage)?;
            entry
        } else {
            let entry = self
                .backend
                .launch(&project, settings.as_deref(), mode, &media_dirs)?;
            self.entries.push(entry);
            // Commit before exposing the endpoint or attaching any desktop.
            self.dirty = true;
            self.persist()?;
            self.entries.last().unwrap()
        };
        let mut result = if desktop {
            self.show(entry, expected)?
        } else {
            json!(self.status(entry, Action::Status)?)
        };
        result["reused"] = json!(reused);
        if mode == OpenMode::ClaimOwner {
            result["credential"] = self.claim_owner(entry)?;
        }
        Ok(result)
    }
}
