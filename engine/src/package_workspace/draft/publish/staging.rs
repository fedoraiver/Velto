//! Reserve rollback bytes before changing the shared tree.
use super::*;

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
