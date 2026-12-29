//! Per-user discovery for Windows. Business operations and final close
//! authorization stay in the engine that owns the project.
mod engine;
mod peer;
mod pipe;
mod registry;
#[cfg(test)]
mod tests;

#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) use registry::protect;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env,
    io::{self, BufRead, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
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
            "An owner claim requires a new project with no existing session.",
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

// CREATE_NO_WINDOW and null standard streams still allow other inheritable
// handles through CreateProcess. Keep the caller's pipes in this process so
// readers see EOF when the short-lived command exits.
pub(crate) fn isolate_standard_pipes() -> std::result::Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation},
        Storage::FileSystem::{FILE_TYPE_PIPE, GetFileType},
    };

    for handle in [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ] {
        // SAFETY: these borrowed handles are never closed or transferred.
        unsafe {
            if GetFileType(handle) == FILE_TYPE_PIPE
                && SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) == 0
            {
                return Err(format!(
                    "Cannot isolate the manager pipe: {}",
                    io::Error::last_os_error()
                ));
            }
        }
    }
    Ok(())
}

fn engine_command() -> io::Result<Command> {
    let mut command = Command::new(env::current_exe()?);
    command
        .creation_flags(CREATE_NO_WINDOW)
        .env_remove(TOKEN)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(command)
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
    isolate_standard_pipes()?;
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
    let me = peer::Identity::current().map_err(|e| e.to_string())?;
    pipe::run(&me).map_err(|e| e.message)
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

fn project_path(path: &Path, mode: OpenMode) -> Result<PathBuf> {
    fn check(path: &Path) -> Result<()> {
        if !path.is_absolute()
            || !path.extension().is_some_and(|e| {
                e.eq_ignore_ascii_case("velto") || e.eq_ignore_ascii_case("veltopack")
            })
        {
            return Err(Error::new(
                "bad_request",
                "Expected an absolute .velto or .veltopack path.",
            ));
        }
        Ok(())
    }
    fn destination(path: &Path) -> Result<PathBuf> {
        let parent = path
            .parent()
            .ok_or_else(|| Error::new("bad_request", "Missing project directory."))?;
        let file = path
            .file_name()
            .ok_or_else(|| Error::new("bad_request", "Missing project name."))?;
        Ok(parent.canonicalize()?.join(file))
    }
    check(path)?;
    let resolved = if mode == OpenMode::ClaimOwner {
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("velto"))
            || path
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().contains(&b':'))
        {
            return Err(Error::new("bad_request", "Expected a new .velto file."));
        }
        // Reject even dangling links. Only the engine's exclusive create can
        // decide a race after this check. Never follow a new leaf to open it.
        match path.symlink_metadata() {
            Ok(_) => return Err(Error::exists()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => destination(path)?,
            Err(e) => return Err(e.into()),
        }
    } else {
        match path.canonicalize() {
            Ok(file) if file.is_file() => file,
            Ok(_) => return Err(Error::new("bad_request", "Expected a project file.")),
            Err(e) if mode == OpenMode::Create && e.kind() == io::ErrorKind::NotFound => {
                destination(path)?
            }
            Err(e) => return Err(e.into()),
        }
    };
    check(&resolved)?;
    crate::package_workspace::check_destination(&resolved)
        .map_err(|e| Error::new("bad_request", &e))?;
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

    fn handle(&mut self, request: Request) -> Result<Value> {
        let before = self.entries.len();
        self.entries.retain(|entry| !self.backend.gone(entry));
        self.dirty |= before != self.entries.len();
        self.persist()?;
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
                desktop,
                create,
                claim_owner,
                settings,
                media_dirs,
            } => {
                let mode = OpenMode::from_flags(desktop, create, claim_owner)?;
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
                )
            }
            Request::ShowSession { session_id } => self.show(self.find(&session_id)?),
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
        let result = self.backend.control(entry, action)?;
        let status: Status = serde_json::from_value(result).map_err(|_| Error::stale())?;
        if status.endpoint != entry.endpoint {
            return Err(Error::stale());
        }
        Ok(status)
    }

    fn show(&self, entry: &Registration) -> Result<Value> {
        self.status(entry, Action::Status)?;
        Ok(json!(self.status(entry, Action::Show)?))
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
    ) -> Result<Value> {
        let mut reused = false;
        let entry = if let Some(entry) = self.entries.iter().find(|entry| {
            // A live registration can outlast a deleted project file.
            let registered = &entry.endpoint.project;
            (mode == OpenMode::ClaimOwner
                && registered
                    .as_os_str()
                    .eq_ignore_ascii_case(project.as_os_str()))
                || self.backend.same_project(registered, &project)
        }) {
            if mode == OpenMode::ClaimOwner {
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
                        .unwrap_or_else(crate::settings::default_path)
            {
                return Err(Error::new(
                    "settings_mismatch",
                    "This project uses a different settings file.",
                ));
            }
            if project
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("veltopack"))
            {
                self.status(entry, Action::ValidatePackage)?;
            }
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
            self.show(entry)?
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
