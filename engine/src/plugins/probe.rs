//! One explicitly authorized module per child, with a bounded response
//! and an independent deadline even if native code never returns.
use super::{
    diagnostics::{MAX_REPLY, ProbeExit, Progress},
    discovery::module_format,
    *,
};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::{
    io::{self, Seek, Write},
    process::{Command, Stdio},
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
    // Anonymous files avoid waiting for an inherited pipe or blocking on a full stdout buffer.
    let mut input = tempfile::tempfile()?;
    serde_json::to_writer(&mut input, &(path, hash))?;
    input.rewind()?;
    #[cfg(windows)]
    let mut output = tempfile::tempfile()?;
    #[cfg(windows)]
    let sink = Stdio::from(output.try_clone()?);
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
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    #[cfg(target_os = "macos")]
    super::macos::prepare_child(&mut command);
    let mut child = command
        .stdin(input)
        .stdout(sink)
        .stderr(Stdio::null())
        .spawn()?;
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
            Ok(Some(exit)) if exit.success() => break ProbeExit::Normal,
            Ok(Some(exit)) => break ProbeExit::Crash(exit.to_string()),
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

pub(super) fn progress(event: Progress) {
    // Flush before entering the next native call. Timeout and crash paths
    // cannot rely on destructors or on a final reply from this process.
    if let Ok(message) = serde_json::to_string(&event) {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "\nVELTO_PROGRESS {message}");
        let _ = out.flush();
    }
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
    stage(ScanStage::Verifying);
    let result = inspect();
    println!(
        "\nVELTO_PLUGIN {}",
        serde_json::to_string(&result).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn inspect() -> Result<Scan, String> {
    let (path, hash): (PathBuf, String) =
        serde_json::from_reader(io::stdin().take(256 * 1024)).map_err(|e| e.to_string())?;
    let format = module_format(&path)?;
    let (binary, _lock, current) = discovery::open_binary(&path).map_err(|e| e.to_string())?;
    if hash != current {
        return Err("Plug-in module changed".into());
    }
    #[cfg(target_os = "macos")]
    _lock.check(&path)?;
    stage(ScanStage::Loading);
    let result = match format {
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
}
