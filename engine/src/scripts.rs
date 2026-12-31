//! One isolated Python interpreter per trusted source snapshot. The engine
//! authorizes actions before launch and validates their proposed edits on return.
//! Interpreter isolation is for imports and process state, not a security sandbox.
pub(crate) mod events;
pub(crate) mod rust;
use serde::Serialize;
use serde_json::Value;
use std::{
    env,
    io::{self, Read, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

const WORKER: &str = concat!(
    include_str!("../../tools/velto_sdk/__init__.py"),
    "\n",
    include_str!("../../tools/velto_sdk/worker.py"),
);
const MAX_INPUT: usize = 32 * 1024 * 1024;
const MAX_OUTPUT: usize = 1024 * 1024;
const CANCELLED: &str = "Script cancelled.";
type Reply = Result<Value, String>;

pub struct Job {
    cancelled: Arc<AtomicBool>,
    requests: Receiver<events::Request>,
    replies: Option<Receiver<Reply>>,
    deadline: Option<Instant>,
}

impl Job {
    pub fn event_request(&self) -> Option<events::Request> {
        self.requests.try_recv().ok()
    }
    pub fn poll(&mut self) -> Option<Reply> {
        if self.deadline.is_some_and(|end| Instant::now() >= end) && self.replies.is_some() {
            self.cancel();
            self.replies = None;
            return Some(Err("Rust extension timed out.".into()));
        }
        let reply = match self.replies.as_ref()?.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("Script supervisor disconnected.".into()),
        };
        self.replies = None;
        // A queued result cannot commit once the caller has cancelled the job.
        Some(if self.cancelled.load(Ordering::Relaxed) {
            Err(CANCELLED.into())
        } else {
            reply
        })
    }

    pub fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[derive(Serialize)]
struct Params {
    source: String,
    context: Value,
    args: Value,
}

pub fn launch(source: String, context: Value, args: Value, timeout_ms: u64) -> Result<Job, String> {
    if source.len() > 256 * 1024 {
        return Err("Script source exceeds 256 KiB.".into());
    }
    if !context.is_object() || !args.is_object() {
        return Err("Script context and arguments must be objects.".into());
    }
    if !(1..=60_000).contains(&timeout_ms) {
        return Err("Script timeout must be between 1 and 60000 ms.".into());
    }
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let (send, receive) = mpsc::channel();
    let cancelled = Arc::<AtomicBool>::default();
    let flag = Arc::clone(&cancelled);
    let (tx, requests) = mpsc::sync_channel(1);
    let params = Params {
        source,
        context,
        args,
    };
    thread::Builder::new()
        .name("velto-script".into())
        .spawn(move || {
            let _ = send.send(supervise(params, &flag, deadline, tx));
        })
        .map_err(|e| e.to_string())?;
    Ok(Job {
        cancelled,
        requests,
        replies: Some(receive),
        deadline: None,
    })
}

/// Resolve only absolute PATH entries. No shell, current-directory lookup,
/// Python startup scripts, user site packages or project Python imports.
fn interpreter() -> Result<PathBuf, String> {
    let cwd = env::current_dir().map_err(|e| e.to_string())?;
    let names = if cfg!(windows) {
        ["python.exe", "python3.exe"]
    } else {
        ["python3", "python"]
    };
    let mut virtual_env = None;
    for dir in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
        if !dir.is_absolute() || dir == cwd {
            continue;
        }
        for name in names {
            let binary = dir.join(name);
            if !binary.is_file() {
                continue;
            }
            if cfg!(windows) {
                // Prefer a native interpreter to the virtualenv redirector.
                if dir.ends_with("WindowsApps") {
                    continue;
                }
                if dir.parent().is_some_and(|p| p.join("pyvenv.cfg").is_file()) {
                    virtual_env.get_or_insert(binary);
                    continue;
                }
            }
            return Ok(binary);
        }
    }
    virtual_env.ok_or_else(|| "Python 3.10 or later was not found on PATH.".into())
}

struct Request(Vec<u8>);

impl Write for Request {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_INPUT - self.0.len() {
            return Err(io::Error::other("Script request exceeds 32 MiB."));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encode(params: Params) -> Result<Vec<u8>, String> {
    #[derive(Serialize)]
    struct Rpc {
        jsonrpc: &'static str,
        id: u8,
        method: &'static str,
        params: Params,
    }
    let mut req = Request(Vec::new());
    serde_json::to_writer(
        &mut req,
        &Rpc {
            jsonrpc: "2.0",
            id: 1,
            method: "actions/run",
            params,
        },
    )
    .map_err(|e| e.to_string())?;
    Ok(req.0)
}

fn decode(output: &[u8]) -> Reply {
    if output.len() > MAX_OUTPUT {
        return Err("Script response exceeds 1 MiB.".into());
    }
    let mut rpc: Value =
        serde_json::from_slice(output).map_err(|e| format!("Invalid script response: {e}"))?;
    if rpc["jsonrpc"] != "2.0"
        || rpc["id"] != 1
        || rpc.get("error").is_some() == rpc.get("result").is_some()
    {
        return Err("Invalid script response envelope.".into());
    }
    if let Some(err) = rpc.get("error") {
        let message = err["message"].as_str().unwrap_or("Python worker failed.");
        return Err(message.chars().take(1024).collect());
    }
    validate_batch(rpc["result"].take())
}

fn validate_batch(body: Value) -> Reply {
    if !body["edits"].as_array().is_some_and(|v| v.len() <= 4096)
        || !body["actions"].as_array().is_some_and(|v| v.len() <= 64)
        || !body["logs"].as_array().is_some_and(|logs| {
            logs.len() <= 64
                && logs
                    .iter()
                    .all(|v| v.as_str().is_some_and(|s| s.chars().count() <= 512))
        })
        || body.get("result").is_none()
    {
        return Err("Invalid or excessive script batch.".into());
    }
    Ok(body)
}

/// Only the supervisor owns a process handle. Neither polling nor cancelling
/// on the engine thread waits for a process, a pipe or a thread to join.
struct Worker(Child);

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn check(cancelled: &AtomicBool, deadline: Instant) -> Result<(), String> {
    if cancelled.load(Ordering::Relaxed) {
        Err(CANCELLED.into())
    } else if Instant::now() >= deadline {
        Err("Script timed out.".into())
    } else {
        Ok(())
    }
}

fn supervise(
    params: Params,
    cancelled: &AtomicBool,
    deadline: Instant,
    requests: mpsc::SyncSender<events::Request>,
) -> Reply {
    check(cancelled, deadline)?;
    let input = encode(params)?;
    let directory = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut command = Command::new(interpreter()?);
    command
        .args(["-I", "-S", "-B", "-X", "utf8", "-c", WORKER])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .current_dir(directory.path())
        .env_clear();
    for key in ["SystemRoot", "WINDIR", "TEMP", "TMP", "TMPDIR"] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    check(cancelled, deadline)?;
    let mut worker = Worker(
        command
            .spawn()
            .map_err(|e| format!("Cannot start Python: {e}"))?,
    );
    let mut stdin = worker.0.stdin.take().unwrap();
    let stdout = worker.0.stdout.take().unwrap();
    let pipes = thread::Builder::new()
        .name("velto-script-io".into())
        .spawn(move || -> io::Result<Vec<u8>> {
            stdin.write_all(&input)?;
            stdin.write_all(b"\n")?;
            drop(input);
            // A settings-only worker has no project or event snapshot. Frame
            // its queries too, so the session can authorize or deny each read.
            events::exchange(&mut stdin, stdout, requests, deadline)
        })
        .map_err(|e| e.to_string())?;
    loop {
        check(cancelled, deadline)?;
        if pipes.is_finished() {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let output = pipes
        .join()
        .map_err(|_| "Script transport stopped.".to_owned())?
        .map_err(|e| format!("Script transport failed: {e}"))?;
    let result = decode(&output)?;
    loop {
        check(cancelled, deadline)?;
        if let Some(status) = worker.0.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                return Err(format!("Script worker exited with {status}."));
            }
            return Ok(result);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests;
