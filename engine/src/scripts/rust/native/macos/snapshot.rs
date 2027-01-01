use rustix::{
    fs::{AtFlags, Mode, OFlags, fstat, mkdirat, openat, statat, unlinkat},
    process::geteuid,
};
use std::{
    fs::{File, Metadata, Permissions},
    io::{self, Write},
    mem::MaybeUninit,
    os::{
        fd::AsRawFd,
        unix::fs::{FileExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    },
    path::PathBuf,
};

fn changed() -> io::Error {
    io::Error::other("Native extension snapshot changed.")
}

fn same_entry(parent: &File, name: &str, pin: &File) -> io::Result<bool> {
    let named = statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
    let held = fstat(pin)?;
    Ok(named.st_dev == held.st_dev && named.st_ino == held.st_ino)
}

fn check_root(root: &File) -> io::Result<()> {
    let info = root.metadata()?;
    let private = info.uid() == geteuid().as_raw() && info.mode() & 0o022 == 0;
    let sticky = info.uid() == 0 && info.mode() & 0o1000 != 0;
    let mut volume = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: The root descriptor is live and fstatfs writes one statfs record.
    if unsafe { libc::fstatfs(root.as_raw_fd(), volume.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: The successful call populated the volume flags.
    let flags = unsafe { volume.assume_init() }.f_flags as i32;
    if !(private || sticky)
        || flags & libc::MNT_LOCAL == 0
        || flags & (libc::MNT_IGNORE_OWNERSHIP | libc::MNT_NOEXEC) != 0
    {
        return Err(io::Error::other(
            "Expected local temporary storage with owner protection.",
        ));
    }
    Ok(())
}

struct Directory {
    root: File,
    name: String,
    pin: File,
}

impl Directory {
    fn create() -> io::Result<(Self, PathBuf)> {
        let root_path = std::env::temp_dir().canonicalize()?;
        let root = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY)
            .open(&root_path)?;
        check_root(&root)?;
        let name = format!("velto-rust-{:032x}", rand::random::<u128>());
        let path = root_path.join(&name);
        mkdirat(&root, name.as_str(), Mode::RWXU)?;
        let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDONLY;
        let pin = match openat(&root, name.as_str(), flags, Mode::empty()) {
            Ok(fd) => File::from(fd),
            Err(e) => {
                let _ = unlinkat(&root, name.as_str(), AtFlags::REMOVEDIR);
                return Err(e.into());
            }
        };
        let directory = Self { root, name, pin };
        let meta = directory.pin.metadata()?;
        if meta.uid() != geteuid().as_raw() || meta.mode() & 0o777 != 0o700 {
            return Err(changed());
        }
        crate::package_workspace::verify_directory(&path, &directory.pin)?;
        Ok((directory, path))
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        // Remove only our own empty directory. Never recurse into new entries.
        if same_entry(&self.root, &self.name, &self.pin).unwrap_or(false) {
            let _ = unlinkat(&self.root, self.name.as_str(), AtFlags::REMOVEDIR);
        }
    }
}

pub(in crate::scripts::rust::native) struct Snapshot<'a> {
    pub(super) path: PathBuf,
    directory: Directory,
    name: String,
    file: File,
    image: &'a [u8],
}

impl<'a> Snapshot<'a> {
    pub(in crate::scripts::rust::native) fn stage(image: &'a [u8]) -> io::Result<Self> {
        let (directory, parent) = Directory::create()?;
        let name = format!("{:032x}.dylib", rand::random::<u128>());
        let flags = OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let file = File::from(openat(
            &directory.pin,
            name.as_str(),
            flags | OFlags::CREATE | OFlags::EXCL | OFlags::WRONLY,
            Mode::RUSR | Mode::WUSR,
        )?);
        let mut snapshot = Self {
            path: parent.join(&name),
            directory,
            name,
            file,
            image,
        };
        snapshot.file.write_all(image)?;
        snapshot
            .file
            .set_permissions(Permissions::from_mode(0o500))?;
        let dir = &snapshot.directory.pin;
        dir.set_permissions(Permissions::from_mode(0o500))?;
        let reader = File::from(openat(
            dir,
            snapshot.name.as_str(),
            flags | OFlags::RDONLY | OFlags::NONBLOCK,
            Mode::empty(),
        )?);
        // Match the original writer before closing it. Unix open descriptors
        // alone do not prevent replacement of the name passed to dlopen.
        let created = snapshot.file.metadata()?;
        let reopened = reader.metadata()?;
        if created.dev() != reopened.dev() || created.ino() != reopened.ino() {
            return Err(changed());
        }
        snapshot.file = reader;
        Ok(snapshot)
    }

    pub(super) fn identity(&self) -> io::Result<Metadata> {
        let dir = &self.directory;
        crate::package_workspace::verify_directory(self.path.parent().unwrap(), &dir.pin)?;
        crate::media::access::check_published(&self.file, &self.path)?;
        let parent = dir.pin.metadata()?;
        let file = self.file.metadata()?;
        if !same_entry(&dir.root, &dir.name, &dir.pin)?
            || parent.uid() != geteuid().as_raw()
            || parent.mode() & 0o777 != 0o500
            || file.uid() != parent.uid()
            || file.mode() & 0o777 != 0o500
            || file.dev() != parent.dev()
            || file.len() != self.image.len() as u64
        {
            return Err(changed());
        }
        Ok(file)
    }

    pub(super) fn verify(
        &self,
        check: impl Fn() -> Result<(), String>,
    ) -> Result<Metadata, String> {
        self.identity().map_err(|e| e.to_string())?;
        let mut buffer = [0u8; 16384];
        let mut offset = 0;
        for chunk in self.image.chunks(buffer.len()) {
            check()?;
            let bytes = &mut buffer[..chunk.len()];
            self.file
                .read_exact_at(bytes, offset)
                .map_err(|e| e.to_string())?;
            if bytes != chunk {
                return Err("Native extension bytes changed.".into());
            }
            offset += chunk.len() as u64;
        }
        self.identity().map_err(|e| e.to_string())
    }
}

impl Drop for Snapshot<'_> {
    fn drop(&mut self) {
        let dir = &self.directory.pin;
        if same_entry(dir, &self.name, &self.file).unwrap_or(false)
            && dir.set_permissions(Permissions::from_mode(0o700)).is_ok()
        {
            let _ = unlinkat(dir, self.name.as_str(), AtFlags::empty());
        }
    }
}
