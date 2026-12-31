//! A crash must not leave temporary files in the verified workspace inventory.
//! Keep the staging directory on the checkout volume, including for private drafts.
use super::*;

pub(super) struct Staging {
    path: PathBuf,
    directory: Option<fs::File>,
}

impl Staging {
    pub(super) fn new(workspace: &Workspace) -> Result<Self, String> {
        workspace.lease().verify().map_err(error)?;
        let home = workspace.root.parent().unwrap();
        let mut builder = tempfile::Builder::new();
        builder
            .prefix(".velto-stage-")
            .suffix(".veltopack.workspace");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let path = builder
            .tempdir_in(home.parent().unwrap())
            .map_err(error)?
            .keep();
        let directory = storage::directory(&path).map_err(error)?;
        Ok(Self {
            path,
            directory: Some(directory),
        })
    }

    pub(super) fn verify(&self) -> Result<(), String> {
        storage::verify_directory(&self.path, self.directory.as_ref().unwrap()).map_err(error)
    }

    #[cfg(unix)]
    fn sync_preimage(&self) -> io::Result<()> {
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

pub(super) struct Preimage {
    path: PathBuf,
    directory: fs::File,
    file: Option<NamedTempFile>,
    receipt: Version,
}

impl Drop for Preimage {
    fn drop(&mut self) {
        // A successful publication may discard only its own unchanged copy.
        if let Some(file) = &mut self.file
            && self.receipt.verify(file.path()).is_err()
        {
            file.disable_cleanup(true);
        }
    }
}

impl Preimage {
    /// Reserve the complete rollback file before overwriting or retiring a
    /// member. A late write failure must not require another payload write.
    pub(super) fn reserve(
        workspace: &Workspace,
        stage: &Staging,
        key: &Path,
        hash: &[u8; 32],
    ) -> Result<(Self, Version), String> {
        let path = workspace.root.join(key);
        let directory = storage::directory(path.parent().unwrap()).map_err(error)?;
        let old =
            Version::published(storage::regular(&path).map_err(error)?, *hash).map_err(error)?;
        let bytes = read_member(&workspace.root, key, hash)?;
        let (file, receipt) = stage.write(&bytes, *hash)?;
        stage.verify()?;
        receipt.verify(file.path())?;
        #[cfg(unix)]
        stage.sync_preimage().map_err(error)?;
        Ok((
            Self {
                path,
                directory,
                file: Some(file),
                receipt,
            },
            old,
        ))
    }

    pub(super) fn retire(
        workspace: &Workspace,
        stage: &Staging,
        key: &Path,
        hash: &[u8; 32],
    ) -> Result<Self, String> {
        let (saved, old) = Self::reserve(workspace, stage, key, hash)?;
        workspace.lease().verify().map_err(error)?;
        storage::verify_directory(saved.path.parent().unwrap(), &saved.directory).map_err(error)?;
        old.verify(&saved.path)?;
        fs::remove_file(&saved.path).map_err(error)?;
        Ok(saved)
    }

    pub(super) fn restore(
        mut self,
        workspace: &Workspace,
        stage: &Staging,
        installed: Option<&Version>,
    ) -> Result<(), String> {
        let recovery = self.retain();
        let file = self.file.take().unwrap();
        let name = file.path().to_owned();
        let verify = || {
            workspace.lease().verify().map_err(error)?;
            storage::verify_directory(self.path.parent().unwrap(), &self.directory)
                .map_err(error)?;
            stage.verify()?;
            self.receipt.verify(&name)
        };
        let result = if let Some(version) = installed {
            reload::replace(
                file,
                &self.path,
                || {
                    verify()?;
                    version.verify(&self.path)
                },
                error,
            )
        } else {
            verify().and_then(|()| {
                file.persist_noclobber(&self.path)
                    .map(drop)
                    .map_err(|e| error(e.error))
            })
        };
        result.map_err(|reason| format!("{reason}{recovery}"))
    }

    pub(super) fn retain(&mut self) -> String {
        let file = self.file.as_mut().unwrap();
        file.disable_cleanup(true);
        format!(
            " Inspect the rollback file for '{}' at '{}'.",
            self.path.display(),
            file.path().display()
        )
    }
}
