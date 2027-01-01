//! Give one worker a read-only descriptor. Only the empty file ever has a
//! name. Neither the source path nor a writable descriptor crosses exec.
use super::{HASH, INVALID, Info, Reader, Snapshot, io_error};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{
            fs::{MetadataExt, OpenOptionsExt},
            process::CommandExt,
        },
    },
    process::{self, Child, Command},
    sync::atomic::Ordering,
};

const DESCRIPTOR: &str = "VELTO_ARA_SOURCE_FD";

fn identity(file: &File) -> Result<[u32; 3], String> {
    let m = file.metadata().map_err(io_error)?;
    if !m.is_file() || m.nlink() != 0 || m.mode() & 0o077 != 0 {
        return Err(INVALID.into());
    }
    Ok([m.dev() as u32, (m.ino() >> 32) as u32, m.ino() as u32])
}

pub(super) fn private_file() -> Result<(File, File), String> {
    // Duplicating an O_RDWR descriptor would preserve write access. Open a
    // second file description and unlink both before writing even one byte.
    let temp = tempfile::NamedTempFile::new().map_err(io_error)?;
    let reader = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(temp.path())
        .map_err(io_error)?;
    let writer = temp.into_file();
    if identity(&reader)? != identity(&writer)? {
        return Err(INVALID.into());
    }
    Ok((writer, reader))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Transfer {
    process: u32,
    handle: u64,
    identity: [u32; 3],
    seal: [u8; HASH],
}

pub(crate) struct Inheritance(File);

impl Snapshot {
    pub(crate) fn grant(&self) -> Result<(Inheritance, Transfer), String> {
        if self.handed_off.swap(true, Ordering::AcqRel) {
            return Err("ARA source handoff can only be attempted once.".into());
        }
        let file = self.file.try_clone().map_err(io_error)?;
        let fd = file.as_raw_fd();
        if fd <= libc::STDERR_FILENO {
            return Err(INVALID.into());
        }
        let transfer = Transfer {
            process: 0,
            handle: fd as u64,
            identity: identity(&file)?,
            seal: self.seal,
        };
        Ok((Inheritance(file), transfer))
    }
}

impl Inheritance {
    pub(crate) fn install(command: &mut Command, source: Option<Self>) {
        let Some(Self(file)) = source else {
            command.env_remove(DESCRIPTOR);
            return;
        };
        command.env(DESCRIPTOR, file.as_raw_fd().to_string());
        // SAFETY: the command owns the duplicate. Only the post-fork child
        // clears close-on-exec. fcntl is async-signal-safe.
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    pub(crate) fn present() -> bool {
        std::env::var_os(DESCRIPTOR).is_some()
    }
}

impl Transfer {
    pub(crate) fn for_child(mut self, child: &Child) -> Self {
        self.process = child.id();
        self
    }
}

impl Reader {
    pub(crate) fn open(transfer: Transfer, expected: &Info) -> Result<Self, String> {
        let fd = std::env::var(DESCRIPTOR)
            .ok()
            .and_then(|s| s.parse::<i32>().ok())
            .filter(|&fd| fd > libc::STDERR_FILENO && fd as u64 == transfer.handle)
            .ok_or(INVALID)?;
        if transfer.process != process::id() {
            return Err(INVALID.into());
        }
        // SAFETY: never adopt or close a number from IPC. Require the inherited
        // grant, consume it before any vendor code can run, and own only the
        // new close-on-exec duplicate. A repeated call cannot consume it again.
        let file = unsafe {
            if libc::fcntl(fd, libc::F_GETFD) != 0
                || libc::fcntl(fd, libc::F_GETFL) & libc::O_ACCMODE != libc::O_RDONLY
                || libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0
            {
                return Err(INVALID.into());
            }
            let copy = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, libc::STDERR_FILENO + 1);
            if copy < 0 {
                return Err(io_error(io::Error::last_os_error()));
            }
            File::from_raw_fd(copy)
        };
        if identity(&file)? != transfer.identity {
            return Err(INVALID.into());
        }
        Self::checked(file, expected, transfer.seal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::media::ara::Reservation;
    use std::{io::Write, process::Stdio, sync::atomic::AtomicBool};

    #[test]
    fn macos_source_grant_is_read_only_private_and_consumed_once() {
        // Re-enter this exact test in a new process. No worker, module,
        // media decoder or sample reader runs in either branch.
        const CHILD: &str = "VELTO_TEST_ARA_MAC_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let (info, grant): (Info, Transfer) = serde_json::from_reader(io::stdin()).unwrap();
            let copy = || {
                serde_json::from_value::<Transfer>(serde_json::to_value(&grant).unwrap()).unwrap()
            };
            let mut foreign = copy();
            foreign.process = 0;
            assert!(Reader::open(foreign, &info).is_err());
            let mut foreign = copy();
            foreign.handle = 1;
            assert!(Reader::open(foreign, &info).is_err());
            let _reader = Reader::open(copy(), &info).unwrap();
            // SAFETY: query the inherited grant without adopting or closing it.
            unsafe {
                let fd = grant.handle as i32;
                assert_eq!(libc::fcntl(fd, libc::F_GETFD), libc::FD_CLOEXEC);
                assert_eq!(
                    libc::fcntl(fd, libc::F_GETFL) & libc::O_ACCMODE,
                    libc::O_RDONLY
                );
            }
            assert!(Reader::open(grant, &info).is_err());
            println!("Private ARA source verified");
            return;
        }
        let info = Info {
            media_id: "take".into(),
            fingerprint: "b".repeat(64),
            generation: 3,
            source_rate: 48000.,
            source_frames: 1,
            channels: 1,
        };
        let (mut writer, file) = private_file().unwrap();
        let index = [1; HASH * 2];
        writer.write_all(&[0; 4]).unwrap();
        writer.write_all(&index).unwrap();
        drop(writer);
        let snapshot = Snapshot {
            file,
            seal: info.seal(&index).unwrap(),
            handed_off: AtomicBool::new(false),
            _reservation: Reservation::new((index.len() + 4) as u64).unwrap(),
        };
        let (inheritance, grant) = snapshot.grant().unwrap();
        assert!(snapshot.grant().is_err());
        assert!(snapshot.file.set_len(0).is_err());
        assert_eq!(grant.identity, identity(&snapshot.file).unwrap());
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "audio::media::ara::macos::tests::macos_source_grant_is_read_only_private_and_consumed_once", "--nocapture"])
            .env(CHILD, "1").stdin(Stdio::piped()).stdout(Stdio::piped());
        Inheritance::install(&mut command, Some(inheritance));
        let mut child = command.spawn().unwrap();
        let grant = grant.for_child(&child);
        serde_json::to_writer(child.stdin.take().unwrap(), &(info, grant)).unwrap();
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success());
        assert!(String::from_utf8_lossy(&result.stdout).contains("Private ARA source verified"));
    }
}
