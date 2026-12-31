//! A Git ref advances only after the package passes its final disk check.
//! Never allow a command to select the repository or an executable.
use super::*;
use history::Step;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[cfg(target_os = "macos")]
#[path = "versions/macos.rs"]
mod macos;

#[derive(Clone, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Policy {
    pub runtime_steps: Option<u64>,
    pub runtime_bytes: Option<u64>,
    pub persisted_steps: Option<u64>,
    pub persisted_bytes: Option<u64>,
    git_commits: Option<u64>,
    git_bytes: Option<u64>,
    storage: String,
    directory: Option<PathBuf>,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            runtime_steps: Some(20),
            runtime_bytes: None,
            persisted_steps: Some(20),
            persisted_bytes: None,
            git_commits: None,
            git_bytes: None,
            storage: "local".into(),
            directory: None,
        }
    }
}
impl Policy {
    pub(super) fn read(desktop: Option<&Value>) -> Self {
        desktop
            .and_then(|d| d.get("history"))
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }
    pub(super) fn in_package(&self) -> bool {
        self.storage == "package"
    }
    pub(super) fn location(&self) -> draft_store::Location {
        match (&*self.storage, &self.directory) {
            ("adjacent", _) => draft_store::Location::BesidePackage,
            ("custom", Some(dir)) if dir.is_absolute() => {
                draft_store::Location::Custom(dir.clone())
            }
            _ => draft_store::Location::Local,
        }
    }
}
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Summary {
    authors: BTreeSet<String>,
    actions: Vec<String>,
    #[serde(default)]
    pub(super) unattributed: bool,
}

impl Summary {
    pub(super) fn only_by(&self, actor: &str) -> bool {
        !self.unattributed && self.authors.len() == 1 && self.authors.contains(actor)
    }

    pub(super) fn record_author(&mut self, actor: &str) {
        self.authors.insert(actor.to_owned());
    }
}

pub(super) fn label(value: &str) -> Outcome<()> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(invalid(
            "Provide a single nonempty line of at most 512 bytes.",
        ));
    }
    Ok(())
}

pub(super) fn trim(
    undo: &mut Vec<Step>,
    redo: &mut Vec<Step>,
    count: Option<u64>,
    bytes: Option<u64>,
) {
    let mut budget = bytes.unwrap_or(u64::MAX);
    let mut remaining = count.unwrap_or(u64::MAX);
    // Keep contiguous stack tops. Never skip a large intermediate state to
    // expose an older target or split a transaction into several entries.
    let mut keep = [0, 0];
    let mut done = [false; 2];
    while remaining > 0 && done != [true, true] {
        for (i, stack) in [&*undo, &*redo].into_iter().enumerate() {
            if remaining == 0 || done[i] {
                continue;
            }
            let Some(step) = stack.iter().rev().nth(keep[i]) else {
                done[i] = true;
                continue;
            };
            let size = if bytes.is_some() {
                serde_json::to_vec(step).map_or(u64::MAX, |v| v.len() as u64)
            } else {
                0
            };
            if size > budget {
                done[i] = true;
                continue;
            }
            budget -= size;
            remaining -= 1;
            keep[i] += 1;
        }
    }
    undo.drain(..undo.len() - keep[0]);
    redo.drain(..redo.len() - keep[1]);
}

fn git(error: String) -> (&'static str, String) {
    ("version", error)
}

impl Session {
    pub(super) fn trim_history(&mut self) {
        let policy = &self.drafts.policy;
        trim(
            &mut self.undo,
            &mut self.redo,
            policy.runtime_steps,
            policy.runtime_bytes,
        );
    }

    pub(super) fn track_transaction(&mut self, action: &str) {
        let summary = &mut self.drafts.pending;
        summary.authors.insert(self.actor_id.clone());
        if summary.actions.len() < 8 && summary.actions.last().is_none_or(|s| s != action) {
            summary.actions.push(action.into());
        }
        self.trim_history();
    }

    pub(super) fn workspace_transactions(&self) -> Outcome<Value> {
        let rows=self.undo.iter().map(|s|(s,true)).chain(self.redo.iter().rev().map(|s|(s,false)))
        .map(|(s,applied)|json!({"id":s.id,"actor_id":s.actor_id,"name":s.name,"applied":applied,"edit":s.edit})).collect::<Vec<_>>();
        Ok(json!({"revision":self.doc.revision,"transactions":rows}))
    }

    pub(super) fn can_manage_versions(&self, restore: bool) -> bool {
        self.connection.is_some_and(|c| {
            self.has_capability(c, "manage")
                && (!restore
                    || ["save", "edit", "structure", "files", "plugins"]
                        .iter()
                        .all(|k| self.has_capability(c, k)))
                && self
                    .actor_lookup(&self.actor_id)
                    .is_ok_and(|a| a.tracks.is_empty())
        })
    }

    pub(super) fn version_repo(&self) -> Outcome<PathBuf> {
        let package = self
            .package_path
            .as_deref()
            .ok_or_else(|| invalid("Open a package first."))?;
        let project = self.project()?;
        // The first save stages Git before installing the persisted header.
        // Its opening ID is already final and isolates unrelated files at this path.
        let scope = Sha256::new_with_prefix(package.as_os_str().as_encoded_bytes())
            .chain_update([0])
            .chain_update(&project.id)
            .finalize();
        Ok(self.version_directory()?.join(format!("{scope:x}.git")))
    }

    fn version_directory(&self) -> Outcome<PathBuf> {
        // Direct saves need a local Git repository, independent of the
        // protected Actor draft store used by managed sessions.
        #[cfg(target_os = "macos")]
        if self.managed.is_none() {
            #[cfg(test)]
            let home = draft_store::local_root()?;
            #[cfg(not(test))]
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .ok_or_else(|| invalid("Missing home directory for local project history."))?;
            return macos::directory(&home).map_err(io_error);
        }
        let mut root = draft_store::local_root()?;
        for component in ["Velto", "Versions"] {
            root.push(component);
            if !root.try_exists().map_err(io_error)? {
                std::fs::create_dir(&root).map_err(io_error)?;
            }
            let meta = root.symlink_metadata().map_err(io_error)?;
            if !meta.is_dir() || templates::linked(&meta) {
                return Err(invalid("Invalid local version directory."));
            }
        }
        Ok(root)
    }

    fn attribution(&self, id: &str) -> String {
        let name = self
            .actor_lookup(id)
            .map_or_else(|_| id.to_owned(), |a| a.actor);
        let display = name.replace(['<', '>', '\n', '\r'], " ");
        format!("{display} <{id}@velto.local>")
    }

    pub(super) fn prepare_version(
        &self,
        before: &[u8],
        after: &[u8],
        author: Option<&str>,
        message: Option<&str>,
    ) -> Outcome<Option<version_git::Pending>> {
        if before == after {
            return Ok(None);
        }
        let summary = &self.drafts.pending;
        let author_id = author.unwrap_or(&self.actor_id);
        let coauthors = if author.is_none() {
            summary
                .authors
                .iter()
                .filter(|id| *id != author_id)
                .map(|id| self.attribution(id))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let mut title = if author.is_some() {
            "Publish reviewed proposal".into()
        } else {
            summary.actions.join(", ")
        };
        if title.is_empty() {
            title = "Update project".into();
        }
        if title.len() > 480 {
            title = title.chars().take(110).collect();
        }
        version_git::prepare(
            &self.version_repo()?,
            before,
            after,
            &self.attribution(author_id),
            &self.attribution(&self.actor_id),
            &coauthors,
            message.unwrap_or(&title),
        )
        .map(Some)
        .map_err(git)
    }

    pub(super) fn complete_version(&mut self, pending: Option<version_git::Pending>) -> Value {
        let Some(pending) = pending else {
            return Value::Null;
        };
        match pending.commit() {
            Ok(id) => {
                if let Err((_, e)) = self.maintain_versions() {
                    self.package_error = Some(format!("Saved. Git retention was skipped. {e}"));
                }
                json!(id)
            }
            Err(e) => {
                self.package_error = Some(format!(
                    "Package saved. Git publication needs recovery. {e}"
                ));
                Value::Null
            }
        }
    }
    fn maintain_versions(&self) -> Outcome<Value> {
        let p = &self.drafts.policy;
        version_retention::maintain(&self.version_repo()?, p.git_commits, p.git_bytes).map_err(git)
    }
    pub(super) fn list_commits(&self) -> Outcome<Value> {
        let mut result = version_git::history(&self.version_repo()?, 512).map_err(git)?;
        result["revision"] = json!(self.doc.revision);
        if self.connection == self.desktop_connection && self.desktop_connection.is_some() {
            result["repository"] = json!(self.version_repo()?);
        }
        Ok(result)
    }
    pub(super) fn snapshot_tag(&mut self, name: &str, commit: &Value) -> Outcome<Value> {
        self.require_private_view()?;
        if !self.can_manage_versions(false) {
            return Err((
                "denied",
                "Only a project manager can change snapshot tags.".into(),
            ));
        }
        let id = match commit {
            Value::Null => None,
            Value::String(s) => Some(s.as_str()),
            _ => return Err(invalid("Use a full commit ID or null to remove a tag.")),
        };
        version_retention::tag(&self.version_repo()?, name, id).map_err(git)?;
        if id.is_none()
            && let Err((_, e)) = self.maintain_versions()
        {
            self.package_error = Some(e);
        }
        Ok(json!({"name":name,"commit":id,"revision":self.doc.revision}))
    }

    pub(super) fn revert_step(
        &mut self,
        revision: u64,
        id: u64,
        preview: bool,
        resolutions: Option<Value>,
    ) -> Outcome<Value> {
        self.require_private_view()?;
        self.check(revision)?;
        let index = self
            .undo
            .iter()
            .position(|s| s.id == id)
            .ok_or_else(|| invalid("Choose a retained, applied transaction."))?;
        let before = self.parse_view(self.undo[index].source.clone(), revision)?;
        let after = self.parse_view(
            self.undo
                .get(index + 1)
                .map_or(&self.doc.source, |s| &s.source)
                .clone(),
            revision,
        )?;
        self.inverse_workspace(
            &before,
            &after,
            preview,
            resolutions,
            &format!("Revert transaction {id}"),
        )
    }

    pub(super) fn revert_version(
        &mut self,
        revision: u64,
        id: &str,
        preview: bool,
        resolutions: Option<Value>,
    ) -> Outcome<Value> {
        self.require_private_view()?;
        self.check(revision)?;
        let repo = self.version_repo()?;
        let parent = version_git::parent(&repo, id).map_err(git)?;
        let read = |key: &str| -> Outcome<Document> {
            let raw = version_git::snapshot(&repo, key).map_err(git)?;
            let (text, _) = self
                .shared_workspace()
                .ok_or_else(conflict)?
                .snapshot_delta(&raw)
                .map_err(git)?;
            self.parse_view(text, revision)
        };
        self.inverse_workspace(
            &read(&parent)?,
            &read(id)?,
            preview,
            resolutions,
            &format!("Revert commit {id}"),
        )
    }

    fn inverse_workspace(
        &mut self,
        before: &Document,
        after: &Document,
        preview: bool,
        resolutions: Option<Value>,
        name: &str,
    ) -> Outcome<Value> {
        self.verify_source()?;
        let mut result = changes::reverse_edit(
            before,
            after,
            &self.doc,
            &resolutions.unwrap_or_else(|| json!({})),
        )?;
        let source = result["source"]
            .take()
            .as_str()
            .ok_or_else(conflict)?
            .to_owned();
        let candidate = self.parse_view(source, self.doc.revision)?;
        self.check_reverse_text(&candidate)?;
        self.check_package_media(candidate.project.as_ref().unwrap())?;
        result["diff"] = json!(proposals::difference(&self.doc.source, &candidate.source)?);
        if !preview {
            if result["conflicts"].as_array().is_none_or(|a| !a.is_empty()) {
                return Err((
                    "conflict",
                    "Resolve all inverse changes before applying the transaction.".into(),
                ));
            }
            self.transaction_name = Some(name.into());
            let applied = self.save(candidate.source, Change::Edit);
            self.transaction_name = None;
            applied?;
        }
        result["revision"] = json!(self.doc.revision);
        Ok(result)
    }
}
