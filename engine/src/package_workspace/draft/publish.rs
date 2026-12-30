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
    fn install(workspace: &Workspace, key: &Path, bytes: &[u8]) -> Result<Self, String> {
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
        let previous = if let Some(hash) = workspace.baseline.get(key) {
            if key != Path::new(PROJECT) && key != Path::new(package::LINKS) && !manifest(key) {
                return Err("An immutable package member cannot be replaced.".into());
            }
            let old = Version::published(storage::regular(&path).map_err(error)?, *hash)
                .map_err(error)?;
            let data = read_member(&workspace.root, key, hash)?;
            reload::replace(
                temp,
                &path,
                || {
                    verify()?;
                    old.verify(&path)
                },
                error,
            )?;
            Some(data)
        } else {
            verify()?;
            let file = temp.persist_noclobber(&path).map_err(|e| error(e.error))?;
            // Windows can inherit a recently deleted file's creation time.
            // Keep the original staged receipt if the handle became unsafe
            // so rollback still requires a matching identity and digest.
            let receipt = Version::published(file, digest(bytes)).unwrap_or(receipt);
            return Ok(Self {
                path,
                previous: None,
                receipt,
            });
        };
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

impl Workspace {
    /// Only a fresh fork may accept a saved, already authorized delta. Never
    /// derive a writable path or a media grant from project text alone.
    pub(crate) fn restore_draft(&mut self, source: &str, entries: &Entries) -> Result<(), String> {
        self.restore_indexed(source, entries).map(|_| ())
    }

    fn restore_indexed(&mut self, source: &str, entries: &Entries) -> Result<Index, String> {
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
    ) -> Result<(), String> {
        let (candidate, accepted) = self.publication_candidate(expected, source, entries)?;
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
        self.verify_original()?;
        self.install(source, entries, |target| {
            if *target != written || written != accepted {
                return Err("The proposed package changed before publication.".into());
            }
            reload::replace(
                temp,
                &self.package,
                || {
                    self.check(target).map_err(error)?;
                    next.verify(&name)?;
                    self.original.verify(&self.package)
                },
                error,
            )
        })?;
        self.original = Arc::new(next);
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
        let _tree = self.check(&self.baseline).map_err(error)?;
        let mut changes = Vec::new();
        let mut target = self.baseline.clone();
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
                    changes.push(Change::install(self, key, bytes)?);
                    target.insert(key.to_owned(), hash);
                }
                Ok(())
            };
            for metadata in [false, true] {
                for (key, data) in entries {
                    if (manifest(key) || key == Path::new(package::LINKS)) == metadata {
                        write(key, data)?;
                    }
                }
            }
            write(Path::new(PROJECT), source.as_bytes())?;
            self.check(&target).map_err(error)?;
            commit(&target)
        })();
        let Err(mut reason) = result else {
            return result;
        };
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
