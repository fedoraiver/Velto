//! Direct history uses the launch home. Managed sessions locate the same
//! Versions directory through the OS account, independently of the launcher.
use super::*;

impl Session {
    pub(super) fn version_directory(&self) -> Outcome<PathBuf> {
        #[cfg(test)]
        let home = Some(draft_store::local_root()?);
        #[cfg(not(test))]
        let home = if self.managed.is_none() {
            Some(
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .ok_or_else(|| invalid("Missing home directory for local project history."))?,
            )
        } else {
            None
        };
        velto_local::user_data::history_directory(home.as_deref()).map_err(io_error)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        os::unix::fs::{PermissionsExt, symlink},
        path::Path,
    };
    use velto_local::user_data::history_directory;

    #[test]
    fn direct_history_reuses_a_private_application_support_directory() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let root = history_directory(Some(&home)).unwrap();
        assert_eq!(
            root,
            home.join("Library/Application Support/Velto/Versions")
        );
        assert_eq!(root.metadata().unwrap().permissions().mode() & 0o077, 0);
        assert_eq!(history_directory(Some(&home)).unwrap(), root);
    }

    #[test]
    fn direct_history_rejects_redirects_and_writable_parents() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap();
        let library = home.join("Library");
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), &library).unwrap();
        assert!(history_directory(Some(&home)).is_err());
        assert!(!outside.path().join("Application Support").exists());
        std::fs::remove_file(&library).unwrap();
        std::fs::create_dir(&library).unwrap();
        std::fs::set_permissions(&library, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(history_directory(Some(&home)).is_err());
        assert!(!library.join("Application Support").exists());
        assert!(history_directory(Some(Path::new("relative"))).is_err());
    }
}
