//! A crash must not leave temporary files in the verified workspace inventory.
//! Keep the staging directory on the checkout volume, including for private drafts.
use super::*;

fn error(e: io::Error) -> String {
    e.to_string()
}

pub(crate) struct Staging {
    path: PathBuf,
    root: fs::File,
    directory: Option<fs::File>,
}

impl Staging {
    pub(super) fn new(workspace: &Workspace) -> Result<Self, String> {
        workspace.lease().verify().map_err(error)?;
        Self::beside(&workspace.root).map_err(error)
    }

    fn beside(root: &Path) -> io::Result<Self> {
        let home = root.parent().unwrap();
        let root = storage::directory(root)?;
        let path = storage::private_temp(home.parent().unwrap(), Some(".velto-stage-"))?.keep();
        let directory = storage::directory(&path)?;
        Ok(Self {
            path,
            root,
            directory: Some(directory),
        })
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            velto_local::user_data::verify_private(&self.root).map_err(error)?;
            velto_local::user_data::verify_private(self.directory.as_ref().unwrap())
                .map_err(error)?;
        }
        storage::verify_directory(&self.path, self.directory.as_ref().unwrap()).map_err(error)
    }

    #[cfg(unix)]
    pub(super) fn sync_preimage(&self) -> io::Result<()> {
        // The new file and its new directory both need reachable names.
        self.directory.as_ref().unwrap().sync_all()?;
        storage::directory(self.path.parent().unwrap())?.sync_all()
    }

    pub(super) fn write(
        &self,
        bytes: &[u8],
        hash: [u8; 32],
    ) -> Result<(NamedTempFile, Version), String> {
        self.verify()?;
        let mut file = NamedTempFile::new_in(&self.path).map_err(error)?;
        file.write_all(bytes).map_err(error)?;
        file.as_file().sync_all().map_err(error)?;
        let receipt =
            Version::published(file.as_file().try_clone().map_err(error)?, hash).map_err(error)?;
        Ok((file, receipt))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        // A failed rollback may have left the only copy of a working edit.
        // Never recursively remove the staging directory or a replacement.
        if self.verify().is_ok() {
            drop(self.directory.take());
            let _ = fs::remove_dir(&self.path);
        }
    }
}

/// The resource store also serves ordinary files. Only the engine's
/// package checkout layout has an owner and a separate staging volume root.
pub(crate) struct WriteGuard(Option<Checked>);

struct Checked {
    root: PathBuf,
    directory: fs::File,
    stage: Staging,
    receipt: Version,
    name: PathBuf,
}

impl WriteGuard {
    pub(crate) fn verify(&self, path: &Path) -> io::Result<()> {
        if let Some(checked) = &self.0 {
            checked.stage.verify().map_err(io::Error::other)?;
            storage::verify_directory(path.parent().unwrap(), &checked.directory)?;
            checked
                .receipt
                .verify(&checked.name)
                .map_err(io::Error::other)?;
            storage::verify_directory(&checked.root, &checked.stage.root)?;
        }
        Ok(())
    }
}

impl Staging {
    pub(crate) fn prepare(path: &Path, bytes: &[u8]) -> io::Result<(NamedTempFile, WriteGuard)> {
        use sha2::{Digest, Sha256};
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("Missing member directory."))?;
        let root = if parent.ends_with(".velto-resources") || parent.ends_with("Media") {
            parent.parent()
        } else {
            Some(parent)
        };
        let Some(root) = root.filter(|p| p.ends_with("files") && internal(p)) else {
            let mut file = NamedTempFile::new_in(parent)?;
            file.write_all(bytes)?;
            file.as_file().sync_all()?;
            return Ok((file, WriteGuard(None)));
        };
        let directory = storage::directory(parent)?;
        let stage = Self::beside(root)?;
        let hash = Sha256::digest(bytes).into();
        let (file, receipt) = stage.write(bytes, hash).map_err(io::Error::other)?;
        let guard = WriteGuard(Some(Checked {
            root: root.to_owned(),
            directory,
            stage,
            receipt,
            name: file.path().to_owned(),
        }));
        guard.verify(path)?;
        if parent != root {
            install::record(root, path, &file, &hash)?;
        }
        Ok((file, guard))
    }
}
