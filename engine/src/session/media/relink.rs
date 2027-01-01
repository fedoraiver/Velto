//! One explicit search per session. A successful poll returns opaque candidate
//! numbers. Apply never takes file names, hashes or grants from that reply.
use crate::{
    edit,
    media::access::relink::{Candidate, Progress, Report, Wanted},
    package::{self, links::Manifest},
    session::{Outcome, Session, collect::links, invalid, io_error},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Weak, atomic::Ordering},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[path = "relink/publication.rs"]
mod publication;
#[cfg(test)]
#[path = "relink/tests.rs"]
mod tests;

const MAX_REFERENCES: usize = 128;
const LIFETIME: Duration = Duration::from_secs(120);

fn stale() -> (&'static str, String) {
    (
        "conflict",
        "Media or search inputs changed. Preview the missing references again.".into(),
    )
}

fn denied() -> (&'static str, String) {
    (
        "denied",
        "Choose an authorized local media directory without links or traversal.".into(),
    )
}

#[derive(PartialEq)]
struct Row {
    id: String,
    path: String,
    wanted: Wanted,
    blocked: Option<&'static str>,
    link_present: Option<bool>,
    uses: usize,
}

impl Row {
    fn accepts(&self, file: &Candidate) -> bool {
        self.blocked.is_none() && self.wanted.accepts(file)
    }
}

#[derive(PartialEq)]
struct Inputs {
    project: PathBuf,
    revision: u64,
    bom: bool,
    resources: Option<[u8; 32]>,
    links: Option<Manifest>,
    descriptor: Option<Vec<u8>>,
    rows: Vec<Row>,
}

struct Preview {
    id: String,
    owner: u64,
    epoch: u64,
    actor: String,
    expires: Instant,
    directory: PathBuf,
    inputs: Inputs,
    progress: Arc<Progress>,
    worker: Option<JoinHandle<io::Result<Report>>>,
    report: Option<Report>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.progress.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(in crate::session) struct RelinkState {
    preview: Option<Preview>,
    worker: Weak<Progress>,
    history: BTreeMap<u64, publication::Repair>,
    pub(in crate::session) link_error: Option<String>,
}

impl RelinkState {
    pub(in crate::session) fn disconnect(&mut self, connection: u64) {
        if self.preview.as_ref().is_some_and(|p| p.owner == connection) {
            self.invalidate();
        }
    }

    pub(in crate::session) fn invalidate(&mut self) {
        self.preview = None;
    }
}

impl Preview {
    fn check(&self, session: &Session) -> Outcome<()> {
        session.check(self.inputs.revision)?;
        if Some(self.owner) != session.connection
            || self.actor != session.actor_id
            || self.inputs.project != session.path
            || session.relink_epoch() != Some(self.epoch)
            || self.progress.cancel.load(Ordering::Relaxed)
            || Instant::now() >= self.expires
        {
            return Err(stale());
        }
        Ok(())
    }

    fn reply(&self) -> Value {
        let mut result = json!({
            "revision":self.inputs.revision, "preview_id":self.id,
            "visited":self.progress.visited.load(Ordering::Relaxed),
            "verified":self.progress.verified.load(Ordering::Relaxed),
            "state":"searching",
        });
        let Some(report) = &self.report else {
            return result;
        };
        let mut candidates = BTreeMap::new();
        let mut items = Vec::new();
        for row in &self.inputs.rows {
            let mut matches = Vec::new();
            for (i, file) in report.files.iter().enumerate() {
                if row.accepts(file) {
                    let number = (i + 1) as u32;
                    matches.push(number);
                    candidates.entry(number).or_insert_with(|| {
                        json!({"path":file.path,"bytes":file.bytes,"fingerprint":file.fingerprint})
                    });
                }
            }
            let state = row.blocked.unwrap_or(match matches.len() {
                0 if report.conflicts.contains(&row.wanted.name) => "content_conflict",
                0 => "unmatched",
                1 if row.wanted.fingerprint.is_some() => "verified",
                1 => "name_only",
                _ => "ambiguous",
            });
            items.push(json!({
                "id":row.id, "path":row.path, "uses":row.uses, "state":state,
                "candidates":matches, "linked":row.link_present.is_some(),
            }));
        }
        result["state"] = json!("ready");
        result["limited"] = json!(report.limited);
        result["skipped"] = json!(report.skipped);
        result["items"] = json!(items);
        result["candidates"] = json!(candidates);
        result
    }
}

impl Session {
    fn relink_epoch(&self) -> Option<u64> {
        let connection = self.connection?;
        if self.managed.is_some()
            && (self.desktop_connection != Some(connection)
                || !self.desktop_media_access(connection)
                || !self.shares_workspace(connection))
        {
            return None;
        }
        self.draft_epoch()
    }

    pub(in crate::session) fn relink_preview_id(&self) -> Option<&str> {
        let preview = self.media_relink.preview.as_ref()?;
        preview.check(self).ok()?;
        Some(&preview.id)
    }

    fn relink_inputs(&mut self, revision: u64) -> Outcome<Inputs> {
        self.check(revision)?;
        if let Some(error) = &self.doc.error {
            return Err(invalid(error));
        }
        let bom = self.collection_source()?;
        if let Some(workspace) = &self.workspace {
            if workspace.project() != self.path {
                return Err(stale());
            }
            workspace.verify_original().map_err(|_| stale())?;
            workspace.verify_resource_owners().map_err(|_| stale())?;
        }
        if self.project()?.media.len() > package::MAX_MEDIA {
            return Err(invalid("Check at most 4096 project media references."));
        }
        let states = self.check_media_references(None)?;
        let pool = self.resource_pool()?;
        pool.verify_dependencies().map_err(io_error)?;
        let links = Manifest::load(self, &pool).map_err(io_error)?;
        let descriptor = links
            .as_ref()
            .map(|_| publication::descriptor(&self.path.with_file_name(package::LINKS)))
            .transpose()?;
        if let Some(bytes) = &descriptor
            && serde_json::from_slice::<Manifest>(bytes).ok().as_ref() != links.as_ref()
        {
            return Err(stale());
        }
        let project = self.project()?;
        let mut pins = BTreeMap::new();
        let mut blocked = BTreeSet::new();
        let mut uses = BTreeMap::new();
        for region in project
            .tracks
            .iter()
            .flat_map(|t| t.all_clips())
            .filter_map(|clip| clip.media.as_ref())
        {
            *uses.entry(&region.source).or_insert(0usize) += 1;
            if region.edits.ara.is_some() {
                blocked.insert(&region.source);
            }
        }
        for item in &project.media {
            if let Some(loaded) = self.media.loaded(&item.id)
                && loaded.matches(item)
                && pins
                    .insert(&item.path, &loaded.fingerprint)
                    .is_some_and(|pin| pin != &loaded.fingerprint)
            {
                return Err(stale());
            }
        }
        let protected_links: BTreeSet<_> = project
            .media
            .iter()
            .filter(|item| blocked.contains(&item.id))
            .map(|item| &item.path)
            .collect();
        let mut rows = Vec::new();
        let mut groups = BTreeSet::new();
        for (source, status) in project.media.iter().zip(&states) {
            if status["state"] != "missing" {
                continue;
            }
            let path = &source.path;
            let mut pin = pins.get(path).map(|s| s.to_string());
            let mut reason = blocked.contains(&source.id).then_some("ara_bound");
            let link = links.as_ref().and_then(|index| index.get(path));
            // All IDs of one link must fit into the same selection and undo step.
            groups.insert(if link.is_some() {
                (true, path)
            } else {
                (false, &source.id)
            });
            if groups.len() > MAX_REFERENCES {
                return Err(invalid(
                    "Locate at most 128 missing files or individual loose references at once.",
                ));
            }
            let mut original_only = None;
            let mut link_present = None;
            if let Some(file) = link {
                if protected_links.contains(path) {
                    reason = Some("ara_bound");
                }
                if pin.as_ref().is_some_and(|p| p != &file.fingerprint) {
                    return Err(stale());
                }
                pin = Some(file.fingerprint.clone());
                let destination = links::destination_link(&self.path, file).map_err(io_error)?;
                let present = links::matches_link(&destination, file).map_err(io_error)?;
                link_present = Some(present);
                // A missing transient link is not evidence that its original
                // moved. Keep an accessible original at its verified location.
                match self.media_dirs.checked_path(&self.path, &file.source) {
                    Ok(original) => {
                        original_only = Some(links::absolute_name(&original).map_err(io_error)?);
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {}
                    Err(_) => reason = Some("inaccessible"),
                }
            } else if self.workspace.is_some() || package::freeze_path(path) {
                reason = Some("embedded");
            }
            rows.push(Row {
                id: source.id.clone(),
                path: path.clone(),
                wanted: Wanted {
                    name: link
                        .map_or(path.as_str(), |file| &file.source)
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or_default()
                        .into(),
                    fingerprint: pin,
                    bytes: link.map(|f| f.bytes),
                    original_only,
                },
                blocked: reason,
                link_present,
                uses: uses.get(&source.id).copied().unwrap_or_default(),
            });
        }
        Ok(Inputs {
            project: self.path.clone(),
            revision,
            bom,
            resources: pool.manifest_stamp(),
            links,
            descriptor,
            rows,
        })
    }

    pub(in crate::session) fn preview_media_relink(
        &mut self,
        revision: u64,
        directory: &str,
    ) -> Outcome<Value> {
        self.check(revision)?;
        let owner = self.connection.ok_or_else(denied)?;
        let epoch = self.relink_epoch().ok_or_else(denied)?;
        if self.media_relink.preview.as_ref().is_some_and(|p| {
            p.epoch == epoch
                && p.expires > Instant::now()
                && p.inputs.revision == revision
                && p.inputs.project == self.path
                && (p.owner != owner || p.actor != self.actor_id)
        }) {
            return Err(("busy", "A media search is already open.".into()));
        }
        self.media_relink.invalidate();
        if self.media_relink.worker.upgrade().is_some() {
            return Err(("busy", "The previous media search is stopping.".into()));
        }
        let directory = Path::new(directory);
        #[cfg(windows)]
        if directory.components().any(|part| {
            matches!(part, std::path::Component::Normal(s) if crate::session::backups::windows_alias(s))
        }) {
            return Err(denied());
        }
        let (grants, directory) = self
            .media_dirs
            .relink_scope(directory)
            .map_err(|_| denied())?;
        let inputs = self.relink_inputs(revision)?;
        let mut members = BTreeSet::new();
        let wanted: Vec<_> = inputs
            .rows
            .iter()
            .filter(|row| row.blocked.is_none())
            .filter(|row| {
                row.wanted
                    .original_only
                    .as_ref()
                    .is_none_or(|p| Path::new(p).starts_with(&directory))
            })
            .filter(|row| row.link_present.is_none() || members.insert(&row.path))
            .map(|row| row.wanted.clone())
            .collect();
        let mut preview = Preview {
            id: format!("{:032x}", rand::random::<u128>()),
            owner,
            epoch,
            actor: self.actor_id.clone(),
            expires: Instant::now() + LIFETIME,
            directory: directory.clone(),
            inputs,
            progress: Arc::default(),
            report: None,
            worker: None,
        };
        if wanted.is_empty() {
            preview.report = Some(Report::default());
        } else {
            let progress = preview.progress.clone();
            let expires = preview.expires;
            self.media_relink.worker = Arc::downgrade(&progress);
            preview.worker = Some(
                thread::Builder::new()
                    .name("media-relink".into())
                    .spawn(move || {
                        grants.search_missing(
                            directory,
                            &wanted,
                            &progress,
                            expires,
                            crate::session::backups::windows_alias,
                        )
                    })
                    .map_err(io_error)?,
            );
        }
        let result = preview.reply();
        preview.check(self)?;
        self.media_relink.preview = Some(preview);
        Ok(result)
    }

    fn take_relink_preview(&mut self, id: &str) -> Outcome<Preview> {
        let preview = self.media_relink.preview.as_ref().ok_or_else(stale)?;
        if preview.id != id
            || Some(preview.owner) != self.connection
            || preview.actor != self.actor_id
        {
            return Err(stale());
        }
        let preview = self.media_relink.preview.take().unwrap();
        preview.check(self)?;
        Ok(preview)
    }

    pub(in crate::session) fn cancel_media_relink(&mut self, id: &str) -> Outcome<Value> {
        drop(self.take_relink_preview(id)?);
        Ok(json!({"preview_id":id,"state":"cancelled","revision":self.doc.revision}))
    }

    pub(in crate::session) fn poll_media_relink(&mut self, id: &str) -> Outcome<Value> {
        let mut preview = self.take_relink_preview(id)?;
        if preview.worker.as_ref().is_some_and(JoinHandle::is_finished) {
            let worker = preview.worker.take().unwrap();
            let mut report = worker.join().map_err(|_| stale())?.map_err(io_error)?;
            report.files.sort_by(|a, b| a.path.cmp(&b.path));
            if self.relink_inputs(self.doc.revision)? != preview.inputs {
                return Err(stale());
            }
            preview.report = Some(report);
        }
        let result = preview.reply();
        preview.check(self)?;
        self.media_relink.preview = Some(preview);
        Ok(result)
    }

    pub(in crate::session) fn apply_media_relink(
        &mut self,
        revision: u64,
        id: &str,
        choices: BTreeMap<String, u32>,
    ) -> Outcome<()> {
        self.check(revision)?;
        let preview = self.take_relink_preview(id)?;
        let report = preview.report.as_ref().ok_or_else(stale)?;
        if choices.is_empty() || choices.len() > preview.inputs.rows.len() {
            return Err(invalid(
                "Choose one candidate per selected missing reference.",
            ));
        }
        if self.relink_inputs(revision)? != preview.inputs {
            return Err(stale());
        }
        let rows: BTreeMap<_, _> = preview
            .inputs
            .rows
            .iter()
            .map(|row| (&row.id, row))
            .collect();
        let mut links = false;
        let mut paths = BTreeMap::new();
        let mut verified = BTreeSet::new();
        for (id, index) in &choices {
            let row = rows.get(id).ok_or_else(|| invalid("Unknown media ID."))?;
            let file = index
                .checked_sub(1)
                .and_then(|i| report.files.get(i as usize))
                .ok_or_else(stale)?;
            if !row.accepts(file) {
                return Err(invalid(
                    "The candidate does not match this missing reference.",
                ));
            }
            links |= row.link_present.is_some();
            if verified.insert(index) {
                self.verify_relink_file(&preview.directory, file)?;
            }
            paths.insert(id.clone(), file.path.clone());
        }
        if self.relink_inputs(revision)? != preview.inputs {
            return Err(stale());
        }
        preview.check(self)?;
        if links {
            return self.publish_relink(&preview, &paths);
        }
        let edit =
            edit::batch_relink(self.project()?, &self.doc.source, &paths).map_err(invalid)?;
        preview.check(self)?;
        self.save(edit.source, crate::session::Change::Edit)
    }

    fn verify_relink_file(&self, directory: &Path, file: &Candidate) -> Outcome<()> {
        self.media_dirs
            .relink_directory(directory)
            .map_err(|_| stale())?;
        let canonical = self
            .media_dirs
            .checked_path(&self.path, &file.path)
            .map_err(|_| stale())?;
        crate::package_workspace::check_destination(&canonical).map_err(invalid)?;
        let name = links::absolute_name(&canonical).map_err(|_| stale())?;
        if name != file.path || !Path::new(&name).starts_with(directory) {
            return Err(stale());
        }
        let (bytes, hash) = self
            .media_dirs
            .verify_original(&self.path, &name)
            .map_err(|_| stale())?;
        if file.bytes != bytes || file.fingerprint != hash {
            return Err(stale());
        }
        Ok(())
    }
}
