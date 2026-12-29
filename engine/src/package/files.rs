//! Package entries have at most one parent below an engine-owned directory.
//! Keep the destination directories open during extraction. No archive entry
//! can choose a directory, create a link, or overwrite an existing file.
use super::*;
use crate::plugin_state::resources::linked;

#[cfg(windows)]
use std::os::windows::fs::OpenOptionsExt;

fn unsafe_path() -> io::Error {
    invalid("Choose local files and directories without links or reparse points.")
}

pub(super) fn directory(path: &Path) -> io::Result<fs::File> {
    let path = std::path::absolute(path)?;
    for ancestor in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta = ancestor.symlink_metadata()?;
        if linked(&meta) || !meta.is_dir() {
            return Err(unsafe_path());
        }
    }
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(windows)]
    {
        // FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT.
        options.share_mode(3).custom_flags(0x0220_0000);
    }
    let dir = options.open(path)?;
    let meta = dir.metadata()?;
    if linked(&meta) || !meta.is_dir() {
        return Err(unsafe_path());
    }
    Ok(dir)
}

pub(super) fn open(path: &Path) -> io::Result<fs::File> {
    let absolute = std::path::absolute(path)?;
    let _parent = directory(absolute.parent().ok_or_else(unsafe_path)?)?;
    let before = path.symlink_metadata()?;
    if linked(&before) || !before.is_file() {
        return Err(unsafe_path());
    }
    let mut options = fs::File::options();
    options.read(true);
    #[cfg(windows)]
    options.share_mode(1).custom_flags(0x0020_0000);
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if linked(&meta) || !meta.is_file() {
        return Err(unsafe_path());
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // The file owns the live handle and info is writable for the call.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if info.nNumberOfLinks != 1 {
            return Err(unsafe_path());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 || meta.dev() != before.dev() || meta.ino() != before.ino() {
            return Err(unsafe_path());
        }
    }
    Ok(file)
}

pub(super) struct Extraction<'a> {
    root: &'a Path,
    _guard: fs::File,
    dirs: Vec<(PathBuf, fs::File)>,
    created: Vec<PathBuf>,
}

impl<'a> Extraction<'a> {
    pub(super) fn start(root: &'a Path) -> io::Result<Self> {
        let guard = directory(root)?;
        if fs::read_dir(root)?.next().is_some() {
            return Err(invalid("Expected an empty package workspace."));
        }
        let mut extraction = Self {
            root,
            _guard: guard,
            dirs: vec![],
            created: vec![],
        };
        extraction.mkdir("Media")?;
        Ok(extraction)
    }

    fn mkdir(&mut self, name: &str) -> io::Result<()> {
        let path = self.root.join(name);
        fs::create_dir(&path)?;
        let guard = directory(&path)?;
        self.dirs.push((path, guard));
        Ok(())
    }

    pub(super) fn create(&mut self, name: &str) -> io::Result<fs::File> {
        if name.starts_with(".velto-resources/") && self.dirs.len() == 1 {
            self.mkdir(RESOURCES)?;
        }
        let path = self.root.join(name);
        let file = fs::File::create_new(&path)?;
        self.created.push(path);
        Ok(file)
    }

    pub(super) fn finish(mut self) {
        self.created.clear();
        self.dirs.clear();
    }
}

impl Drop for Extraction<'_> {
    fn drop(&mut self) {
        // On failure remove only our own entries, never a tree supplied by
        // another process or an external target listed in a link description.
        for file in &self.created {
            let _ = fs::remove_file(file);
        }
        for (path, guard) in self.dirs.drain(..) {
            drop(guard);
            let _ = fs::remove_dir(path);
        }
    }
}
