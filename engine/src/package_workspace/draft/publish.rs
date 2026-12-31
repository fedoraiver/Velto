//! Validate the candidate in a sparse checkout before touching the shared
//! tree. The only irreversible step is the final outer package replacement.
use super::*;

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn staged(directory: &Path, bytes: &[u8]) -> Result<NamedTempFile, String> {
    let mut temp = NamedTempFile::new_in(directory).map_err(error)?;
    temp.write_all(bytes).map_err(error)?;
    temp.as_file().sync_all().map_err(error)?;
    Ok(temp)
}

struct Change {
    path: PathBuf,
    previous: Option<Vec<u8>>,
    receipt: Version,
}

impl Change {
    fn install(
        workspace: &Workspace,
        base: &Index,
        key: &Path,
        bytes: &[u8],
    ) -> Result<Self, String> {
        let path = workspace.root.join(key);
        let directory = path.parent().unwrap();
        let guard = storage::directory(directory).map_err(error)?;
        let temp = staged(directory, bytes)?;
        let receipt = Version::staged(&temp).map_err(error)?;
        let name = temp.path().to_owned();
        let verify = || {
            workspace.lease().verify().map_err(error)?;
            storage::verify_directory(directory, &guard).map_err(error)?;
            receipt.verify(&name)
        };
        let (previous, published) = if let Some(hash) = base.get(key) {
            if key != Path::new(PROJECT) && key != Path::new(package::LINKS) && !manifest(key) {
                return Err("An immutable package member cannot be replaced.".into());
            }
            let old = Version::published(storage::regular(&path).map_err(error)?, *hash)
                .map_err(error)?;
            let data = read_member(&workspace.root, key, hash)?;
            let published = temp.as_file().try_clone().map_err(error)?;
            reload::replace(
                temp,
                &path,
                || {
                    verify()?;
                    old.verify(&path)
                },
                error,
            )?;
            (Some(data), published)
        } else {
            verify()?;
            let file = temp.persist_noclobber(&path).map_err(|e| error(e.error))?;
            (None, file)
        };
        // Windows can inherit the previous file's creation time. Only the
        // published handle can safely supply the post-rename timestamp.
        let receipt = Version::published(published, digest(bytes)).unwrap_or(receipt);
        Ok(Self {
            path,
            previous,
            receipt,
        })
    }

    fn rollback(self, workspace: &Workspace) -> Result<(), String> {
        workspace.lease().verify().map_err(error)?;
        let directory = self.path.parent().unwrap();
        let guard = storage::directory(directory).map_err(error)?;
        let verify = || {
            workspace.lease().verify().map_err(error)?;
            storage::verify_directory(directory, &guard).map_err(error)?;
            self.receipt.verify(&self.path)
        };
        if let Some(bytes) = self.previous {
            let temp = staged(directory, &bytes)?;
            let expected = Version::staged(&temp).map_err(error)?;
            let name = temp.path().to_owned();
            reload::replace(
                temp,
                &self.path,
                || {
                    expected.verify(&name)?;
                    verify()
                },
                error,
            )
        } else {
            verify()?;
            fs::remove_file(&self.path).map_err(error)
        }
    }
}

struct Retired {
    path: PathBuf,
    bytes: Vec<u8>,
    directory: fs::File,
}

impl Retired {
    fn remove(workspace: &Workspace, key: &Path, hash: &[u8; 32]) -> Result<Self, String> {
        let path = workspace.root.join(key);
        let parent = path.parent().unwrap();
        let directory = storage::directory(parent).map_err(error)?;
        let old =
            Version::published(storage::regular(&path).map_err(error)?, *hash).map_err(error)?;
        let bytes = read_member(&workspace.root, key, hash)?;
        workspace.lease().verify().map_err(error)?;
        storage::verify_directory(parent, &directory).map_err(error)?;
        old.verify(&path)?;
        fs::remove_file(&path).map_err(error)?;
        Ok(Self {
            path,
            bytes,
            directory,
        })
    }

    fn rollback(self, workspace: &Workspace) -> Result<(), String> {
        let parent = self.path.parent().unwrap();
        workspace.lease().verify().map_err(error)?;
        storage::verify_directory(parent, &self.directory).map_err(error)?;
        let temp = staged(parent, &self.bytes)?;
        let receipt = Version::staged(&temp).map_err(error)?;
        workspace.lease().verify().map_err(error)?;
        storage::verify_directory(parent, &self.directory).map_err(error)?;
        receipt.verify(temp.path())?;
        temp.persist_noclobber(&self.path)
            .map_err(|e| error(e.error))?;
        Ok(())
    }
}

impl Workspace {
    /// Direct member publication (including generated media) already has
    /// its final working text. Retire only a proven, redundant preimage.
    pub(in super::super) fn commit_inventory(
        &self,
        written: &Index,
        commit: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let physical = self.physical_inventory(written)?;
        let Some((key, hash)) = physical.iter().find(|(key, _)| !written.contains_key(*key)) else {
            return commit();
        };
        let _tree = self.check(&physical).map_err(error)?;
        let old = Retired::remove(self, key, hash)?;
        if let Err(reason) = commit() {
            old.rollback(self).map_err(|detail| {
                format!("{reason} Could not restore the original resource pool. {detail}")
            })?;
            return Err(reason);
        }
        Ok(())
    }

    /// Only a fresh fork may accept a saved, already authorized delta. Never
    /// derive a writable path or a media grant from project text alone.
    pub(crate) fn restore_draft(&mut self, source: &str, entries: &Entries) -> Result<(), String> {
        self.restore_indexed(source, entries).map(|_| ())
    }

    pub(super) fn restore_indexed(
        &mut self,
        source: &str,
        entries: &Entries,
    ) -> Result<Index, String> {
        let draft = self.draft.as_ref().ok_or("Expected a private draft.")?;
        if self.baseline != draft.base {
            return Err("Restore a draft into a fresh checkout.".into());
        }
        package::validate_draft(&self.mode, source, entries).map_err(error)?;
        let current = self.base_text()?;
        let old = crate::format::parse(&current)?;
        let (project, states) = crate::format::parse_document(source, &old.id)?;
        if old.id_persisted && (!project.id_persisted || old.id != project.id) {
            return Err("A draft cannot change the package project ID.".into());
        }
        let accepted = self.install(source, entries, |target| {
            if self.draft_index(target)? != *target {
                return Err("The draft entries do not match the project.".into());
            }
            crate::resource_pool::Pool::open(&self.project, &project, source, &states)
                .and_then(|pool| pool.verify_dependencies())
                .map_err(error)?;
            Ok(target.clone())
        })?;
        self.accept_pool(&accepted);
        for (path, hash) in &accepted {
            if path.starts_with("Media") {
                self.baseline.insert(path.clone(), *hash);
            }
        }
        Ok(accepted)
    }

    pub(super) fn base_text(&self) -> Result<String, String> {
        self.lease().verify().map_err(error)?;
        read_text(&self.root, &self.baseline)
    }

    fn publication_candidate(
        &self,
        expected: &str,
        source: &str,
        entries: &Entries,
    ) -> Result<(Self, Index), String> {
        if self.draft.is_some() || self.base_text()? != expected {
            return Err("The shared package source changed.".into());
        }
        let mut candidate = self.fork_draft(false)?;
        let target = candidate.restore_indexed(source, entries)?;
        Ok((candidate, target))
    }

    /// Build the same candidate as publication in a private checkout. Compare
    /// streamed bytes with the authorized delta, including borrowed media.
    pub(crate) fn preview_publication(
        &self,
        before: &str,
        after: &str,
        entries: &Entries,
        history: Option<&[u8]>,
    ) -> Result<(Vec<u8>, Vec<u8>), String> {
        let (candidate, target) = self.publication_candidate(before, after, entries)?;
        let (bytes, written) = package::preview(&candidate.root, &self.mode, history, &|name| {
            candidate.member_root(name).join(name)
        })
        .map_err(error)?;
        if written != target {
            return Err("The proposed package changed during preview.".into());
        }
        self.check(&self.baseline).map_err(error)?;
        Ok((self.original.verified_bytes(&self.package)?, bytes))
    }

    /// The session has authorized the actor and merged the text and pool.
    /// Recheck the shared preimage and the exact staged package on every retry.
    pub(crate) fn publish_draft(
        &mut self,
        expected: &str,
        source: &str,
        entries: &Entries,
        history: Option<&[u8]>,
        preview: &[u8],
    ) -> Result<(), String> {
        let (candidate, accepted) = self.publication_candidate(expected, source, entries)?;
        let base = self.baseline.clone();
        self.publish_checkout(
            &base,
            source,
            entries,
            history,
            (candidate, accepted),
            preview,
        )
    }

    pub(super) fn publish_checkout(
        &mut self,
        base: &Index,
        source: &str,
        entries: &Entries,
        history: Option<&[u8]>,
        (candidate, accepted): (Self, Index),
        preview: &[u8],
    ) -> Result<(), String> {
        let mut temp = NamedTempFile::new_in(self.package.parent().unwrap()).map_err(error)?;
        let written = package::encode(
            &candidate.root,
            temp.as_file_mut(),
            &self.mode,
            history,
            &|name| candidate.member_root(name).join(name),
        )
        .map_err(error)?;
        temp.as_file().sync_all().map_err(error)?;
        let name = temp.path().to_owned();
        let next = Version::staged(&temp).map_err(error)?;
        // The member index excludes saved history and the package envelope.
        // Bind both to the exact image used for the prepared Git version.
        if written != accepted || !next.matches_bytes(preview) {
            return Err("The package changed after the save preview.".into());
        }
        self.verify_original()?;
        let published = temp.as_file().try_clone().map_err(error)?;
        let origin = self.install_from(base, source, entries, |target| {
            if *target != written {
                return Err("The proposed package changed before publication.".into());
            }
            let origin = self.origin.updated(&self.root, target)?;
            reload::replace(
                temp,
                &self.package,
                || {
                    self.check(target).map_err(error)?;
                    next.verify(&name)?;
                    self.original.verify(&self.package)
                },
                error,
            )?;
            Ok(origin)
        })?;
        self.original = Arc::new(next.after_publish(published));
        self.origin = origin;
        self.baseline = written;
        Ok(())
    }

    /// Install immutable objects first, then metadata, then the text. The
    /// caller commits while the preimages and directory handles are live.
    pub(super) fn install<T>(
        &self,
        source: &str,
        entries: &Entries,
        commit: impl FnOnce(&Index) -> Result<T, String>,
    ) -> Result<T, String> {
        self.install_from(&self.baseline, source, entries, commit)
    }

    pub(super) fn install_from<T>(
        &self,
        base: &Index,
        source: &str,
        entries: &Entries,
        commit: impl FnOnce(&Index) -> Result<T, String>,
    ) -> Result<T, String> {
        let _tree = self.check(base).map_err(error)?;
        let handoff = self.handoff(base, source, entries)?;
        let mut changes = Vec::new();
        let mut retired = None;
        let mut target = base.clone();
        let resources = self.root.join(".velto-resources");
        let mut created = None;
        let result = (|| {
            if entries
                .keys()
                .any(|key| key.starts_with(".velto-resources"))
            {
                match fs::create_dir(&resources) {
                    Ok(()) => created = Some(storage::directory(&resources).map_err(error)?),
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
                    Err(e) => return Err(error(e)),
                }
            }
            let mut write = |key: &Path, bytes: &[u8]| -> Result<(), String> {
                let hash = digest(bytes);
                if target.get(key) != Some(&hash) {
                    changes.push(Change::install(self, base, key, bytes)?);
                    target.insert(key.to_owned(), hash);
                }
                Ok(())
            };
            for metadata in [false, true] {
                for (key, data) in entries {
                    if handoff.replacement.is_some() && manifest(key) {
                        continue;
                    }
                    if (manifest(key) || key == Path::new(package::LINKS)) == metadata {
                        write(key, data)?;
                    }
                }
            }
            if let Some((key, bytes)) = &handoff.replacement {
                write(key, bytes)?;
            }
            let with_bom;
            let project = Path::new(PROJECT);
            let text = if !self.project_id_persisted()
                && !source.starts_with('\u{feff}')
                && read_member(&self.root, project, &base[project])?.starts_with(b"\xef\xbb\xbf")
            {
                with_bom = format!("\u{feff}{source}");
                with_bom.as_bytes()
            } else {
                source.as_bytes()
            };
            write(project, text)?;
            if let Some(key) = &handoff.retire {
                self.check(&target).map_err(error)?;
                retired = Some(Retired::remove(self, key, &target[key])?);
                target.remove(key);
            }
            self.check(&target).map_err(error)?;
            commit(&target)
        })();
        let Err(mut reason) = result else {
            return result;
        };
        if let Some(old) = retired
            && let Err(detail) = old.rollback(self)
        {
            reason.push_str(&format!(
                " Could not restore the original resource pool. {detail}"
            ));
        }
        for change in changes.into_iter().rev() {
            if let Err(detail) = change.rollback(self) {
                reason.push_str(&format!(
                    " Could not roll back a workspace member. {detail}"
                ));
            }
        }
        if let Some(guard) = created
            && self.lease().verify().is_ok()
            && storage::verify_directory(&resources, &guard).is_ok()
        {
            drop(guard);
            let _ = fs::remove_dir(resources);
        }
        Err(reason)
    }
}
