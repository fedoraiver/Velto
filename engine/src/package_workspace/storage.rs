//! File ownership, version checks and a bounded inventory of the unpacked tree.
use super::Index;
use crate::plugin_state::resources::linked;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

// Above the combined package limits, including its header and indexes.
const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub(super) type Id = (u64, u64);

fn unsafe_path() -> io::Error {
    io::Error::other(
        "Expected a local package file or directory without links, aliases or reparse points.",
    )
}

#[cfg(all(windows, target_arch = "x86_64"))]
pub(super) fn identity(file: &File) -> io::Result<Id> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The handle and output buffer both outlive this call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if file.metadata()?.is_file() && info.nNumberOfLinks != 1 {
        return Err(unsafe_path());
    }
    let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    Ok((u64::from(info.dwVolumeSerialNumber), index))
}

#[cfg(unix)]
pub(super) fn identity(file: &File) -> io::Result<Id> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata()?;
    if meta.is_file() && meta.nlink() != 1 {
        return Err(unsafe_path());
    }
    Ok((meta.dev(), meta.ino()))
}

#[cfg(not(any(unix, all(windows, target_arch = "x86_64"))))]
pub(super) fn identity(_: &File) -> io::Result<Id> {
    Err(unsafe_path())
}

pub(crate) fn creation_receipt(published: File, path: &Path) -> io::Result<File> {
    let receipt = File::open(path)?;
    if identity(&receipt)? != identity(&published)? {
        return Err(unsafe_path());
    }
    crate::media::access::check_published(&receipt, path)?;
    Ok(receipt)
}

fn open(path: &Path, dir: bool, writable: bool) -> io::Result<File> {
    let check = |meta: fs::Metadata| {
        if linked(&meta) || (dir && !meta.is_dir()) || (!dir && !meta.is_file()) {
            return Err(unsafe_path());
        }
        Ok(())
    };
    check(path.symlink_metadata()?)?;
    let mut options = File::options();
    options.read(true).write(writable);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Open reparse points themselves. Directories need backup semantics.
        options.custom_flags(0x00200000 | if dir { 0x02000000 } else { 0 });
        if dir {
            // Do not allow a junction or another tree to replace the
            // directory while it is being inspected or cleaned.
            options.share_mode(3);
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = options.open(path)?;
    check(file.metadata()?)?;
    identity(&file)?;
    Ok(file)
}

pub(crate) fn regular(path: &Path) -> io::Result<File> {
    open(path, false, false)
}

pub(crate) fn directory(path: &Path) -> io::Result<File> {
    open(path, true, false)
}

pub(super) fn private_temp(parent: &Path, prefix: Option<&str>) -> io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    if let Some(prefix) = prefix {
        builder.prefix(prefix).suffix(".veltopack.workspace");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    let temp = builder.tempdir_in(parent)?;
    #[cfg(target_os = "macos")]
    velto_local::user_data::verify_private(&directory(temp.path())?)?;
    Ok(temp)
}

pub(super) fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(target_os = "macos"))]
    fs::create_dir(path)
}

pub(crate) fn verify_directory(path: &Path, pinned: &File) -> io::Result<()> {
    if identity(&directory(path)?)? != identity(pinned)? {
        return Err(unsafe_path());
    }
    Ok(())
}

fn read_bounded<W: Write>(
    file: &File,
    start: impl FnOnce(usize) -> io::Result<W>,
) -> io::Result<W> {
    let size = file.metadata()?.len();
    if size > MAX_BYTES {
        return Err(io::Error::other("Package file exceeds the size limit."));
    }
    let mut output = start(size as usize)?;
    if io::copy(&mut file.take(size + 1), &mut output)? != size {
        return Err(io::Error::other("Package file changed during collection."));
    }
    Ok(output)
}

fn digest(file: &File) -> io::Result<[u8; 32]> {
    let hash = read_bounded(file, |_| Ok(Sha256::new()))?;
    Ok(hash.finalize().into())
}

pub(super) fn member_matches(root: &Path, key: &Path, hash: &[u8; 32]) -> io::Result<bool> {
    let path = root.join(key);
    let parent = path.parent().unwrap();
    let guard = directory(parent)?;
    let matches = digest(&regular(&path)?)? == *hash;
    verify_directory(parent, &guard)?;
    Ok(matches)
}

pub(super) fn verify_member(root: &Path, key: &Path, hash: &[u8; 32]) -> io::Result<()> {
    if !member_matches(root, key, hash)? {
        return Err(io::Error::other("A borrowed package member changed."));
    }
    Ok(())
}

pub(crate) struct Version {
    // Windows cannot replace an open destination with MoveFileEx. Keep
    // its volume/file ID and creation stamp, and reopen only for verification.
    pub(super) id: Id,
    #[cfg(windows)]
    created: std::time::SystemTime,
    #[cfg(not(windows))]
    _pin: File,
    hash: [u8; 32],
}

impl super::Workspace {
    /// Local recovery for a package with no project ID. The draft store also
    /// binds the canonical path. Neither this key nor the file's identity is
    /// ever used to restore actor grants or assign a public project ID.
    pub(crate) fn local_recovery_key(&self) -> String {
        let version = &self.original;
        let (volume, file) = version.id;
        let mut key = Sha256::new_with_prefix(b"Velto.LocalRecovery.v1");
        key.update(volume.to_le_bytes());
        key.update(file.to_le_bytes());
        #[cfg(windows)]
        if let Ok(created) = version.created.duration_since(std::time::UNIX_EPOCH) {
            key.update(created.as_nanos().to_le_bytes());
        }
        key.update(version.hash);
        format!("local_{:x}", key.finalize())
    }
}

impl Version {
    pub(super) fn read(path: &Path) -> io::Result<Self> {
        let file = regular(path)?;
        Ok(Self {
            id: identity(&file)?,
            hash: digest(&file)?,
            #[cfg(windows)]
            created: file.metadata()?.created()?,
            #[cfg(not(windows))]
            _pin: file,
        })
    }

    // A same-name Windows rename may inherit a recently deleted file's
    // creation time. Capture it on the published handle, never by reopening
    // a potentially substituted path or by using the pre-rename timestamp.
    pub(crate) fn published(file: File, hash: [u8; 32]) -> io::Result<Self> {
        Ok(Self {
            id: identity(&file)?,
            #[cfg(windows)]
            created: file.metadata()?.created()?,
            #[cfg(not(windows))]
            _pin: file,
            hash,
        })
    }

    pub(crate) fn staged(temp: &tempfile::NamedTempFile) -> io::Result<Self> {
        let next = Self::read(temp.path())?;
        if next.id != identity(temp.as_file())? {
            return Err(unsafe_path());
        }
        Ok(next)
    }

    // The verified handle follows the staged file through the atomic rename.
    // Windows may assign the destination's creation time at that point.
    // Keep the pre-commit receipt if the metadata query fails, so that the
    // next write will still check the original identity and digest.
    pub(super) fn after_publish(self, file: File) -> Self {
        Self::published(file, self.hash).unwrap_or(self)
    }

    pub(crate) fn verify(&self, path: &Path) -> Result<(), String> {
        self.verify_with(path, digest)
    }

    /// Hash the exact bytes handed to the history writer. A separate read
    /// after verification could capture a substituted file.
    pub(super) fn verified_bytes(&self, path: &Path) -> Result<Vec<u8>, String> {
        let mut bytes = Vec::new();
        self.verify_with(path, |file| {
            bytes = read_bounded(file, |size| {
                let mut data = Vec::new();
                data.try_reserve_exact(size + 1).map_err(io::Error::other)?;
                Ok(data)
            })?;
            Ok(Sha256::digest(&bytes).into())
        })?;
        Ok(bytes)
    }

    pub(super) fn matches_bytes(&self, bytes: &[u8]) -> bool {
        self.matches_hash(Sha256::digest(bytes).into())
    }

    pub(super) fn matches_hash(&self, hash: [u8; 32]) -> bool {
        hash == self.hash
    }

    fn verify_with(
        &self,
        path: &Path,
        read: impl FnOnce(&File) -> io::Result<[u8; 32]>,
    ) -> Result<(), String> {
        let matches = || -> io::Result<bool> {
            let id = self.id;
            let file = regular(path)?;
            #[cfg(windows)]
            if file.metadata()?.created()? != self.created {
                return Ok(false);
            }
            Ok(identity(&file)? == id
                && read(&file)? == self.hash
                && identity(&regular(path)?)? == id)
        };
        match matches() {
            Ok(true) => Ok(()),
            _ => Err(format!(
                "Package conflict: '{}' was changed, replaced or is inaccessible.",
                path.display()
            )),
        }
    }
}

const OWNER: &str = "owner";

pub(super) struct Lease {
    home: PathBuf,
    home_dir: Option<File>,
    tree: Option<File>,
    lock: Option<File>,
}

impl Lease {
    pub(super) fn acquire(home: &Path, package: &Path, fresh: bool) -> io::Result<Self> {
        let home_dir = directory(home)?;
        #[cfg(target_os = "macos")]
        velto_local::user_data::verify_private(&home_dir)?;
        let owner = home.join(OWNER);
        let mut file = if fresh {
            let mut options = File::options();
            #[cfg(target_os = "macos")]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options
                .read(true)
                .write(true)
                .create_new(true)
                .open(&owner)?
        } else {
            open(&owner, false, true)?
        };
        #[cfg(target_os = "macos")]
        velto_local::user_data::verify_private(&file)?;
        file.try_lock().map_err(|_| {
            io::Error::other("The package workspace is already in use or cannot be locked.")
        })?;
        // Bind the marker to this directory and package path. It is never
        // consulted for content hashes, source paths or link permissions.
        let marker = format!(
            "velto-workspace-1 {:?} {:x}\n",
            identity(&home_dir)?,
            Sha256::digest(package.as_os_str().as_encoded_bytes())
        );
        if fresh {
            file.write_all(marker.as_bytes())?;
            file.sync_all()?;
        } else {
            let mut bytes = Vec::new();
            Read::by_ref(&mut file)
                .take(marker.len() as u64 + 1)
                .read_to_end(&mut bytes)?;
            if bytes != marker.as_bytes() {
                return Err(io::Error::other("Unrecognized package workspace."));
            }
        }
        let lease = Self {
            home: home.to_owned(),
            home_dir: Some(home_dir),
            tree: None,
            lock: Some(file),
        };
        lease.verify()?;
        Ok(lease)
    }

    pub(super) fn pin_tree(&mut self) -> io::Result<()> {
        self.tree = Some(directory(&self.home.join("files"))?);
        self.verify()
    }

    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn hide(&self) -> io::Result<()> {
        use std::os::windows::{
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        };
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FILE_BASIC_INFO,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, FileBasicInfo,
            SetFileInformationByHandle,
        };

        // Keep attribute-write access optional and short-lived. Set the bit on
        // the same handle we checked, never on a path resolved a second time.
        let dir = File::options()
            .access_mode(FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&self.home)?;
        let meta = dir.metadata()?;
        if !meta.is_dir()
            || linked(&meta)
            || identity(&dir)? != identity(self.home_dir.as_ref().unwrap())?
        {
            return Err(unsafe_path());
        }
        let info = FILE_BASIC_INFO {
            FileAttributes: (meta.file_attributes() & !FILE_ATTRIBUTE_NORMAL)
                | FILE_ATTRIBUTE_HIDDEN,
            ..Default::default()
        };
        // SAFETY: dir and the initialized FILE_BASIC_INFO live through the call.
        if unsafe {
            SetFileInformationByHandle(
                dir.as_raw_handle(),
                FileBasicInfo,
                std::ptr::from_ref(&info).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn verify(&self) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        {
            use velto_local::user_data::verify_private;
            verify_private(self.home_dir.as_ref().unwrap())?;
            verify_private(self.lock.as_ref().unwrap())?;
            if let Some(tree) = &self.tree {
                verify_private(tree)?;
            }
        }
        if identity(&directory(&self.home)?)? != identity(self.home_dir.as_ref().unwrap())?
            || identity(&regular(&self.home.join(OWNER))?)?
                != identity(self.lock.as_ref().unwrap())?
        {
            return Err(unsafe_path());
        }
        if let Some(tree) = &self.tree
            && identity(&directory(&self.home.join("files"))?)? != identity(tree)?
        {
            return Err(unsafe_path());
        }
        for entry in fs::read_dir(&self.home)? {
            let name = entry?.file_name();
            if name != OWNER && name != "files" {
                return Err(io::Error::other(
                    "Unexpected file beside the package workspace.",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn release(&mut self) {
        if self.verify().is_err() {
            return;
        }
        drop(self.tree.take());
        if fs::remove_dir(self.home.join("files")).is_ok()
            && fs::remove_file(self.home.join(OWNER)).is_ok()
        {
            drop(self.lock.take());
            drop(self.home_dir.take());
            let _ = fs::remove_dir(&self.home);
        }
    }
}

fn file_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileTypeExt;
        meta.file_type().is_symlink_file()
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

// Only membership in the verified manifest matters here. Do not deserialize
// source paths or grant access to originals on the strength of this file.
fn check_links(root: &Path, index: &Index, links: &[PathBuf]) -> io::Result<()> {
    #[derive(serde::Deserialize)]
    struct Manifest {
        version: u32,
        files: Vec<Entry>,
    }
    #[derive(serde::Deserialize)]
    struct Entry {
        path: String,
    }
    let name = Path::new(".velto-links.json");
    let mut bytes = Vec::new();
    const LIMIT: u64 = 8 * 1024 * 1024;
    regular(&root.join(name))?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    let hash: [u8; 32] = Sha256::digest(&bytes).into();
    if bytes.len() as u64 > LIMIT || index.get(name) != Some(&hash) {
        return Err(unsafe_path());
    }
    let manifest: Manifest = serde_json::from_slice(&bytes)?;
    if manifest.version != 1 || manifest.files.len() > 4096 {
        return Err(unsafe_path());
    }
    let names: BTreeSet<_> = manifest.files.into_iter().map(|file| file.path).collect();
    for link in links {
        let file = link
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(unsafe_path)?;
        if !names.contains(&format!("Media/{file}")) {
            return Err(io::Error::other(
                "Unlisted media link in the package workspace.",
            ));
        }
    }
    Ok(())
}

pub(super) struct Verified {
    links: Vec<PathBuf>,
    _directories: Vec<File>,
}

impl Verified {
    pub(super) fn remove_links(&self) -> io::Result<()> {
        for link in &self.links {
            if !file_link(&link.symlink_metadata()?) {
                return Err(unsafe_path());
            }
            fs::remove_file(link)?;
        }
        Ok(())
    }
}

/// Match the actual paths and bytes against the container's own index. Only
/// materialized media symlinks are transient. Never open their targets.
pub(super) fn verify_tree(root: &Path, index: &Index, mode: &str) -> io::Result<Verified> {
    let mut links = Vec::new();
    let mut directories = Vec::new();
    let mut seen = 0;
    let mut dirs = vec![PathBuf::new()];
    while let Some(relative) = dirs.pop() {
        let path = if relative.as_os_str().is_empty() {
            root.to_owned()
        } else {
            root.join(&relative)
        };
        let dir = directory(&path)?;
        for item in fs::read_dir(&path)? {
            let item = item?;
            let key = relative.join(item.file_name());
            let meta = item.path().symlink_metadata()?;
            if linked(&meta) {
                if mode == "symlink"
                    && relative == Path::new("Media")
                    && file_link(&meta)
                    && links.len() < 4096
                {
                    links.push(item.path());
                    continue;
                }
                return Err(unsafe_path());
            }
            if meta.is_dir() && (key == Path::new("Media") || key == Path::new(".velto-resources"))
            {
                dirs.push(key);
                continue;
            }
            if !meta.is_file()
                || !index.contains_key(&key)
                || digest(&regular(&item.path())?)? != index[&key]
            {
                return Err(io::Error::other(format!(
                    "Uncommitted or changed workspace entry '{}'.",
                    key.display()
                )));
            }
            seen += 1;
        }
        if identity(&dir)? != identity(&directory(&path)?)? {
            return Err(unsafe_path());
        }
        directories.push(dir);
    }
    if seen != index.len() {
        return Err(io::Error::other("The workspace is missing packaged files."));
    }
    if !links.is_empty() {
        check_links(root, index, &links)?;
    }
    Ok(Verified {
        links,
        _directories: directories,
    })
}
