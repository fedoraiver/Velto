//! Local Git history for direct sessions. No project or settings field
//! selects the storage directory or enables private draft persistence.
use rustix::{
    fs::{Mode, OFlags, fstat, mkdirat, open, openat},
    io::Errno,
    process::geteuid,
};
use std::{
    io,
    path::{Path, PathBuf},
};

pub(super) fn directory(home: &Path) -> io::Result<PathBuf> {
    let denied = || io::Error::other("Cannot verify the local project history directory.");
    if !home.is_absolute() || home.parent().is_none() || home.canonicalize()? != home {
        return Err(denied());
    }
    let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDONLY;
    let mut dir = open(home, flags, Mode::empty())?;
    let mut path = home.to_owned();
    // Resolve each child relative to the verified parent. A concurrent
    // creator may win mkdir, but its directory must pass the same checks.
    let check = |dir: &_| -> io::Result<()> {
        let stat = fstat(dir)?;
        if stat.st_uid != geteuid().as_raw() || stat.st_mode & 0o022 != 0 {
            return Err(denied());
        }
        Ok(())
    };
    check(&dir)?;
    for name in ["Library", "Application Support", "Velto", "Versions"] {
        if let Err(e) = mkdirat(&dir, name, Mode::RWXU)
            && e != Errno::EXIST
        {
            return Err(e.into());
        }
        dir = openat(&dir, name, flags, Mode::empty())?;
        check(&dir)?;
        path.push(name);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn direct_history_reuses_a_private_application_support_directory() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let root = directory(&home).unwrap();
        assert_eq!(
            root,
            home.join("Library/Application Support/Velto/Versions")
        );
        assert_eq!(root.metadata().unwrap().permissions().mode() & 0o077, 0);
        assert_eq!(directory(&home).unwrap(), root);
    }

    #[test]
    fn direct_history_rejects_redirects_and_writable_parents() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let library = home.join("Library");
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), &library).unwrap();
        assert!(directory(&home).is_err());
        assert!(!outside.path().join("Application Support").exists());
        std::fs::remove_file(&library).unwrap();
        std::fs::create_dir(&library).unwrap();
        std::fs::set_permissions(&library, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(directory(&home).is_err());
        assert!(!library.join("Application Support").exists());
        assert!(directory(Path::new("relative")).is_err());
    }
}
