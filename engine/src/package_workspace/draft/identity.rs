//! The physical tree can contain both sides of a pending header edit.
//! Only the manifest selected by the working text enters a draft or package.
use super::*;
use crate::{format, resource_pool::Pool};

#[derive(Clone)]
pub(in super::super) struct Origin {
    pub(super) id: Option<String>,
    persisted: bool,
    pub(super) pool: Option<Arc<Vec<u8>>>,
    pub(super) canonical_pool: Option<(PathBuf, [u8; 32])>,
}

impl Origin {
    pub(in super::super) fn read(root: &Path, index: &Index) -> Result<Self, String> {
        let project = format::parse(&read_text(root, index)?)?;
        let id = project.id_persisted.then_some(project.id);
        let key = PackagePool::path(id.as_deref());
        let pool = index
            .get(&key)
            .map(|hash| read_member(root, &key, hash).map(Arc::new))
            .transpose()?;
        let canonical_pool = pool
            .as_ref()
            .map(|bytes| {
                let bytes = PackagePool::read(id.as_deref(), bytes)?.encode(None)?;
                Ok((PackagePool::path(None), Sha256::digest(bytes).into()))
            })
            .transpose()
            .map_err(error)?;
        Ok(Self {
            id,
            persisted: project.id_persisted,
            pool,
            canonical_pool,
        })
    }

    pub(in super::super) fn updated(&self, root: &Path, index: &Index) -> Result<Self, String> {
        let mut next = Self::read(root, index)?;
        if next.persisted {
            self.check_id(next.id.as_deref().unwrap())?;
        } else if self.persisted {
            return Err("The package lost its project ID.".into());
        } else {
            next.id.clone_from(&self.id);
        }
        Ok(next)
    }

    fn check_id(&self, id: &str) -> Result<(), String> {
        if self.id.as_deref() != Some(id) {
            return Err("The project ID does not match the open package.".into());
        }
        Ok(())
    }

    fn check_history(&self, current: &PackagePool) -> Result<(), String> {
        if let Some(bytes) = &self.pool
            && !current.retains(&PackagePool::read(None, bytes).map_err(error)?)
        {
            return Err("The resource handoff would lose retained history.".into());
        }
        Ok(())
    }
}

pub(super) struct Handoff {
    pub(super) retire: Option<PathBuf>,
    pub(super) replacement: Option<(PathBuf, Vec<u8>)>,
}

impl Workspace {
    pub(crate) fn bind_project_id(&mut self, id: &str) {
        self.origin.id.get_or_insert_with(|| id.to_owned());
    }

    pub(crate) fn project_id_persisted(&self) -> bool {
        self.origin.persisted
    }

    pub(crate) fn verify_resource_owners(&self) -> Result<(), String> {
        self.working_inventory(&self.baseline).map(drop)
    }

    // Only a completed install can change which physical manifest must be
    // present. The fork's comparison base remains unchanged for later merges.
    pub(super) fn accept_pool(&mut self, installed: &Index) {
        if let Some((key, hash)) = installed.iter().find(|(key, _)| manifest(key)) {
            self.baseline.retain(|path, _| !manifest(path));
            self.baseline.insert(key.clone(), *hash);
        }
    }

    /// Prove that an extra file is the other side of this exact header edit.
    /// Keep it in the physical inventory until an authorized commit retires it.
    pub(in super::super) fn physical_inventory(&self, index: &Index) -> Result<Index, String> {
        let mut physical = index.clone();
        let text = read_text(&self.root, index)?;
        let id = self.origin.id.as_deref();
        let (project, states) = format::parse_document(&text, id.unwrap_or("unbound"))?;
        if project.id_persisted {
            self.origin.check_id(&project.id)?;
        }
        if self.origin.persisted {
            if !project.id_persisted {
                return Err("A draft cannot remove the saved project ID.".into());
            }
            return Ok(physical);
        }
        let Some(id) = id else {
            return Ok(physical);
        };
        if self.baseline.iter().any(|(key, hash)| {
            (key.starts_with("Media") || key.extension().is_some_and(|ext| ext == "blob"))
                && index.get(key) != Some(hash)
        }) {
            return Err("A retained resource member changed during the identity handoff.".into());
        }
        let active = project.id_persisted.then_some(id);
        let other = (!project.id_persisted).then_some(id);
        let key = PackagePool::path(active);
        let alternate = PackagePool::path(other);
        let Some(hash) = index.get(&key) else {
            if self.origin.pool.is_some() {
                return Err("The retained resource pool is missing.".into());
            }
            return Ok(physical);
        };
        let bytes = read_member(&self.root, &key, hash)?;
        let current = PackagePool::read(active, &bytes).map_err(error)?;
        self.origin.check_history(&current)?;
        let directory = self.root.join(".velto-resources");
        let guard = storage::directory(&directory).map_err(error)?;
        let path = self.root.join(&alternate);
        match storage::regular(&path) {
            Ok(file) => {
                if file.metadata().map_err(error)?.len() > 64 * 1024 * 1024 {
                    return Err("Oversized alternate resource pool.".into());
                }
                let mut data = Vec::new();
                file.take(64 * 1024 * 1024 + 1)
                    .read_to_end(&mut data)
                    .map_err(error)?;
                if !current.matches(&PackagePool::read(other, &data).map_err(error)?) {
                    return Err("Conflicting package resource histories.".into());
                }
                physical.insert(alternate, Sha256::digest(data).into());
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(error(e)),
        }
        storage::verify_directory(&directory, &guard).map_err(error)?;
        Pool::open(self.project(), &project, &text, &states)
            .and_then(|pool| pool.verify_dependencies())
            .map_err(error)?;
        Ok(physical)
    }

    /// Validate the old and proposed owners before installing any members.
    /// A header-only save has no delta, but still needs the complete old pool.
    pub(super) fn handoff(
        &self,
        physical: &Index,
        source: &str,
        entries: &Entries,
    ) -> Result<Handoff, String> {
        let mut plan = Handoff {
            retire: None,
            replacement: None,
        };
        let project = format::parse(source)?;
        if !project.id_persisted {
            if self.origin.persisted {
                return Err("A draft cannot remove the saved project ID.".into());
            }
            return Ok(plan);
        }
        self.origin.check_id(&project.id)?;
        if self.origin.persisted {
            return Ok(plan);
        }
        let id = Some(project.id.as_str());
        let old = PackagePool::path(None);
        let new = PackagePool::path(id);
        let incoming = entries.iter().find(|(path, _)| manifest(path));
        let bytes;
        let (key, data) = if let Some((key, data)) = incoming {
            (key, data)
        } else if let Some(key) = [&new, &old]
            .into_iter()
            .find(|key| physical.contains_key(*key))
        {
            bytes = read_member(&self.root, key, &physical[key])?;
            (key, &bytes)
        } else if self.origin.pool.is_some() {
            return Err("Missing resource pool before the identity handoff.".into());
        } else {
            return Ok(plan);
        };
        if *key != old && *key != new {
            return Err("Unexpected resource pool owner.".into());
        }
        let pool = PackagePool::read(if *key == old { None } else { id }, data).map_err(error)?;
        self.origin.check_history(&pool)?;
        if *key == old {
            plan.replacement = Some((new, pool.encode(id).map_err(error)?));
        }
        if physical.contains_key(&old) {
            plan.retire = Some(old);
        }
        Ok(plan)
    }

    fn identity_inputs(
        &self,
        before: &str,
        after: &str,
        project_id: &str,
    ) -> Result<(Index, Index), String> {
        self.origin.check_id(project_id)?;
        let project = format::parse_with_id(before, project_id)?;
        if project.id != project_id
            || crate::identity::persist(&project, before.to_owned()).source != after
        {
            return Err("Expected only the current project ID to be persisted.".into());
        }
        let (index, physical) = self.working_inventory(&self.baseline)?;
        if read_text(&self.root, &index)? != before {
            return Err("The working project changed before the identity handoff.".into());
        }
        Ok((index, physical))
    }

    pub(crate) fn pin_draft_identity(
        &mut self,
        before: &str,
        after: &str,
        project_id: &str,
    ) -> Result<(), String> {
        if self.draft.is_none() {
            return Err("Expected a private draft.".into());
        }
        let (_, physical) = self.identity_inputs(before, after, project_id)?;
        let installed = self.install_from(&physical, after, &Entries::new(), |target| {
            if self.draft_index(target)? != *target {
                return Err("The pinned draft inventory changed.".into());
            }
            Ok(target.clone())
        })?;
        self.accept_pool(&installed);
        Ok(())
    }

    pub(crate) fn preview_identity(
        &self,
        before: &str,
        after: &str,
        project_id: &str,
    ) -> Result<(Vec<u8>, Vec<u8>), String> {
        self.check_writer()?;
        let (index, physical) = self.identity_inputs(before, after, project_id)?;
        if self.origin.persisted {
            return self.preview_save(before);
        }
        let mut candidate = self.fork_indexed(false, &index, &physical)?;
        let target = candidate.restore_indexed(after, &Entries::new())?;
        let (bytes, written) = package::preview(&candidate.root, &self.mode, None, &|name| {
            candidate.member_root(name).join(name)
        })
        .map_err(error)?;
        if written != target {
            return Err("The proposed package changed during preview.".into());
        }
        self.verify_freezes(&written, None)?;
        self.check(&physical).map_err(error)?;
        Ok((self.original.verified_bytes(&self.package)?, bytes))
    }

    pub(crate) fn save_identity_previewed(
        &mut self,
        before: &str,
        after: &str,
        project_id: &str,
        expected: &[u8],
    ) -> Result<(), String> {
        self.check_writer()?;
        let (index, physical) = self.identity_inputs(before, after, project_id)?;
        if self.origin.persisted {
            return self.save_previewed(expected);
        }
        self.verify_original()?;
        let mut candidate = self.fork_indexed(false, &index, &physical)?;
        let target = candidate.restore_indexed(after, &Entries::new())?;
        self.verify_freezes(&target, None)?;
        let mut temp = NamedTempFile::new_in(self.package.parent().unwrap()).map_err(error)?;
        let written = package::encode(
            &candidate.root,
            temp.as_file_mut(),
            &self.mode,
            None,
            &|name| candidate.member_root(name).join(name),
        )
        .map_err(error)?;
        if written != target {
            return Err("The package changed after the save preview.".into());
        }
        self.publish_staged(
            &physical,
            after,
            &Entries::new(),
            &written,
            temp,
            Sha256::digest(expected).into(),
        )
    }
}
