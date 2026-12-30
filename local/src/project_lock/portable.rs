use super::Identity;
use sha2::{Digest, Sha256};
use std::{io, path::Path};

pub(super) fn identify(path: &Path) -> io::Result<Identity> {
    let path = path.canonicalize()?;
    let metadata = path.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::other("Expected a project file."));
    }
    let key = Sha256::digest(path.as_os_str().as_encoded_bytes());
    #[cfg(unix)]
    let file = {
        use std::os::unix::fs::MetadataExt;
        format!("file-{:x}-{:x}", metadata.dev(), metadata.ino())
    };
    #[cfg(not(unix))]
    let file = format!("file-{key:x}");
    Ok(Identity {
        path: format!("path-{key:x}"),
        file,
    })
}

// Linux abstract names disappear when their last descriptor closes.
#[cfg(target_os = "linux")]
pub(super) type Guard = std::os::unix::net::UnixDatagram;

#[cfg(target_os = "linux")]
pub(super) fn reserve(key: &str) -> io::Result<Guard> {
    use std::os::{linux::net::SocketAddrExt, unix::net::SocketAddr};
    let name = format!("Velto.Project.v1.{key}");
    let address = SocketAddr::from_abstract_name(name.as_bytes())?;
    Guard::bind_addr(&address).map_err(|e| match e.kind() {
        io::ErrorKind::AddrInUse => io::ErrorKind::AlreadyExists.into(),
        _ => e,
    })
}

#[cfg(not(target_os = "linux"))]
pub(super) type Guard = std::fs::File;

#[cfg(not(target_os = "linux"))]
pub(super) fn reserve(key: &str) -> io::Result<Guard> {
    // Never unlink a lock file under a concurrent opener. Only its kernel lock
    // denotes ownership, so an interrupted process cannot leave a stale claim.
    let directory = std::env::temp_dir().join("velto-project-locks");
    std::fs::create_dir_all(&directory)?;
    let guard = Guard::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(key))?;
    guard.try_lock().map_err(|e| match e {
        std::fs::TryLockError::WouldBlock => io::Error::from(io::ErrorKind::AlreadyExists),
        std::fs::TryLockError::Error(e) => e,
    })?;
    Ok(guard)
}
