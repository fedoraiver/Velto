//! Local account storage shared by the Manager and engine. Only direct Git
//! history can select a home directory outside the account database.
#[path = "security.rs"]
mod security;
#[cfg(test)]
#[path = "tests.rs"]
mod tests;

use rustix::{
    fs::{Mode, OFlags, mkdirat, open, openat},
    io::Errno,
    process::{geteuid, getuid},
};
use std::{
    ffi::{CStr, OsStr, c_void},
    fs::File,
    io::{self, Read, Write},
    mem::MaybeUninit,
    os::{fd::AsRawFd, unix::ffi::OsStrExt, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    ptr,
};

fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Cannot verify local account storage.",
    )
}

fn account_home() -> io::Result<PathBuf> {
    let uid = geteuid();
    if uid != getuid() {
        return Err(denied());
    }
    let mut entry = MaybeUninit::<libc::passwd>::uninit();
    let mut result = ptr::null_mut();
    let mut buf = vec![0u8; 16 * 1024];
    // SAFETY: getpwuid_r initializes entry on success. Copy pw_dir before
    // releasing its backing buffer. No process-global passwd pointer escapes.
    unsafe {
        let status = libc::getpwuid_r(
            uid.as_raw(),
            entry.as_mut_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut result,
        );
        if status != 0 || result.is_null() {
            return Err(denied());
        }
        let entry = entry.assume_init();
        if entry.pw_uid != uid.as_raw() || entry.pw_dir.is_null() {
            return Err(denied());
        }
        Ok(PathBuf::from(OsStr::from_bytes(
            CStr::from_ptr(entry.pw_dir).to_bytes(),
        )))
    }
}

// Darwin mode bits alone do not describe extended grants. Keep the usual
// deny-delete entries on user directories, but reject additional grants.
fn check_acl(file: &File) -> io::Result<()> {
    unsafe extern "C" {
        fn acl_get_fd(fd: libc::c_int) -> *mut c_void;
        fn acl_get_entry(acl: *mut c_void, id: libc::c_int, entry: *mut *mut c_void)
        -> libc::c_int;
        fn acl_get_tag_type(entry: *mut c_void, tag: *mut libc::c_int) -> libc::c_int;
        fn acl_free(obj: *mut c_void) -> libc::c_int;
    }
    // sys/acl.h on Darwin uses zero for the first entry and -1 to advance.
    const ACL_FIRST_ENTRY: i32 = 0;
    const ACL_NEXT_ENTRY: i32 = -1;
    const ACL_EXTENDED_DENY: i32 = 2;
    // SAFETY: file remains open. Entries are borrowed from the owned ACL
    // and inspected only on success, before the single matching acl_free.
    unsafe {
        let acl = acl_get_fd(file.as_raw_fd());
        if acl.is_null() {
            let e = io::Error::last_os_error();
            return if e.raw_os_error() == Some(libc::ENOENT) {
                Ok(())
            } else {
                Err(e)
            };
        }
        let mut id = ACL_FIRST_ENTRY;
        let mut entry = ptr::null_mut();
        let result = loop {
            if acl_get_entry(acl, id, &mut entry) != 0 {
                // Darwin reports EINVAL at the end of a valid ACL.
                let e = io::Error::last_os_error();
                break if e.raw_os_error() == Some(libc::EINVAL) {
                    Ok(())
                } else {
                    Err(e)
                };
            }
            let mut tag = 0;
            if acl_get_tag_type(entry, &mut tag) != 0 || tag != ACL_EXTENDED_DENY {
                break Err(denied());
            }
            id = ACL_NEXT_ENTRY;
        };
        acl_free(acl);
        result
    }
}

/// Check an open, owner-only directory or single-link regular file.
pub fn verify_private(file: &File) -> io::Result<()> {
    let m = file.metadata()?;
    let mode = if m.is_dir() {
        0o700
    } else if m.is_file() && m.nlink() == 1 {
        0o600
    } else {
        return Err(denied());
    };
    if m.uid() != geteuid().as_raw() || m.mode() & 0o7777 != mode {
        return Err(denied());
    }
    check_acl(file)
}

fn check_parent(dir: &File) -> io::Result<()> {
    let m = dir.metadata()?;
    if m.uid() != geteuid().as_raw() || m.mode() & 0o022 != 0 {
        return Err(denied());
    }
    check_acl(dir)
}

fn storage(home: &Path, versions: bool) -> io::Result<PathBuf> {
    resolve_storage(home, versions, true).map(|(path, _)| path)
}

fn resolve_storage(home: &Path, versions: bool, create: bool) -> io::Result<(PathBuf, File)> {
    if !home.is_absolute() || home.parent().is_none() || home.canonicalize()? != home {
        return Err(denied());
    }
    let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDONLY;
    let mut dir = File::from(open(home, flags, Mode::empty())?);
    let mut path = home.to_owned();
    check_parent(&dir)?;
    // Resolve each child relative to its verified parent. A concurrent
    // creator may win mkdir, but its directory must pass the same checks.
    for name in ["Library", "Application Support", "Velto"]
        .into_iter()
        .chain(versions.then_some("Versions"))
    {
        if create
            && let Err(e) = mkdirat(&dir, name, Mode::RWXU)
            && e != Errno::EXIST
        {
            return Err(e.into());
        }
        dir = File::from(openat(&dir, name, flags, Mode::empty())?);
        if matches!(name, "Velto" | "Versions") {
            verify_private(&dir)?;
        } else {
            check_parent(&dir)?;
        }
        path.push(name);
    }
    verify_name(&dir, &path)?;
    Ok((path, dir))
}

fn verify_name(file: &File, path: &Path) -> io::Result<()> {
    let actual = file.metadata()?;
    let named = path.symlink_metadata()?;
    if actual.dev() != named.dev() || actual.ino() != named.ino() || path.canonicalize()? != path {
        return Err(denied());
    }
    Ok(())
}

/// The current OS account determines the authority, regardless of HOME,
/// settings, package location or the environment of the launching client.
pub fn directory() -> io::Result<PathBuf> {
    storage(&account_home()?, false)
}

/// Managed saves pass None. Direct sessions retain their explicit home.
pub fn history_directory(direct_home: Option<&Path>) -> io::Result<PathBuf> {
    match direct_home {
        Some(home) => storage(home, true),
        None => storage(&account_home()?, true),
    }
}

// Never unlink this file. The descriptor, not its presence, owns the lease.
// An availability query must not create account storage or reserve a device.
fn realtime_at(home: &Path, acquire: bool) -> io::Result<Option<File>> {
    let (path, dir) = match resolve_storage(home, false, acquire) {
        Err(e) if !acquire && e.kind() == io::ErrorKind::NotFound && home.is_dir() => {
            return Ok(None);
        }
        other => other?,
    };
    let name = "Realtime.v1.lock";
    let access = if acquire {
        OFlags::CREATE | OFlags::RDWR
    } else {
        OFlags::RDONLY
    };
    let file = match openat(
        &dir,
        name,
        access | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW,
        Mode::RUSR | Mode::WUSR,
    ) {
        Err(Errno::NOENT) if !acquire => {
            verify_name(&dir, &path)?;
            return Ok(None);
        }
        other => File::from(other?),
    };
    verify_private(&file)?;
    if !file.metadata()?.is_file() {
        return Err(denied());
    }
    let result = if acquire {
        file.try_lock()
    } else {
        file.try_lock_shared()
    };
    result.map_err(|e| match e {
        std::fs::TryLockError::WouldBlock => io::Error::from(io::ErrorKind::WouldBlock),
        std::fs::TryLockError::Error(err) => err,
    })?;
    verify_private(&file)?;
    verify_name(&dir, &path)?;
    verify_name(&file, &path.join(name))?;
    Ok(acquire.then_some(file))
}

pub fn realtime_available() -> bool {
    account_home()
        .and_then(|home| realtime_at(&home, false))
        .is_ok()
}

pub fn acquire_realtime() -> io::Result<File> {
    realtime_at(&account_home()?, true)?.ok_or_else(denied)
}

const KEY: &str = "Account.v1";

/// A fresh key can protect an isolated session in memory. It cannot select
/// the account key, replace it or export private bytes to the caller.
pub struct ProtectionKey(Vec<u8>);

impl ProtectionKey {
    pub fn generate() -> io::Result<Self> {
        security::generate().map(Self)
    }

    pub fn protect(&self, data: &[u8], encrypt: bool) -> io::Result<Vec<u8>> {
        security::protect(&self.0, data, encrypt)
    }
}

fn read_key(root: &Path) -> io::Result<ProtectionKey> {
    // P-256 external private representation is 04 || X || Y || K.
    let path = root.join(KEY);
    let file = File::from(open(
        &path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )?);
    verify_private(&file)?;
    let mut bytes = Vec::new();
    (&file).take(98).read_to_end(&mut bytes)?;
    if bytes.len() != 97 {
        return Err(denied());
    }
    verify_name(&file, &path)?;
    Ok(ProtectionKey(bytes))
}

fn protect_at(root: &Path, data: &[u8], encrypt: bool) -> io::Result<Vec<u8>> {
    let key = match read_key(root) {
        Err(e) if encrypt && e.kind() == io::ErrorKind::NotFound => {
            // A first launch may race another engine. Publish only a complete
            // key and always reopen the winner. Never replace a damaged key.
            let mut temp = tempfile::NamedTempFile::new_in(root)?;
            verify_private(temp.as_file())?;
            temp.write_all(&ProtectionKey::generate()?.0)?;
            temp.as_file().sync_all()?;
            verify_name(temp.as_file(), temp.path())?;
            if let Err(e) = temp.persist_noclobber(root.join(KEY))
                && e.error.kind() != io::ErrorKind::AlreadyExists
            {
                return Err(e.error);
            }
            read_key(root)?
        }
        other => other?,
    };
    key.protect(data, encrypt)
}

/// Use the same account key across local processes. Decryption never creates
/// a replacement key, consults a caller-supplied path or prompts the user.
pub fn protect(data: &mut [u8], encrypt: bool) -> io::Result<Vec<u8>> {
    protect_at(&directory()?, data, encrypt)
}
