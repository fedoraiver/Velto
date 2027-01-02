//! Only run Git in a dedicated bare repository. Never discover a repository
//! from the current directory, check out paths, or read the user's Git config.
use crate::{media::access, session::templates};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{ChildStdin, ChildStdout, Command, Stdio},
    thread,
};

const CONFIG: &[u8] = b"[core]\n\trepositoryformatversion = 0\n\tbare = true\n";
const HEAD: &[u8] = b"ref: refs/heads/main\n";
const MARKER: &str = ".velto-history";
const LOCK: &str = "velto.lock";
const UNSAFE: &str = "Expected a dedicated local Velto history repository without redirects or configuration changes.";

#[cfg(test)]
thread_local! {
    pub(super) static SPAWNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn failed(e: io::Error) -> String {
    format!("Cannot access project history. {e}")
}

fn parent(repo: &Path) -> Result<&Path, String> {
    if !repo.is_absolute() || repo.file_name().is_none() {
        return Err(UNSAFE.into());
    }
    templates::check_destination(repo).map_err(|_| UNSAFE)?;
    let parent = repo.parent().ok_or(UNSAFE)?;
    access::Directories::new(vec![parent.to_owned()]).map_err(|_| UNSAFE)?;
    Ok(parent)
}

fn marker(repo: &Path) -> Result<String, String> {
    let path = repo.canonicalize().map_err(failed)?;
    let key = Sha256::digest(path.as_os_str().as_encoded_bytes());
    Ok(format!("velto-history-v1 {key:x}\n"))
}

pub(super) fn exists(repo: &Path) -> Result<bool, String> {
    parent(repo)?;
    match repo.symlink_metadata() {
        Ok(m) if m.is_dir() && !templates::linked(&m) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        _ => Err(UNSAFE.into()),
    }
}

pub(super) fn initialize(repo: &Path) -> Result<(), String> {
    if exists(repo)? {
        return Ok(());
    }
    // Create exclusively. Never run "git init" on a directory supplied by
    // another program. An interrupted initialization has no valid marker.
    let mut directory = fs::DirBuilder::new();
    directory.recursive(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        directory.mode(0o700);
    }
    directory.create(repo).map_err(failed)?;
    for dir in [
        "objects",
        "objects/info",
        "objects/pack",
        "refs",
        "refs/heads",
        "refs/tags",
    ] {
        fs::create_dir(repo.join(dir)).map_err(failed)?;
    }
    for (name, bytes) in [
        ("config", CONFIG),
        ("HEAD", HEAD),
        (LOCK, &[]),
        (MARKER, marker(repo)?.as_bytes()),
    ] {
        let mut file = File::create_new(repo.join(name)).map_err(failed)?;
        file.write_all(bytes).map_err(failed)?;
        file.sync_all().map_err(failed)?;
    }
    Ok(())
}

fn check_tree(repo: &Path) -> Result<(), String> {
    let mut dirs = vec![repo.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let meta = entry.metadata().map_err(failed)?;
            if templates::linked(&meta) || !(meta.is_dir() || meta.is_file()) {
                return Err(UNSAFE.into());
            }
            if meta.is_dir() {
                dirs.push(entry.path());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if meta.is_file() && meta.nlink() != 1 {
                    return Err(UNSAFE.into());
                }
            }
        }
    }
    for path in [
        "commondir",
        "config.worktree",
        "info/grafts",
        "objects/info/alternates",
        "objects/info/http-alternates",
        "refs/replace",
        "worktrees",
        ".git",
    ] {
        if repo.join(path).try_exists().map_err(failed)? {
            return Err(UNSAFE.into());
        }
    }
    if !repo.join("objects").is_dir() || !repo.join("refs").is_dir() {
        return Err(UNSAFE.into());
    }
    // for-each-ref silently omits a dangling symbolic ref. Never mistake it
    // for an unborn branch, or write through it to another reference.
    for name in [super::MAIN, super::PENDING, super::EXPECTED] {
        let path = repo.join(name);
        if path.try_exists().map_err(failed)? {
            loose_ref(&path)?;
        }
    }
    Ok(())
}

fn loose_ref(path: &Path) -> Result<String, String> {
    let mut raw = Vec::new();
    let file = File::open(path).map_err(failed)?;
    access::check_published(&file, path).map_err(|_| UNSAFE)?;
    file.take(42).read_to_end(&mut raw).map_err(failed)?;
    let id = super::oid(super::utf8(&raw)?.strip_suffix('\n').ok_or(UNSAFE)?)?;
    Ok(id.to_owned())
}

/// Only use the ordinary loose tip when Git cannot have packed refs or
/// recovery evidence. The batch reader checks the commit type and contents,
/// and update-ref still compares all three refs before package replacement.
pub(super) fn loose_main(repo: &Path) -> Result<Option<String>, String> {
    let main = repo.join(super::MAIN);
    if !main.try_exists().map_err(failed)?
        || repo.join("packed-refs").try_exists().map_err(failed)?
    {
        return Ok(None);
    }
    match fs::read_dir(repo.join("refs/velto")) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Ok(None);
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(failed(e)),
    }
    loose_ref(&main).map(Some)
}

// Accept Git's ordinary remote declarations for external clients. The engine
// never contacts remotes. Keep executable options, includes, filters, and
// object redirection outside this narrow boundary.
fn remote_config(bytes: &[u8]) -> bool {
    let Some(extra) = bytes.strip_prefix(CONFIG) else {
        return false;
    };
    let Ok(text) = std::str::from_utf8(extra) else {
        return false;
    };
    let mut remote = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line
            .strip_prefix("[remote \"")
            .and_then(|v| v.strip_suffix("\"]"))
        {
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                return false;
            }
            remote = true;
        } else {
            let Some((key, value)) = line.split_once('=') else {
                return false;
            };
            if !remote
                || !matches!(key.trim(), "url" | "pushurl" | "fetch" | "push")
                || value.is_empty()
                || value.contains(['\\', '\0', '\r', '"'])
            {
                return false;
            }
        }
    }
    remote
}

pub(in crate::session) fn local_only(repo: &Path) -> Result<File, String> {
    let file = control(&repo.join("config"), CONFIG)?;
    if file.metadata().map_err(failed)?.len() != CONFIG.len() as u64 {
        return Err("Remote repositories retain their complete history.".into());
    }
    Ok(file)
}

fn control(path: &Path, expected: &[u8]) -> Result<File, String> {
    let meta = path.symlink_metadata().map_err(failed)?;
    if !meta.is_file() || templates::linked(&meta) {
        return Err(UNSAFE.into());
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1).custom_flags(0x0020_0000);
    }
    let file = options.open(path).map_err(failed)?;
    access::check_published(&file, path).map_err(|_| UNSAFE)?;
    let mut bytes = Vec::new();
    (&file)
        .take(if expected == CONFIG {
            65537
        } else {
            expected.len() as u64 + 1
        })
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    if bytes != expected && !(expected == CONFIG && bytes.len() <= 65536 && remote_config(&bytes)) {
        return Err(UNSAFE.into());
    }
    Ok(file)
}

fn validate(repo: &Path) -> Result<[File; 3], String> {
    parent(repo)?;
    access::Directories::new(vec![repo.to_owned()]).map_err(|_| UNSAFE)?;
    let controls = [
        control(&repo.join(MARKER), marker(repo)?.as_bytes())?,
        control(&repo.join("config"), CONFIG)?,
        control(&repo.join("HEAD"), HEAD)?,
    ];
    check_tree(repo)?;
    Ok(controls)
}

pub(in crate::session) struct Guard {
    lock: File,
    _marker: File,
}

impl Guard {
    pub(super) fn verify(&self, repo: &Path) -> Result<(), String> {
        access::check_published(&self.lock, &repo.join(LOCK)).map_err(|_| UNSAFE)?;
        access::check_published(&self._marker, &repo.join(MARKER)).map_err(|_| UNSAFE.into())
    }

    // The lock is never replaced. Record that this repository has had a
    // published tip, without retaining a second ref across history pruning.
    pub(super) fn note_publication(&self) -> Result<(), String> {
        if self.lock.metadata().map_err(failed)?.len() == 0 {
            (&self.lock).write_all(b"1").map_err(failed)?;
            self.lock.sync_all().map_err(failed)?;
        }
        Ok(())
    }
}

pub(super) fn published(repo: &Path) -> Result<bool, String> {
    match repo.join(LOCK).symlink_metadata().map_err(failed)?.len() {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(UNSAFE.into()),
    }
}

pub(in crate::session) fn lock(repo: &Path) -> Result<Guard, String> {
    let [marker, _, _] = validate(repo)?;
    let lock = File::options()
        .read(true)
        .write(true)
        .open(repo.join(LOCK))
        .map_err(failed)?;
    let guard = Guard {
        lock,
        _marker: marker,
    };
    guard.verify(repo)?;
    guard
        .lock
        .try_lock()
        .map_err(|_| "The project history repository is busy.")?;
    Ok(guard)
}

fn executable(repo: &Path) -> Result<PathBuf, String> {
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    let cwd = env::current_dir().map_err(failed)?;
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute() && *p != cwd && !p.starts_with(repo))
        .map(|p| p.join(name))
        .find(|p| p.is_file())
        .ok_or_else(|| "Local Git was not found on PATH.".into())
}

fn command(repo: &Path) -> Result<Command, String> {
    let mut cmd = Command::new(executable(repo)?);
    cmd.current_dir(repo)
        .env_clear()
        .env("LC_ALL", "C")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_ATTR_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args([
            "--no-pager",
            "--git-dir=.",
            "-c",
            "core.hooksPath=.velto-history",
            "-c",
            "core.logAllRefUpdates=false",
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
            "-c",
            "core.fsync=objects,reference",
        ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
        for key in ["SystemRoot", "WINDIR"] {
            if let Some(value) = env::var_os(key) {
                cmd.env(key, value);
            }
        }
    }
    Ok(cmd)
}

// Drain all three pipes concurrently. A batch can contain thousands of
// members, and the pipe carrying the results can fill before stdin closes.
pub(super) fn run<T>(
    repo: &Path,
    args: &[&str],
    write: impl FnOnce(&mut ChildStdin) -> io::Result<()> + Send,
    read: impl FnOnce(ChildStdout) -> Result<T, String>,
) -> Result<T, String> {
    let _controls = validate(repo)?;
    let mut child = command(repo)?
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    #[cfg(test)]
    SPAWNS.set(SPAWNS.get() + 1);
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let errors = child.stderr.take().unwrap();
    thread::scope(|scope| {
        let writer = scope.spawn(move || write(&mut input));
        let diagnostic = scope.spawn(move || bounded(errors, 8192));
        let result = read(output);
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().map_err(failed)?;
        let stderr = diagnostic
            .join()
            .map_err(|_| "Cannot read Git diagnostics.")??;
        if !status.success() || !stderr.is_empty() {
            return Err(format!(
                "Local Git {} failed ({status}). {}",
                args[0],
                String::from_utf8_lossy(&stderr).trim()
            ));
        }
        writer
            .join()
            .map_err(|_| "Cannot write Git input.")?
            .map_err(failed)?;
        result
    })
}

fn bounded(reader: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(failed)?;
    if bytes.len() as u64 > limit {
        return Err("Git output exceeded the project history limit.".into());
    }
    Ok(bytes)
}

pub(super) fn output(reader: ChildStdout) -> Result<Vec<u8>, String> {
    bounded(reader, 32 * 1024 * 1024)
}

pub(in crate::session) fn git(repo: &Path, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    run(repo, args, |stdin| stdin.write_all(input), output)
}
