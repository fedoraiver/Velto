//! One explicitly authorized module per child, with a bounded response
//! and an independent deadline even if native code never returns.
use super::{
    diagnostics::{MAX_REPLY, ProbeExit, Progress},
    discovery::module_format,
    *,
};
#[cfg(target_os = "macos")]
use std::process::Stdio;
use std::{
    io::{self, Seek, Write},
    process::Command,
    ptr::null_mut,
    time::{Duration, Instant},
};
use velto_protocol::plugins::ScanStage;

#[path = "factory.rs"]
mod factory;

pub(super) fn probe(path: &Path, hash: &str, limit: Duration, cancel: &Cancellation) -> Report {
    let start = Instant::now();
    let format = match module_format(path) {
        Ok(format) => format,
        Err(e) => return Err(e).into(),
    };
    let (bytes, exit) = launch(path, hash, start, limit, cancel)
        .unwrap_or_else(|e| (Vec::new(), ProbeExit::Failed(e.to_string())));
    diagnostics::decode(format, &bytes, exit, start.elapsed(), limit)
}

fn launch(
    path: &Path,
    hash: &str,
    start: Instant,
    limit: Duration,
    cancel: &Cancellation,
) -> io::Result<(Vec<u8>, ProbeExit)> {
    // On Windows the private files need no pipe draining or wait for EOF.
    let mut input = tempfile::tempfile()?;
    serde_json::to_writer(&mut input, &(path, hash))?;
    input.rewind()?;
    #[cfg(windows)]
    let mut output = tempfile::tempfile()?;
    #[cfg(target_os = "macos")]
    let (mut output, sink) = {
        use std::os::{fd::OwnedFd, unix::net::UnixStream};
        let (reader, writer) = UnixStream::pair()?;
        reader.set_nonblocking(true)?;
        (reader, Stdio::from(OwnedFd::from(writer)))
    };
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(not(test))]
    command.arg("--plugin-probe");
    #[cfg(test)]
    command.args([
        "--exact",
        "plugins::probe::fixture_child",
        "--ignored",
        "--nocapture",
    ]);
    if cancel.requested() {
        return Err(io::Error::other("Plug-in scan cancelled"));
    }
    #[cfg(windows)]
    let mut child = super::native_ipc::spawn(&mut command, &input, &output)?;
    #[cfg(target_os = "macos")]
    let mut child = {
        super::macos::prepare_child(&mut command);
        command
            .stdin(input)
            .stdout(sink)
            .stderr(Stdio::null())
            .spawn()?
    };
    drop(command);
    let mut bytes = Vec::new();
    let exit = loop {
        #[cfg(target_os = "macos")]
        if let Err(error) = drain(&mut output, &mut bytes) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        match child.try_wait() {
            Ok(Some(exit)) => break ProbeExit::exited(exit, start.elapsed(), limit),
            Ok(None) if !cancel.requested() && start.elapsed() < limit => {
                thread::sleep(Duration::from_millis(15))
            }
            status => {
                // Never wait indefinitely on a failed termination request.
                child.kill()?;
                child.wait()?;
                status?;
                if cancel.requested() {
                    return Err(io::Error::other("Plug-in scan cancelled"));
                }
                break ProbeExit::Timeout;
            }
        }
    };
    #[cfg(windows)]
    {
        output.rewind()?;
        output.take(MAX_REPLY + 1).read_to_end(&mut bytes)?;
    }
    #[cfg(target_os = "macos")]
    drain(&mut output, &mut bytes)?;
    Ok((bytes, exit))
}

// A nonblocking socket bounds disk and memory use even if the probe writes
// unrelated output or a vendor descendant retains its end of the socket.
#[cfg(target_os = "macos")]
fn drain(output: &mut impl Read, bytes: &mut Vec<u8>) -> io::Result<()> {
    let mut buf = [0; 16384];
    loop {
        match output.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) if bytes.len() + n <= MAX_REPLY as usize => bytes.extend_from_slice(&buf[..n]),
            Ok(_) => return Err(io::Error::other("Plug-in scan reply exceeds 4 MiB")),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(()),
            Err(e) => return Err(e),
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_scan_output_stops_at_the_reply_limit() {
    let mut bytes = vec![];
    drain(&mut io::repeat(42).take(MAX_REPLY), &mut bytes).unwrap();
    assert_eq!(bytes.len(), MAX_REPLY as usize);
    assert!(drain(&mut &[1u8][..], &mut bytes).is_err());
    assert_eq!(bytes.len(), MAX_REPLY as usize);
}

// Each scanner handles one module. Progress callbacks and the final result
// must use the same private file, including during native teardown.
#[cfg(windows)]
static REPLY: std::sync::OnceLock<File> = std::sync::OnceLock::new();

fn send(prefix: &str, event: &impl Serialize) -> io::Result<()> {
    let message = serde_json::to_string(event)?;
    #[cfg(windows)]
    let mut out = REPLY
        .get()
        .ok_or_else(|| io::Error::other("Missing plugin scan endpoint"))?;
    #[cfg(target_os = "macos")]
    let mut out = io::stdout().lock();
    writeln!(out, "\n{prefix} {message}")?;
    out.flush()
}

pub(super) fn progress(event: Progress) {
    // Flush before entering the next native call. Timeout and crash paths
    // cannot rely on destructors or on a final reply from this process.
    let _ = send("VELTO_PROGRESS", &event);
}

pub(super) fn stage(stage: ScanStage) {
    progress(Progress::Stage(stage));
}

pub(crate) fn probe_child() -> Result<(), String> {
    // SAFETY: process-local only. The parent classifies abnormal exits and enforces a deadline.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Diagnostics::Debug::*;
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
    #[cfg(target_os = "macos")]
    super::macos::watch_owner()?;
    #[cfg(windows)]
    let input = {
        use windows_sys::Win32::Storage::FileSystem::FILE_TYPE_DISK;
        let (input, output) =
            super::native_ipc::receive(FILE_TYPE_DISK).map_err(|e| e.to_string())?;
        REPLY
            .set(output)
            .map_err(|_| "Duplicate plugin scan endpoint")?;
        io::BufReader::new(input)
    };
    #[cfg(target_os = "macos")]
    let input = io::stdin();
    stage(ScanStage::Verifying);
    send("VELTO_PLUGIN", &inspect(input)).map_err(|e| e.to_string())
}

fn inspect(input: impl Read) -> Result<Scan, String> {
    let (path, hash): (PathBuf, String) =
        serde_json::from_reader(input.take(256 * 1024)).map_err(|e| e.to_string())?;
    let format = module_format(&path)?;
    let (binary, _lock, current) = discovery::open_binary(&path).map_err(|e| e.to_string())?;
    if hash != current {
        return Err("Plug-in module changed".into());
    }
    #[cfg(target_os = "macos")]
    _lock.check(&path)?;
    stage(ScanStage::Loading);
    let result = match format {
        #[cfg(target_os = "macos")]
        PluginFormat::Auv2 | PluginFormat::Auv3 => macos::registry::scan(&path, &hash),
        #[cfg(windows)]
        PluginFormat::Auv2 | PluginFormat::Auv3 => Err("Audio Units require macOS arm64".into()),
        PluginFormat::Vst3 => factory::enumerate(&path, &binary),
        PluginFormat::Clap => {
            let module = super::clap::Module::open_with_progress(&path, &binary, stage)?;
            stage(ScanStage::Enumerating);
            let result = module.scan()?;
            stage(ScanStage::Unloading);
            Ok(result)
        }
        PluginFormat::Vst2 => super::host::vst2::scan(&path, &binary, &_lock).map(|classes| Scan {
            classes,
            discardable: false,
        }),
    };
    #[cfg(target_os = "macos")]
    _lock.check(&path)?;
    result
}

#[test]
#[ignore = "Invoked only as a child process by the isolated factory tests"]
fn fixture_child() {
    probe_child().unwrap();
    #[cfg(windows)]
    println!("\nVELTO_PLUGIN unrelated native output");
}

#[cfg(windows)]
#[test]
fn native_stdout_cannot_replace_a_scan_reply() {
    // A relative path fails validation before opening any module.
    let limit = Duration::from_secs(10);
    let (bytes, exit) = launch(
        Path::new("invalid.vst3"),
        "",
        Instant::now(),
        limit,
        &Cancellation::default(),
    )
    .unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("unrelated native output"));
    let report = diagnostics::decode(PluginFormat::Vst3, &bytes, exit, Duration::ZERO, limit);
    assert_eq!(report.scan.unwrap().stage, Some(ScanStage::Verifying));
    assert_eq!(
        report.result.unwrap_err(),
        "Invalid plug-in module path or format"
    );
}
