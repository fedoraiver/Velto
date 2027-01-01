//! macOS process identities and private channels for discovery and desktop focus.
//! The pathname selects a candidate. Both sides authenticate the connected peer.
use crate::user_data;
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, DirBuilder, File, Metadata},
    io::{self, Write},
    os::{
        fd::AsRawFd,
        unix::{
            ffi::OsStrExt,
            fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

// The outer process must survive discovery, an already queued launch,
// both build handshakes and the reply. Keep the JS client in sync.
pub const HANDSHAKE: Duration = Duration::from_secs(4);
const QUEUE: Duration = Duration::from_secs(25);
pub const REPLY: Duration = Duration::from_secs(60);
pub const REQUEST_TIMEOUT: Duration =
    Duration::from_secs(QUEUE.as_secs() + REPLY.as_secs() + 4 * HANDSHAKE.as_secs() + 4);

fn denied() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}

fn user() -> u32 {
    // SAFETY: geteuid has no preconditions.
    unsafe { libc::geteuid() }
}

fn info(pid: u32) -> io::Result<Option<libc::proc_bsdinfo>> {
    let pid = i32::try_from(pid)
        .ok()
        .filter(|p| *p > 0)
        .ok_or_else(denied)?;
    let mut record = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: PROC_PIDTBSDINFO fills exactly this SDK structure on success.
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            record.as_mut_ptr().cast(),
            size,
        )
    };
    if n <= 0 {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(libc::ESRCH) {
            Ok(None)
        } else {
            Err(error)
        };
    }
    if n != size {
        return Err(denied());
    }
    // SAFETY: checked the length of the initialized record above.
    let record = unsafe { record.assume_init() };
    if record.pbi_pid != pid as u32 {
        return Err(denied());
    }
    Ok(Some(record))
}

fn start(record: &libc::proc_bsdinfo) -> u64 {
    record.pbi_start_tvsec * 1_000_000 + record.pbi_start_tvusec
}

/// Only a confirmed exit or PID reuse permits removal of a registration.
pub fn original(pid: u32, created: u64) -> io::Result<bool> {
    Ok(info(pid)?.is_some_and(|record| start(&record) == created))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Manager,
    Engine,
    Desktop,
}

impl Program {
    fn path(self) -> io::Result<PathBuf> {
        let name = match self {
            Self::Manager => "velto-manager",
            Self::Engine => "velto-engine",
            Self::Desktop => "velto-gui",
        };
        Ok(env::current_exe()?.canonicalize()?.with_file_name(name))
    }
}

fn checked_info(pid: u32) -> io::Result<libc::proc_bsdinfo> {
    let current = user();
    info(pid)?
        .filter(|r| r.pbi_uid == current && r.pbi_ruid == current && r.pbi_svuid == current)
        .ok_or_else(denied)
}

/// Return the process birth time only for the expected sibling and account.
pub fn verify(pid: u32, program: Program, parent: Option<u32>) -> io::Result<u64> {
    let before = checked_info(pid)?;
    let mut bytes = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: checked_info validated the PID. The buffer has the SDK maximum length.
    let n =
        unsafe { libc::proc_pidpath(pid as i32, bytes.as_mut_ptr().cast(), bytes.len() as u32) };
    if n <= 0
        || n as usize >= bytes.len()
        || std::ffi::OsStr::from_bytes(&bytes[..n as usize]) != program.path()?.as_os_str()
    {
        return Err(denied());
    }
    let after = checked_info(pid)?;
    if start(&before) != start(&after)
        || parent.is_some_and(|p| before.pbi_ppid != p || after.pbi_ppid != p)
    {
        return Err(denied());
    }
    Ok(start(&after))
}

pub fn engine_parent() -> io::Result<u32> {
    let pid = checked_info(std::process::id())?.pbi_ppid;
    verify(pid, Program::Engine, None)?;
    Ok(pid)
}

fn peer_pid(stream: &UnixStream) -> io::Result<u32> {
    let fd = stream.as_raw_fd();
    let mut pid = 0i32;
    let mut len = size_of_val(&pid) as libc::socklen_t;
    let mut uid = 0;
    let mut gid = 0;
    // SAFETY: the stream remains live and the output slots have the documented types.
    unsafe {
        if libc::getpeereid(fd, &mut uid, &mut gid) != 0
            || libc::getsockopt(
                fd,
                libc::SOL_LOCAL,
                libc::LOCAL_PEERPID,
                (&raw mut pid).cast(),
                &mut len,
            ) != 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    if uid != user() || pid <= 0 || len as usize != size_of_val(&pid) {
        return Err(denied());
    }
    Ok(pid as u32)
}

fn private_directory(path: &Path) -> io::Result<()> {
    if let Err(e) = DirBuilder::new().mode(0o700).create(path)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    let dir = File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)?;
    user_data::verify_private(&dir)
}

/// Open only an existing private regular file. Do not block on a FIFO or
/// follow a replacement link while examining a registration.
pub fn open_private(path: &Path) -> io::Result<File> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(denied());
    }
    user_data::verify_private(&file)?;
    Ok(file)
}

pub fn directory() -> io::Result<PathBuf> {
    let path = user_data::directory()?.join("Manager");
    private_directory(&path)?;
    Ok(path)
}

fn socket_root() -> io::Result<PathBuf> {
    // Darwin's sockaddr_un has a short fixed path field. Use a sticky system
    // directory and a checked private child, independent of TMPDIR and HOME.
    let key = Sha256::digest(directory()?.as_os_str().as_bytes());
    let root =
        Path::new("/private/tmp").join(format!("velto-{}-{}", user(), &format!("{key:x}")[..32]));
    private_directory(&root)?;
    Ok(root)
}

// Keep the lock file across restarts. Only a live kernel lock elects the server.
fn elect(path: &Path) -> io::Result<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    user_data::verify_private(&file)?;
    if !file.metadata()?.is_file() {
        return Err(denied());
    }
    file.try_lock().map_err(|err| match err {
        fs::TryLockError::WouldBlock => io::ErrorKind::AlreadyExists.into(),
        fs::TryLockError::Error(e) => e,
    })?;
    let locked = file.metadata()?;
    let named = path.symlink_metadata()?;
    if locked.dev() != named.dev() || locked.ino() != named.ino() {
        return Err(denied());
    }
    Ok(file)
}

#[derive(Clone, Copy)]
pub enum Service {
    Manager,
    Desktop(u32),
}

impl Service {
    fn path(self) -> io::Result<PathBuf> {
        Ok(socket_root()?.join(match self {
            Self::Manager => "manager".into(),
            Self::Desktop(pid) => format!("gui-{pid}"),
        }))
    }

    pub fn listen(self) -> io::Result<Listener> {
        let lock = match self {
            Self::Manager => Some(elect(&directory()?.join("manager.lock"))?),
            Self::Desktop(pid) if pid == std::process::id() => None,
            Self::Desktop(_) => return Err(denied()),
        };
        Listener::bind(self, self.path()?, lock)
    }

    pub fn connect(self) -> io::Result<Channel> {
        let stream = UnixStream::connect(self.path()?)?;
        // Accept may not yet have associated the server PID with the socket.
        // Wait for a fixed greeting before identifying it or writing any data.
        let mut channel = Channel(stream);
        // A second Manager client may queue behind an engine launch. The
        // calling protocol process still bounds the entire exchange.
        let wait = match self {
            Self::Manager => QUEUE,
            Self::Desktop(_) => Duration::from_secs(4),
        };
        if channel.receive(wait)? != b"Velto" {
            return Err(denied());
        }
        let pid = peer_pid(&channel.0)?;
        match self {
            Self::Manager => verify(pid, Program::Manager, None)?,
            Self::Desktop(expected) if pid == expected => verify(pid, Program::Desktop, None)?,
            _ => return Err(denied()),
        };
        Ok(channel)
    }
}

pub struct Listener {
    socket: UnixListener,
    path: PathBuf,
    identity: Metadata,
    service: Service,
    _lock: Option<File>,
}

impl Listener {
    fn bind(service: Service, path: PathBuf, lock: Option<File>) -> io::Result<Self> {
        // Only the elected server (or the owner of this GUI PID) can retire
        // a stale socket. Never unlink a link, regular file or foreign entry.
        match path.symlink_metadata() {
            Ok(meta)
                if meta.file_type().is_socket() && meta.uid() == user() && meta.nlink() == 1 =>
            {
                fs::remove_file(&path)?
            }
            Ok(_) => return Err(denied()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        let socket = UnixListener::bind(&path)?;
        let identity = path.symlink_metadata()?;
        let listener = Self {
            socket,
            path,
            identity,
            service,
            _lock: lock,
        };
        listener.socket.set_nonblocking(true)?;
        Ok(listener)
    }

    pub fn accept(&self) -> io::Result<Option<Channel>> {
        let (stream, _) = match self.socket.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
            Err(e) => return Err(e),
        };
        stream.set_nonblocking(false)?;
        let pid = peer_pid(&stream)?;
        match self.service {
            Service::Manager => verify(pid, Program::Manager, None)?,
            Service::Desktop(_) => verify(pid, Program::Manager, None)
                .or_else(|_| verify(pid, Program::Desktop, None))?,
        };
        let mut channel = Channel(stream);
        channel.send(b"Velto", Duration::from_secs(4))?;
        Ok(Some(channel))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        if self
            .path
            .symlink_metadata()
            .is_ok_and(|m| m.dev() == self.identity.dev() && m.ino() == self.identity.ino())
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

const MAX: usize = 1024 * 1024;

pub struct Channel(UnixStream);

fn remaining(deadline: Instant) -> io::Result<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|d| !d.is_zero())
        .ok_or_else(|| io::ErrorKind::TimedOut.into())
}

impl Channel {
    pub fn send(&mut self, bytes: &[u8], timeout: Duration) -> io::Result<()> {
        if !(1..=MAX).contains(&bytes.len()) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let deadline = Instant::now() + timeout;
        for mut rest in [&(bytes.len() as u32).to_be_bytes()[..], bytes] {
            while !rest.is_empty() {
                self.0.set_write_timeout(Some(remaining(deadline)?))?;
                let n = self.0.write(rest)?;
                if n == 0 {
                    return Err(io::ErrorKind::WriteZero.into());
                }
                rest = &rest[n..];
            }
        }
        Ok(())
    }

    pub fn receive(&mut self, timeout: Duration) -> io::Result<Vec<u8>> {
        let deadline = Instant::now() + timeout;
        let read = |mut rest: &mut [u8]| -> io::Result<()> {
            while !rest.is_empty() {
                // Darwin may reject SO_RCVTIMEO with EINVAL after peer close,
                // even when a complete final reply is waiting in the socket.
                let wait = remaining(deadline)?;
                let mut fd = libc::pollfd {
                    fd: self.0.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                let ms = wait.as_millis().clamp(1, i32::MAX as u128) as i32;
                // SAFETY: poll borrows one valid descriptor. recv writes at
                // most the length of this live, exclusively borrowed slice.
                let n = unsafe {
                    match libc::poll(&mut fd, 1, ms) {
                        0 => continue,
                        -1 => -1,
                        _ => libc::recv(
                            fd.fd,
                            rest.as_mut_ptr().cast(),
                            rest.len(),
                            libc::MSG_DONTWAIT,
                        ),
                    }
                };
                if n < 0 {
                    let err = io::Error::last_os_error();
                    if matches!(
                        err.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) {
                        continue;
                    }
                    return Err(err);
                }
                let n = n as usize;
                if n == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                rest = &mut rest[n..];
            }
            Ok(())
        };
        let mut header = [0; 4];
        read(&mut header)?;
        let n = u32::from_be_bytes(header) as usize;
        if !(1..=MAX).contains(&n) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut data = vec![0; n];
        read(&mut data)?;
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    const TIMEOUT: Duration = Duration::from_secs(1);

    #[test]
    fn frame_bounds_cover_short_reads_truncation_and_eof() {
        let (mut sender, receiver) = UnixStream::pair().unwrap();
        let mut channel = Channel(receiver);
        for part in [&[0u8, 0, 0][..], &[3, 1], &[2, 3]] {
            sender.write_all(part).unwrap();
        }
        assert_eq!(channel.receive(TIMEOUT).unwrap(), [1, 2, 3]);
        assert!(channel.send(&[], TIMEOUT).is_err());
        assert!(channel.send(&vec![0; MAX + 1], TIMEOUT).is_err());
        for length in [0, MAX as u32 + 1] {
            sender.write_all(&length.to_be_bytes()).unwrap();
            assert_eq!(
                channel.receive(TIMEOUT).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
        sender
            .write_all(&[0, 0, 0, 2, 6, 7, 0, 0, 0, 3, 1])
            .unwrap();
        drop(sender);
        assert_eq!(channel.receive(TIMEOUT).unwrap(), [6, 7]);
        assert_eq!(
            channel.receive(TIMEOUT).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
    }

    #[test]
    fn stale_socket_cleanup_preserves_files_links_and_replacements() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("socket");
        let other = tmp.path().join("preserve");
        fs::write(&other, "preserve").unwrap();
        symlink(&other, &path).unwrap();
        let bind = || Listener::bind(Service::Manager, path.clone(), None);
        assert!(bind().is_err());
        assert!(path.is_symlink());
        fs::remove_file(&path).unwrap();
        drop(UnixListener::bind(&path).unwrap());
        let server = bind().unwrap();
        fs::remove_file(&path).unwrap();
        fs::rename(&other, &path).unwrap();
        drop(server);
        assert!(bind().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"preserve");
    }

    #[test]
    fn manager_election_requires_an_exclusive_private_lock_and_releases_it_on_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("manager.lock");
        let first = elect(&path).unwrap();
        assert_eq!(
            elect(&path).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let ino = first.metadata().unwrap().ino();
        drop(first);
        let next = elect(&path).unwrap();
        assert_eq!(next.metadata().unwrap().ino(), ino);
        drop(next);
        let alias = tmp.path().join("alias");
        symlink(&path, &alias).unwrap();
        assert!(elect(&alias).is_err());
    }

    #[test]
    fn both_ends_of_an_accepted_channel_report_kernel_peer_identity() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("peer");
        let listener = UnixListener::bind(&path).unwrap();
        let client = UnixStream::connect(path).unwrap();
        let (accepted, _) = listener.accept().unwrap();
        assert_eq!(peer_pid(&accepted).unwrap(), std::process::id());
        let mut server = Channel(accepted);
        let mut client = Channel(client);
        server.send(b"Velto", TIMEOUT).unwrap();
        assert_eq!(client.receive(TIMEOUT).unwrap(), b"Velto");
        assert_eq!(peer_pid(&client.0).unwrap(), std::process::id());
        client.send(b"request", TIMEOUT).unwrap();
        assert_eq!(server.receive(TIMEOUT).unwrap(), b"request");
    }

    #[test]
    fn same_uid_without_the_sibling_image_cannot_use_the_channel() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("manager");
        let server = Listener::bind(Service::Manager, path.clone(), None).unwrap();
        let _client = UnixStream::connect(&path).unwrap();
        assert!(server.accept().is_err());
        let pid = std::process::id();
        let created = start(&checked_info(pid).unwrap());
        assert!(original(pid, created).unwrap());
        assert!(!original(pid, created + 1).unwrap());
        assert!(verify(pid, Program::Engine, None).is_err());
        assert!(verify(pid, Program::Desktop, None).is_err());
    }
}

/// Only fold alternate spellings of a missing registered leaf if its
/// canonical parent does not positively report a case-sensitive volume.
pub fn case_sensitive(parent: &Path) -> bool {
    let Ok(path) = std::ffi::CString::new(parent.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: path is a live null-terminated string. Darwin returns 1 for
    // case-sensitive lookup and -1 when the answer cannot be obtained.
    unsafe { libc::pathconf(path.as_ptr(), libc::_PC_CASE_SENSITIVE) == 1 }
}
