//! File authority comes only from startup, never from project text or clients.
#[path = "browser.rs"]
mod browser;
#[path = "relink.rs"]
pub(crate) mod relink;

use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    sync::Mutex,
};

pub(crate) const MAX_BYTES: u64 = 256 * 1024 * 1024;
pub(crate) const PAGE_BYTES: usize = 64 * 1024;
const IN_MEMORY: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(crate) enum ReadMode {
    Whole,
    Playback { available: u64 },
}

pub(crate) struct Prepared {
    pub fingerprint: String,
    pub len: u64,
    pub data: Data,
}

pub(crate) enum Data {
    Bytes(Vec<u8>),
    Pages(Pages),
}

/// The original handle never escapes the grant. Jobs retain this anonymous
/// copy and the digest of each page, even if the source is later replaced.
pub(crate) struct Pages {
    file: Mutex<File>,
    hashes: Vec<[u8; 32]>,
    pub len: u64,
}

impl Pages {
    pub(crate) fn copy(
        mut input: impl Read,
        len: u64,
        available: u64,
    ) -> io::Result<(Self, String)> {
        if len > available {
            return Err(io::Error::other(
                "Media snapshots exceed 8 GiB or 256 files. Unload media or release retained exports.",
            ));
        }
        let mut file = tempfile::tempfile()?;
        let mut hashes = Vec::new();
        let mut digest = Sha256::new();
        let mut buffer = vec![0; PAGE_BYTES];
        let mut remaining = len;
        while remaining != 0 {
            let n = remaining.min(PAGE_BYTES as u64) as usize;
            let page = &mut buffer[..n];
            input.read_exact(page)?;
            digest.update(&*page);
            hashes.push(Sha256::digest(&*page).into());
            file.write_all(page)?;
            remaining -= n as u64;
        }
        file.flush()?;
        Ok((
            Self {
                file: Mutex::new(file),
                hashes,
                len,
            },
            format!("{:x}", digest.finalize()),
        ))
    }

    // Only non-real-time readers call this. A failed read must not leave a
    // partially overwritten page labelled as a successful cache hit.
    pub(crate) fn read(&self, index: usize, buffer: &mut Vec<u8>) -> io::Result<()> {
        let hash = self.hashes.get(index).ok_or_else(changed)?;
        let offset = index as u64 * PAGE_BYTES as u64;
        buffer.resize((self.len - offset).min(PAGE_BYTES as u64) as usize, 0);
        {
            let mut file = self
                .file
                .lock()
                .map_err(|_| io::Error::other("Media snapshot reader failed."))?;
            file.seek(SeekFrom::Start(offset))?;
            file.read_exact(buffer)?;
        }
        if Sha256::digest(buffer.as_slice())[..] != hash[..] {
            return Err(io::Error::other("Media snapshot page fingerprint changed."));
        }
        Ok(())
    }
}

impl Prepared {
    pub(crate) fn into_bytes(self) -> io::Result<(Vec<u8>, String)> {
        match self.data {
            Data::Bytes(bytes) => Ok((bytes, self.fingerprint)),
            Data::Pages(_) => Err(io::Error::other("Expected an in-memory media copy.")),
        }
    }
}

#[derive(Default)]
pub(crate) struct Directories {
    roots: Vec<PathBuf>,
    index: browser::Index,
}

fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Choose a local regular file inside a startup --media-dir without links or traversal.",
    )
}

fn changed() -> io::Error {
    io::Error::other("The media file changed. Check the path and fingerprint and load it again.")
}

fn fingerprint(file: &mut File, size: u64) -> io::Result<String> {
    let mut digest = Sha256::new();
    if io::copy(&mut file.take(size + 1), &mut digest)? != size {
        return Err(changed());
    }
    Ok(format!("{:x}", digest.finalize()))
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
        Ok(Self {
            roots,
            index: Default::default(),
        })
    }

    fn checked(&self, path: &Path) -> io::Result<PathBuf> {
        let root = self
            .roots
            .iter()
            .find(|root| path.starts_with(root))
            .ok_or_else(denied)?;
        let current = Self::check_components(root, path)?;
        if !plain(&current)?.is_file() {
            return Err(denied());
        }
        let canonical = current.canonicalize()?;
        if local(&canonical)? != path {
            return Err(denied());
        }
        Ok(canonical)
    }

    fn check_components(root: &Path, path: &Path) -> io::Result<PathBuf> {
        let mut current = root.to_owned();
        if !plain(&current)?.is_dir() || local(&current.canonicalize()?)? != root {
            return Err(denied());
        }
        for component in path.strip_prefix(root).map_err(|_| denied())?.components() {
            if !matches!(component, Component::Normal(_)) {
                return Err(denied());
            }
            current.push(component);
            plain(&current)?;
        }
        Ok(current)
    }

    fn media_path(project: &Path, name: &str) -> io::Result<PathBuf> {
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
        Ok(path)
    }

    pub(crate) fn checked_path(&self, project: &Path, name: &str) -> io::Result<PathBuf> {
        self.checked(&Self::media_path(project, name)?)
    }

    pub(crate) fn read(
        &self,
        project: &Path,
        name: &str,
        pin: Option<&str>,
    ) -> io::Result<(Vec<u8>, String)> {
        self.snapshot(project, name, pin, ReadMode::Whole)?
            .into_bytes()
    }

    pub(crate) fn snapshot(
        &self,
        project: &Path,
        name: &str,
        pin: Option<&str>,
        mode: ReadMode,
    ) -> io::Result<Prepared> {
        let (data, len, fingerprint) =
            self.read_verified(project, name, pin, mode, |file, size| {
                if let ReadMode::Playback { available } = mode
                    && size > IN_MEMORY
                {
                    let (pages, hash) = Pages::copy(file, size, available)?;
                    return Ok((Data::Pages(pages), hash));
                }
                let mut bytes = Vec::new();
                bytes
                    .try_reserve_exact(size as usize)
                    .map_err(io::Error::other)?;
                bytes.resize(size as usize, 0);
                file.read_exact(&mut bytes)?;
                let hash = Sha256::digest(&bytes);
                Ok((Data::Bytes(bytes), format!("{hash:x}")))
            })?;
        Ok(Prepared {
            fingerprint,
            len,
            data,
        })
    }

    /// Link restoration needs both passes over the original but retains no copy.
    pub(crate) fn verify_original(&self, project: &Path, name: &str) -> io::Result<(u64, String)> {
        let ((), len, hash) =
            self.read_verified(project, name, None, ReadMode::Whole, |file, size| {
                Ok(((), fingerprint(file, size)?))
            })?;
        Ok((len, hash))
    }

    fn read_verified<T>(
        &self,
        project: &Path,
        name: &str,
        pin: Option<&str>,
        mode: ReadMode,
        read: impl FnOnce(&mut File, u64) -> io::Result<(T, String)>,
    ) -> io::Result<(T, u64, String)> {
        self.read_verified_with(project, name, pin, mode, read, fingerprint)
    }

    fn read_verified_with<T>(
        &self,
        project: &Path,
        name: &str,
        pin: Option<&str>,
        mode: ReadMode,
        read: impl FnOnce(&mut File, u64) -> io::Result<(T, String)>,
        verify: impl FnOnce(&mut File, u64) -> io::Result<String>,
    ) -> io::Result<(T, u64, String)> {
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
        if matches!(mode, ReadMode::Whole) && size > MAX_BYTES {
            return Err(io::Error::other("Media files must fit within 256 MiB."));
        }
        // Both RIFF and FORM store the length minus eight in a 32-bit field.
        if size > u64::from(u32::MAX) + 8 {
            return Err(io::Error::other(
                "Media exceeds the WAV or AIFF container size.",
            ));
        }
        let (data, hash) = read(&mut file, size)?;
        if pin.is_some_and(|pin| pin != hash) {
            return Err(changed());
        }
        file.rewind()?;
        if verify(&mut file, size)? != hash || self.checked(&path)? != canonical {
            return Err(changed());
        }
        check_handle(&file, &canonical)?;
        Ok((data, size, hash))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preload_link_verification_keeps_both_passes_and_whole_file_limits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let project = root.join("project.velto");
        let name = "original.aiff";
        let path = root.join(name);
        let marker = vec![b'x'; PAGE_BYTES + 9];
        std::fs::write(&path, &marker).unwrap();
        assert_eq!(
            Directories::default()
                .verify_original(&project, name)
                .unwrap_err()
                .kind(),
            io::ErrorKind::PermissionDenied
        );
        let grants = Directories::new(vec![root]).unwrap();
        let (len, hash) = grants.verify_original(&project, name).unwrap();
        assert_eq!(len, marker.len() as u64);
        assert_eq!(hash, format!("{:x}", Sha256::digest(&marker)));
        std::fs::write(&path, vec![b'y'; marker.len()]).unwrap();
        // A stale first pass with exactly the same length must fail the reread.
        let error = grants
            .read_verified(&project, name, None, ReadMode::Whole, |_, _| Ok(((), hash)))
            .unwrap_err();
        assert!(error.to_string().contains("changed"));
        let mut file = File::open(&path).unwrap();
        assert!(fingerprint(&mut file, len - 1).is_err());
        file.rewind().unwrap();
        assert!(fingerprint(&mut file, len + 1).is_err());
        drop(file);
        File::create(&path).unwrap().set_len(MAX_BYTES + 1).unwrap();
        assert!(
            grants
                .verify_original(&project, name)
                .unwrap_err()
                .to_string()
                .contains("256 MiB")
        );
    }

    #[test]
    fn streamed_media_marker_detects_corrupt_short_and_missing_pages() {
        let mut marker = vec![b'x'; PAGE_BYTES];
        marker.extend(b"end");
        let len = marker.len() as u64;
        assert!(Pages::copy(marker.as_slice(), len, len - 1).is_err());
        assert!(Pages::copy(marker.as_slice(), len + 1, len + 1).is_err());
        let (pages, hash) = Pages::copy(marker.as_slice(), len, len).unwrap();
        assert_eq!(hash, format!("{:x}", Sha256::digest(&marker)));
        let mut page = Vec::new();
        pages.read(1, &mut page).unwrap();
        assert_eq!(page, b"end");
        {
            let mut file = pages.file.lock().unwrap();
            file.rewind().unwrap();
            file.write_all(b"y").unwrap();
            file.set_len(len - 1).unwrap();
        }
        assert!(
            pages
                .read(0, &mut page)
                .unwrap_err()
                .to_string()
                .contains("fingerprint")
        );
        assert_eq!(
            pages.read(1, &mut page).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert!(pages.read(2, &mut page).is_err());
    }

    #[test]
    fn streamed_media_playback_grant_does_not_expand_whole_file_access() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let project = root.join("project.velto");
        let name = "marker.wav";
        let path = root.join(name);
        let mode = ReadMode::Playback { available: 0 };
        let granted = Directories::new(vec![root]).unwrap();
        std::fs::write(&path, b"marker").unwrap();
        assert!(
            Directories::default()
                .snapshot(&project, name, None, mode)
                .is_err()
        );
        assert!(
            granted
                .snapshot(&project, name, Some(&"0".repeat(64)), mode)
                .is_err()
        );
        let data = granted.snapshot(&project, name, None, mode).unwrap();
        assert_eq!(
            data.into_bytes().unwrap(),
            granted.read(&project, name, None).unwrap()
        );
        // Check both admission policies before attempting to copy any data.
        File::create(&path).unwrap().set_len(MAX_BYTES + 1).unwrap();
        assert!(
            granted
                .read(&project, name, None)
                .unwrap_err()
                .to_string()
                .contains("256 MiB")
        );
        let error = granted.snapshot(&project, name, None, mode).err().unwrap();
        assert!(error.to_string().contains("8 GiB"));
    }
}
