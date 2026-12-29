//! File authority comes only from startup, never from project text or clients.
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    io::{self, Read, Seek},
    path::{Component, Path, PathBuf},
};

pub(crate) const MAX_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Directories(Vec<PathBuf>);

fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Choose a local regular file inside a startup --media-dir without links or traversal.",
    )
}

fn changed() -> io::Error {
    io::Error::other("The media file changed. Check the path and fingerprint and load it again.")
}

fn plain(path: &Path) -> io::Result<Metadata> {
    let meta = path.symlink_metadata()?;
    #[cfg(windows)]
    let link = {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let link = meta.is_symlink();
    if link {
        return Err(denied());
    }
    Ok(meta)
}

/// Verify the still-open output without opening the destination for reading.
pub(crate) fn check_published(file: &File, path: &Path) -> io::Result<()> {
    let canonical = path.canonicalize()?;
    if !plain(path)?.is_file() || local(&canonical)? != local(&std::path::absolute(path)?)? {
        return Err(denied());
    }
    check_handle(file, &canonical)
}

// Use ordinary absolute paths for the lexical check, including when the
// engine opened a project via Windows canonicalization (verbatim prefix).
fn local(path: &Path) -> io::Result<PathBuf> {
    if path.components().any(|p| p == Component::ParentDir) {
        return Err(denied());
    }
    #[cfg(windows)]
    let path = {
        use std::path::Prefix;
        let name = path.to_str().ok_or_else(denied)?;
        let path = Path::new(name.strip_prefix(r"\\?\").unwrap_or(name));
        match path.components().next() {
            Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)) => (),
            _ => return Err(denied()),
        }
        path
    };
    std::path::absolute(path)
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(crate) fn check_handle(file: &File, canonical: &Path) -> io::Result<()> {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle, GetFinalPathNameByHandleW,
    };
    let mut name = vec![0u16; 32768];
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The file outlives both calls and the buffer length is in UTF-16 code units.
    let n = unsafe {
        if GetFileInformationByHandle(file.as_raw_handle(), &mut info) == 0 {
            return Err(io::Error::last_os_error());
        }
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            name.as_mut_ptr(),
            name.len() as u32,
            0,
        )
    } as usize;
    if n == 0
        || n >= name.len()
        || info.nNumberOfLinks != 1
        || Path::new(&std::ffi::OsString::from_wide(&name[..n])) != canonical
    {
        return Err(denied());
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn check_handle(file: &File, canonical: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let actual = file.metadata()?;
    let expected = plain(canonical)?;
    if actual.nlink() != 1 || actual.dev() != expected.dev() || actual.ino() != expected.ino() {
        return Err(denied());
    }
    Ok(())
}

#[cfg(not(any(unix, all(windows, target_arch = "x86_64"))))]
pub(crate) fn check_handle(_: &File, _: &Path) -> io::Result<()> {
    Err(denied())
}

impl Directories {
    pub(crate) fn new(paths: Vec<PathBuf>) -> io::Result<Self> {
        let mut roots = Vec::new();
        for path in paths {
            let path = local(&std::path::absolute(path)?)?;
            if path.parent().is_none() || !plain(&path)?.is_dir() {
                return Err(denied());
            }
            #[cfg(all(windows, target_arch = "x86_64"))]
            {
                use std::os::windows::ffi::OsStrExt;
                use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
                let drive: Vec<_> = path.as_os_str().encode_wide().take(3).chain([0]).collect();
                // Only removable, fixed and RAM disks. No mapped network drives.
                if !matches!(unsafe { GetDriveTypeW(drive.as_ptr()) }, 2 | 3 | 6) {
                    return Err(denied());
                }
            }
            let root = local(&path.canonicalize()?)?;
            if root != path {
                return Err(denied());
            }
            roots.push(root);
        }
        Ok(Self(roots))
    }

    fn checked(&self, path: &Path) -> io::Result<PathBuf> {
        let root = self
            .0
            .iter()
            .find(|root| path.starts_with(root))
            .ok_or_else(denied)?;
        let mut current = root.clone();
        if !plain(&current)?.is_dir() || local(&current.canonicalize()?)? != *root {
            return Err(denied());
        }
        for component in path.strip_prefix(root).map_err(|_| denied())?.components() {
            if !matches!(component, Component::Normal(_)) {
                return Err(denied());
            }
            current.push(component);
            plain(&current)?;
        }
        if !plain(&current)?.is_file() {
            return Err(denied());
        }
        let canonical = current.canonicalize()?;
        if local(&canonical)? != path {
            return Err(denied());
        }
        Ok(canonical)
    }

    pub(crate) fn checked_path(&self, project: &Path, name: &str) -> io::Result<PathBuf> {
        super::validate_path(name).map_err(|_| denied())?;
        let path = local(&super::resolve(&local(project)?, name).ok_or_else(denied)?)?;
        if !path.extension().is_some_and(|ext| {
            ["wav", "aif", "aiff"]
                .iter()
                .any(|s| ext.eq_ignore_ascii_case(s))
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Choose a WAV or AIFF file.",
            ));
        }
        self.checked(&path)
    }

    pub(crate) fn read(
        &self,
        project: &Path,
        name: &str,
        pin: Option<&str>,
    ) -> io::Result<(Vec<u8>, String)> {
        let canonical = self.checked_path(project, name)?;
        let path = local(&canonical)?;
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1).custom_flags(0x00200000); // Deny write/delete and open reparse points themselves.
        }
        let mut file = options.open(&canonical)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || self.checked(&path)? != canonical {
            return Err(denied());
        }
        check_handle(&file, &canonical)?;
        let size = metadata.len();
        if size > MAX_BYTES {
            return Err(io::Error::other("Media files must fit within 256 MiB."));
        }
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size as usize)
            .map_err(io::Error::other)?;
        file.by_ref().take(size).read_to_end(&mut bytes)?;
        let hash = Sha256::digest(&bytes);
        let fingerprint = format!("{hash:x}");
        if bytes.len() as u64 != size || pin.is_some_and(|pin| pin != fingerprint) {
            return Err(changed());
        }
        file.rewind()?;
        let mut verify = Sha256::new();
        if io::copy(&mut file.by_ref().take(size + 1), &mut verify)? != size
            || verify.finalize() != hash
            || self.checked(&path)? != canonical
        {
            return Err(changed());
        }
        check_handle(&file, &canonical)?;
        Ok((bytes, fingerprint))
    }
}
