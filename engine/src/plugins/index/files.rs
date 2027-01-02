//! Directory handles prevent a validated ancestor from being replaced between
//! the path check and the last path-based operation on a candidate.
use super::*;
use std::{
    fs, io,
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Component, Prefix},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_BASIC_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE,
    FileBasicInfo, FileIdInfo, GetFileInformationByHandleEx,
};

fn denied() -> io::Error {
    io::Error::other("Expected an unlinked local plug-in path")
}

pub(super) fn local(path: &Path) -> bool {
    let mut components = path.components();
    matches!(components.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
        && components.next() == Some(Component::RootDir)
        && components.all(|c| matches!(c, Component::Normal(name) if name.to_str().is_some_and(|s|
            !s.contains([':', '/', '\\']) && !s.ends_with([' ', '.']) && !s.chars().any(char::is_control)
        )))
}

#[derive(Default)]
pub(in super::super) struct Pins(Vec<(PathBuf, File)>);

impl Pins {
    pub(super) fn read(&mut self, path: &Path) -> io::Result<File> {
        self.parents(path)?;
        regular(path, FILE_SHARE_READ | FILE_SHARE_DELETE)
    }

    pub(in super::super) fn directory(&mut self, path: &Path) -> io::Result<()> {
        let pin = File::options()
            .access_mode(FILE_READ_ATTRIBUTES | FILE_TRAVERSE)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let meta = pin.metadata()?;
        if !meta.is_dir() || discovery::is_link(&meta) {
            return Err(denied());
        }
        self.0.push((path.to_owned(), pin));
        Ok(())
    }

    // Retain the shared prefix between adjacent entries in the depth-first
    // traversal. At most one branch of handles is live at a time.
    pub(in super::super) fn parents(&mut self, path: &Path) -> io::Result<()> {
        if !local(path) {
            return Err(denied());
        }
        while self
            .0
            .last()
            .is_some_and(|(p, _)| !path.starts_with(p) || path == p)
        {
            self.0.pop();
        }
        let missing: Vec<_> = path
            .ancestors()
            .skip(1)
            .take_while(|p| {
                p.file_name().is_some() && self.0.last().is_none_or(|(held, _)| held != *p)
            })
            .collect();
        for directory in missing.into_iter().rev() {
            self.directory(directory)?;
        }
        Ok(())
    }
}

pub(in super::super) fn parents(path: &Path) -> io::Result<Pins> {
    let mut pins = Pins::default();
    pins.parents(path)?;
    Ok(pins)
}

pub(in super::super) fn cache_directory(path: &Path) -> io::Result<Pins> {
    let mut pins = parents(path)?;
    match fs::create_dir(path) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => (),
    }
    pins.directory(path)?;
    Ok(pins)
}

pub(in super::super) fn read(path: &Path) -> io::Result<File> {
    Pins::default().read(path)
}

fn regular(path: &Path, share: u32) -> io::Result<File> {
    let file = File::options()
        .read(true)
        .share_mode(share)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || discovery::is_link(&meta) {
        return Err(denied());
    }
    crate::media::access::check_handle(&file, &path.canonicalize()?)?;
    Ok(file)
}

// Only configured roots need resolving. Descendants are obtained from
// read_dir on an already canonical, pinned directory.
pub(in super::super) fn root(path: &Path, pins: &mut Pins) -> io::Result<PathBuf> {
    pins.parents(path)?;
    let _file = if discovery::checked(path)?.is_dir() {
        pins.directory(path)?;
        None
    } else {
        Some(regular(path, FILE_SHARE_READ)?)
    };
    path.canonicalize()
}

pub(in super::super) struct Module {
    _pins: Pins,
    file: File,
    package: bool,
}

pub(in super::super) fn pin_module(path: &Path) -> io::Result<Module> {
    let mut pins = parents(path)?;
    let package = discovery::checked(path)?.is_dir();
    if package {
        pins.directory(path)?;
        let contents = path.join("Contents");
        pins.directory(&contents)?;
        pins.directory(&contents.join("x86_64-win"))?;
    }
    let binary = discovery::package_binary(path)?;
    let file = regular(&binary, FILE_SHARE_READ)?;
    Ok(Module {
        _pins: pins,
        file,
        package,
    })
}

// LastWriteTime and length alone miss same-sized replacements and tools that
// restore timestamps. If the volume cannot supply identity or change time,
// inspect again instead of guessing.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    volume: u64,
    id: [u8; 16],
    length: u64,
    written: i64,
    changed: i64,
    created: i64,
}

fn identity(file: &File) -> io::Result<Identity> {
    let mut id = FILE_ID_INFO::default();
    let mut basic = FILE_BASIC_INFO::default();
    // SAFETY: both output structures match the requested class and the handle is live.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&raw mut id).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        ) != 0
            && GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                (&raw mut basic).cast(),
                size_of::<FILE_BASIC_INFO>() as u32,
            ) != 0
    };
    if !ok
        || id.VolumeSerialNumber == 0
        || id.FileId.Identifier == [0; 16]
        || basic.ChangeTime <= 0
        || basic.LastWriteTime <= 0
        || basic.CreationTime <= 0
    {
        return Err(io::Error::other("No stable plug-in file identity"));
    }
    Ok(Identity {
        volume: id.VolumeSerialNumber,
        id: id.FileId.Identifier,
        length: file.metadata()?.len(),
        written: basic.LastWriteTime,
        changed: basic.ChangeTime,
        created: basic.CreationTime,
    })
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Stamp {
    binary: Identity,
    resources: Option<Identity>,
    legacy: Option<Identity>,
}

fn optional(path: &Path) -> io::Result<Option<Identity>> {
    match read(path) {
        Ok(file) => identity(&file).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl Module {
    // pin_module keeps the very same binary locked for the entire inspection.
    pub(super) fn stamp(&self, path: &Path) -> Option<Stamp> {
        let binary = identity(&self.file).ok()?;
        let (resources, legacy) = if self.package {
            let contents = path.join("Contents");
            (
                optional(&contents.join("Resources").join("moduleinfo.json")).ok()?,
                optional(&contents.join("moduleinfo.json")).ok()?,
            )
        } else {
            (None, None)
        };
        Some(Stamp {
            binary,
            resources,
            legacy,
        })
    }
}
