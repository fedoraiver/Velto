//! Generated files are write-once members even when originals use links.
use super::*;
use crate::media::access::{Prepared, ReadMode};
use sha2::{Digest, Sha256};

pub(super) struct Pending {
    members: Index,
    project: [u8; 32],
    manifest: Option<[u8; 32]>,
}

impl Workspace {
    pub(crate) fn contains_freeze(&self, path: &str) -> bool {
        package::freeze_path(path) && self.contains_media(path)
    }

    pub(crate) fn freeze_paths(&self) -> impl Iterator<Item = &str> {
        self.baseline
            .keys()
            .filter_map(|path| path.to_str())
            .filter(|path| package::freeze_path(path))
    }

    #[cfg(test)]
    pub(crate) fn read_media_member(
        &self,
        path: &str,
        pin: Option<&str>,
    ) -> io::Result<(Vec<u8>, String)> {
        self.snapshot_media_member(path, pin, ReadMode::Whole)?
            .into_bytes()
    }

    pub(crate) fn snapshot_media_member(
        &self,
        path: &str,
        pin: Option<&str>,
        mode: ReadMode,
    ) -> io::Result<Prepared> {
        if !self.contains_media(path) {
            return Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "Unknown package media member.",
            ));
        }
        let hash = sha2::digest::Output::<Sha256>::from(self.baseline[Path::new(path)]);
        let expected = format!("{hash:x}");
        if pin.is_some_and(|pin| pin != expected) {
            return Err(io::Error::other("The package media fingerprint changed."));
        }
        self.lease().verify()?;
        let lease = self.media_lease(path)?;
        lease.verify()?;
        let root = self.member_root(path);
        let media = root.join("Media");
        let guard = storage::directory(&media)?;
        // This temporary reader never changes the session's startup grants.
        let data = Directories::new(vec![media.clone()])?.snapshot(
            &root.join(PROJECT),
            path,
            Some(&expected),
            mode,
        )?;
        storage::verify_directory(&media, &guard)?;
        lease.verify()?;
        self.lease().verify()?;
        Ok(data)
    }

    fn freeze_destination(&self, path: &str, bytes: u64) -> io::Result<fs::File> {
        if !package::freeze_path(path)
            || self.contains_media(path)
            || bytes == 0
            || bytes > crate::media::access::MAX_BYTES
        {
            return Err(io::Error::other(
                "Expected a new package freeze within 256 MiB.",
            ));
        }
        self.lease().verify()?;
        let guard = storage::directory(&self.root.join("Media"))?;
        match self.root.join(path).symlink_metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(guard),
            Err(e) => Err(e),
            Ok(_) => Err(io::Error::other(
                "The package freeze destination is occupied.",
            )),
        }
    }

    pub(crate) fn check_freeze(&self, path: &str, bytes: u64) -> Result<(), String> {
        let _guard = self
            .freeze_destination(path, bytes)
            .map_err(|e| e.to_string())?;
        if self.draft.is_some() {
            self.check_draft_freeze(path, bytes)?;
        } else {
            package::check_freeze(&self.root, &self.mode, path, bytes)
                .map_err(|e| e.to_string())?;
        }
        self.verify_original()
    }

    /// The caller stages and rolls back the text and pool. Publish a new
    /// member exclusively and remove only this exact file on failed commit.
    pub(crate) fn save_freeze(
        &mut self,
        path: &str,
        bytes: &[u8],
        project_text: &str,
        manifest_stamp: Option<[u8; 32]>,
    ) -> Result<(), String> {
        self.save_freezes(&[(path, bytes)], project_text, manifest_stamp)
    }

    /// One manifest, one text revision and one package replacement for every
    /// checked stem. Keep physical receipts until the last member is accepted.
    pub(crate) fn save_freezes(
        &mut self,
        members: &[(&str, &[u8])],
        project_text: &str,
        manifest_stamp: Option<[u8; 32]>,
    ) -> Result<(), String> {
        let mut pending = Pending {
            members: Index::new(),
            project: Sha256::digest(project_text.as_bytes()).into(),
            manifest: manifest_stamp,
        };
        let media = self.root.join("Media");
        let guard = storage::directory(&media).map_err(|e| e.to_string())?;
        let mut published = Vec::with_capacity(members.len());
        let publish = |published: &mut Vec<(PathBuf, Version)>| -> Result<(), String> {
            for &(path, bytes) in members {
                let target = self.root.join(path);
                let stage = || -> io::Result<Version> {
                    let _destination = self.freeze_destination(path, bytes.len() as u64)?;
                    let (temp, staged) = Staging::prepare(&target, bytes)?;
                    let receipt = Version::staged(&temp)?;
                    staged.verify(&target)?;
                    self.lease().verify()?;
                    storage::verify_directory(&media, &guard)?;
                    let file = temp.persist_noclobber(&target).map_err(|e| e.error)?;
                    Ok(receipt.after_publish(file))
                };
                let receipt = stage().map_err(|e| e.to_string())?;
                published.push((target, receipt));
                pending
                    .members
                    .insert(path.into(), Sha256::digest(bytes).into());
            }
            #[cfg(test)]
            if let Some(after) = AFTER_STEMS.take() {
                after(&media);
            }
            for (target, receipt) in published.iter() {
                receipt.verify(target)?;
            }
            if self.draft.is_some() {
                let mut accepted = self.baseline.clone();
                accepted.extend(pending.members.clone());
                let index = self.draft_index(&accepted)?;
                self.verify_freezes(&index, Some(pending))?;
                self.verify_original()?;
                self.baseline = accepted;
                Ok(())
            } else {
                self.write(true, Some(pending), None)
            }
        };
        if let Err(mut reason) = publish(&mut published) {
            // A foreign replacement of one member must not strand our others.
            for (target, receipt) in published.into_iter().rev() {
                let rollback = || -> Result<(), String> {
                    self.lease().verify().map_err(|e| e.to_string())?;
                    storage::verify_directory(&media, &guard).map_err(|e| e.to_string())?;
                    receipt.verify(&target)?;
                    fs::remove_file(&target).map_err(|e| e.to_string())
                };
                if let Err(error) = rollback() {
                    reason.push_str(&format!(
                        " Could not roll back '{}'. {error}",
                        target.display()
                    ));
                }
            }
            return Err(reason);
        }
        Ok(())
    }

    pub(super) fn verify_freezes(
        &self,
        written: &Index,
        pending: Option<Pending>,
    ) -> Result<(), String> {
        // A manual save must never adopt a replacement, a newly injected
        // file, or a missing historical copy as its new baseline.
        for (path, hash) in &self.baseline {
            if path.to_str().is_some_and(package::freeze_path) && written.get(path) != Some(hash) {
                return Err("A retained package freeze was changed or removed.".into());
            }
        }
        for path in written.keys() {
            if path.to_str().is_some_and(package::freeze_path)
                && !self.baseline.contains_key(path)
                && pending
                    .as_ref()
                    .is_none_or(|p| !p.members.contains_key(path))
            {
                return Err("Unexpected new package freeze.".into());
            }
        }
        if let Some(pending) = pending {
            let manifest = written
                .iter()
                .find(|(path, _)| {
                    path.starts_with(".velto-resources")
                        && path.extension().is_some_and(|s| s == "json")
                })
                .map(|(_, stamp)| *stamp);
            if pending
                .members
                .iter()
                .any(|(path, hash)| written.get(path) != Some(hash))
                || written.get(Path::new(PROJECT)) != Some(&pending.project)
                || manifest != pending.manifest
            {
                return Err("The freeze, project or resource manifest changed before save.".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
thread_local! {
    static AFTER_STEMS: std::cell::Cell<Option<fn(&Path)>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
impl Workspace {
    pub(crate) fn after_stems_published(hook: fn(&Path)) {
        AFTER_STEMS.set(Some(hook));
    }
}
