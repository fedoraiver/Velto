//! The package lease, published snapshot and grants stay with one engine.
//! A bound actor borrows them for one command. Editable state never follows a socket.
use super::*;
use crate::package_workspace::Workspace;
use std::{collections::BTreeMap, mem::swap};

#[path = "drafts/publish.rs"]
mod publish;
#[path = "drafts/recovery.rs"]
mod recovery;
#[cfg(test)]
#[path = "drafts/tests.rs"]
mod tests;

type Files = BTreeMap<PathBuf, Vec<u8>>;

struct Head {
    workspace: Workspace,
    document: Document,
    // Only authenticated actors have entries. Views own no listener, worker
    // thread, desktop credentials or device authorization.
    approved: Option<(String, u128)>,
    views: BTreeMap<String, Box<Session>>,
}

#[derive(Default)]
pub(super) struct Drafts {
    head: Option<Head>,
    base: Option<Document>,
    loaded: bool,
    retained: Option<u64>,
    stored: bool,
    pub(super) submission: Option<u128>,
    seen: Option<u64>,
    isolated: bool,
    remote: bool,
    error: Option<String>,
    pub(super) reply_revision: Option<u64>,
}

fn changed(message: String) -> (&'static str, String) {
    ("conflict", message)
}
fn denied() -> (&'static str, String) {
    (
        "denied",
        "A verified participant in a managed package is required.".into(),
    )
}

impl Session {
    pub(super) fn with_published_document<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        if let Some(head) = &mut self.drafts.head {
            swap(&mut self.doc, &mut head.document);
        }
        let result = f(self);
        if let Some(head) = &mut self.drafts.head {
            swap(&mut self.doc, &mut head.document);
        }
        result
    }
    pub(super) fn private_view(&self) -> bool {
        self.drafts.head.is_some()
    }
    pub(super) fn require_private_view(&self) -> Outcome<()> {
        if self.private_view()
            && self.connection.and_then(|id| self.participant_actor(id))
                == Some(self.actor_id.as_str())
        {
            Ok(())
        } else {
            Err(denied())
        }
    }
    pub(super) fn shared_document(&self) -> &Document {
        self.drafts.head.as_ref().map_or(&self.doc, |h| &h.document)
    }
    pub(super) fn shared_workspace(&self) -> Option<&Workspace> {
        self.drafts
            .head
            .as_ref()
            .map(|h| &h.workspace)
            .or(self.workspace.as_ref())
    }
    fn head(&self) -> Outcome<&Head> {
        self.drafts.head.as_ref().ok_or_else(denied)
    }
    pub(super) fn begin_drafts(&mut self) {
        if self.managed.is_none() || self.workspace.is_none() {
            return;
        }
        // A failed checkout must never fall back to editing the committed tree.
        let checkout = match self.workspace.as_ref().unwrap().fork_draft(true) {
            Ok(w) => w,
            Err(e) => {
                self.drafts.error = Some(e);
                return;
            }
        };
        let workspace = self.workspace.replace(checkout).unwrap();
        self.path = self.workspace.as_ref().unwrap().project().to_owned();
        self.watcher = Watcher::start(self.path.clone());
        let mut document = self.doc.clone();
        document.file = self.output_base().to_string_lossy().into_owned();
        self.drafts.head = Some(Head {
            document: document.clone(),
            workspace,
            approved: None,
            views: Default::default(),
        });
        self.doc.file = document.file.clone();
        self.drafts.base = Some(document);
        self.actor_id = actors::DESKTOP_ID.to_owned();
    }

    pub(super) fn ensure_draft_engine(&self) -> Outcome<()> {
        match &self.drafts.error {
            Some(e) => Err(("io", e.clone())),
            None => Ok(()),
        }
    }

    fn remote_view(&self, actor: &str) -> Outcome<Box<Session>> {
        let head = self.head()?;
        let workspace = head.workspace.fork_draft(false).map_err(changed)?;
        let mut view = Box::new(Self::empty(
            workspace.project().to_owned(),
            SettingsStore::passive(self.settings.path().to_owned()),
            Watcher::passive(),
        ));
        view.actor_id = actor.to_owned();
        view.package_path = self.package_path.clone();
        view.package_links = self.package_links.clone();
        view.temporary_id = self.temporary_id.clone();
        view.workspace = Some(workspace);
        view.drafts.remote = true;
        view.doc = head.document.clone();
        view.drafts.base = Some(head.document.clone());
        let (_, index) =
            format::parse_document(&view.doc.source, &view.temporary_id).map_err(invalid)?;
        view.plugins.reset(index);
        view.state.track = view.project()?.tracks.first().map(|t| t.id.clone());
        Ok(view)
    }
    fn exchange_authority(&mut self, view: &mut Session) {
        swap(&mut self.drafts.head, &mut view.drafts.head);
        swap(&mut self.draft_reviews, &mut view.draft_reviews);
        swap(&mut self.proposal_receipts, &mut view.proposal_receipts);
        swap(&mut self.connection, &mut view.connection);
        swap(&mut self.desktop_connection, &mut view.desktop_connection);
        swap(&mut self.managed, &mut view.managed);
        swap(&mut self.lease, &mut view.lease);
        swap(&mut self.participants, &mut view.participants);
        swap(&mut self.contexts, &mut view.contexts);
        swap(&mut self.media_dirs, &mut view.media_dirs);
    }

    pub(super) fn in_actor_view(
        &mut self,
        actor: &str,
        f: impl FnOnce(&mut Session) -> Outcome<Value>,
    ) -> Outcome<Value> {
        if !self.private_view() {
            return f(self);
        }
        if actor == actors::DESKTOP_ID {
            self.refresh_draft()?;
            let result = f(self);
            self.finish_review();
            return result;
        }
        let head = self.drafts.head.as_mut().unwrap();
        let mut view = match head.views.remove(actor) {
            Some(view) => view,
            None => {
                if head.views.len() >= 64 {
                    let unused = head
                        .views
                        .iter()
                        .find(|(_, s)| !s.package_dirty && s.undo.is_empty() && s.redo.is_empty())
                        .map(|(id, _)| id.clone())
                        .ok_or_else(|| {
                            ("busy", "All private project views contain edits.".into())
                        })?;
                    head.views.remove(&unused);
                }
                self.remote_view(actor)?
            }
        };
        self.capture_desktop_selection();
        self.exchange_authority(&mut view);
        let result = view.refresh_draft().and_then(|()| f(&mut view));
        self.exchange_authority(&mut view);
        self.drafts.reply_revision = Some(view.doc.revision);
        self.drafts
            .head
            .as_mut()
            .unwrap()
            .views
            .insert(actor.to_owned(), view);
        self.finish_review();
        result
    }

    pub(super) fn note_approval(&mut self, actor: String, ticket: u128) {
        if let Some(head) = &mut self.drafts.head {
            head.approved = Some((actor, ticket));
        }
    }

    // Wait for the request to release the borrowed authority. Only then are
    // all actors (including a desktop author) in their normal locations.
    fn finish_review(&mut self) {
        let Some(head) = &mut self.drafts.head else {
            return;
        };
        let Some((actor, ticket)) = head.approved.take() else {
            return;
        };
        let author = if actor == actors::DESKTOP_ID {
            self
        } else {
            let Some(view) = head.views.get_mut(&actor) else {
                return;
            };
            view.as_mut()
        };
        if author.drafts.submission != Some(ticket) || author.verify_source().is_err() {
            return;
        }
        // A subsequent edit invalidates the ticket even if it restores the
        // same text. The next read adopts the published snapshot.
        if let Ok(p) = author.project()
            && p.id_persisted
            && draft_store::remove(author.output_base(), &p.id, &actor).is_err()
        {
            author.package_error =
                Some("The proposal was published but the kept draft could not be removed.".into());
            return;
        }
        author.drafts.submission = None;
        author.drafts.stored = false;
        author.package_dirty = false;
    }

    fn parse_view(&self, source: String, revision: u64) -> Outcome<Document> {
        let (project, _) = format::parse_document(&source, &self.temporary_id).map_err(invalid)?;
        let shared = self.shared_document();
        if shared.project.as_ref().is_none_or(|p| p.id != project.id) {
            return Err(conflict());
        }
        Ok(Document {
            revision,
            source,
            project: Some(project),
            file: shared.file.clone(),
            error: None,
        })
    }
    fn refresh_draft(&mut self) -> Outcome<()> {
        if !self.drafts.loaded {
            let project = self
                .head()?
                .document
                .project
                .as_ref()
                .ok_or_else(conflict)?;
            if project.id_persisted
                && let Some(data) =
                    draft_store::load(self.output_base(), &project.id, &self.actor_id)?
            {
                let base = self.parse_view(data.base, data.base_revision)?;
                let mut next = self.parse_view(data.source, data.revision)?;
                let shared = &self.head()?.document;
                if data.isolated || next.source != shared.source || !data.entries.is_empty() {
                    let mut checkout = self.fork_current()?;
                    let changed_resources = !data.entries.is_empty()
                        && data.base_resources != checkout.base_resource_digest();
                    checkout
                        .restore_draft(&next.source, &data.entries)
                        .map_err(changed)?;
                    next.revision = next
                        .revision
                        .max(shared.revision)
                        .checked_add(1)
                        .ok_or_else(conflict)?;
                    self.switch_checkout(checkout, next, base, true)?;
                    self.drafts.isolated = data.isolated || changed_resources;
                    self.drafts.retained = Some(self.doc.revision);
                    self.drafts.stored = true;
                } else {
                    draft_store::remove(self.output_base(), &project.id, &self.actor_id)?;
                }
            }
            self.drafts.loaded = true;
        }
        let shared = &self.head()?.document;
        if self
            .drafts
            .base
            .as_ref()
            .is_some_and(|d| d.revision != shared.revision)
        {
            if !self.package_dirty {
                let mut next = shared.clone();
                next.revision = next.revision.max(self.doc.revision.saturating_add(1));
                self.switch_checkout(self.fork_current()?, next, shared.clone(), false)?;
            } else if let (Some(w), Some(h)) = (&mut self.workspace, &self.drafts.head) {
                // External replacement must not prevent the actor from reading
                // an already open draft. Every publication checks again.
                if self.drafts.seen != Some(h.document.revision)
                    && w.refresh_draft_origin(&h.workspace).is_ok()
                {
                    self.drafts.seen = Some(h.document.revision);
                }
            }
        }
        Ok(())
    }
    fn fork_current(&self) -> Outcome<Workspace> {
        self.head()?
            .workspace
            .fork_draft(!self.drafts.remote)
            .map_err(changed)
    }
    fn switch_checkout(
        &mut self,
        checkout: Workspace,
        doc: Document,
        base: Document,
        dirty: bool,
    ) -> Outcome<()> {
        let (project, states) =
            format::parse_document(&doc.source, &self.temporary_id).map_err(invalid)?;
        if self.take.is_some() || self.recordings.is_recording() {
            return Err(("busy", "Finish recording before replacing a draft.".into()));
        }
        self.path = checkout.project().to_owned();
        self.workspace = Some(checkout);
        if !self.drafts.remote {
            self.watcher = Watcher::start(self.path.clone());
        }
        self.drafts.base = Some(base);
        self.drafts.seen = None;
        self.drafts.submission = None;
        self.drafts.retained = None;
        self.doc = doc;
        self.read_error = None;
        self.plugins.reset(states);
        self.package_dirty = dirty;
        self.purge_preview = None;
        self.merges = Default::default();
        self.undo.clear();
        self.redo.clear();
        self.changes = Default::default();
        self.media.clear();
        self.sync_history();
        self.install(project);
        Ok(())
    }

    pub(super) fn draft_status(&self) -> Outcome<Value> {
        self.require_private_view()?;
        let can_submit = self
            .connection
            .is_some_and(|c| self.has_capability(c, "propose"))
            && self.package_dirty
            && !self.drafts.isolated;
        Ok(
            json!({"actor_id":self.actor_id,"revision":self.doc.revision,"dirty":self.package_dirty,
            "base_revision":self.drafts.base.as_ref().ok_or_else(conflict)?.revision,
            "shared_revision":self.shared_document().revision,"can_submit":can_submit,"isolated":self.drafts.isolated}),
        )
    }
    pub(super) fn shared_snapshot(&self) -> Outcome<Value> {
        self.require_private_view()?;
        let doc = self.shared_document();
        Ok(json!({"revision":doc.revision,"document":doc}))
    }

    pub(super) fn note_private_edit(&mut self) {
        if !self.private_view() {
            return;
        }
        self.drafts.retained = None;
        self.drafts.submission = None;
        if self
            .drafts
            .base
            .as_ref()
            .is_some_and(|d| d.source == self.doc.source)
            && !self.draft_has_resources()
            && !self.drafts.isolated
        {
            if self.drafts.stored {
                let result = self
                    .project()
                    .and_then(|p| draft_store::remove(self.output_base(), &p.id, &self.actor_id));
                if let Err((_, message)) = result {
                    self.package_error = Some(message);
                    self.package_dirty = true;
                    return;
                }
                self.drafts.stored = false;
            }
            self.package_dirty = false;
        }
    }
    pub(super) fn draft_has_resources(&self) -> bool {
        self.workspace
            .as_ref()
            .is_none_or(|w| !matches!(w.draft_entries(), Ok(entries) if entries.is_empty()))
    }
    pub(super) fn keep_draft(&mut self, revision: u64) -> Outcome<Value> {
        self.require_private_view()?;
        self.check(revision)?;
        self.verify_source()?;
        if self.package_dirty {
            let project = self.project()?;
            if !project.id_persisted {
                return Err(invalid(
                    "A persistent project ID is required to keep a draft.",
                ));
            }
            let entries = self
                .workspace
                .as_ref()
                .ok_or_else(conflict)?
                .draft_entries()
                .map_err(changed)?;
            let base = self.drafts.base.as_ref().ok_or_else(conflict)?;
            let data = draft_store::Stored {
                base: base.source.clone(),
                source: self.doc.source.clone(),
                isolated: self.drafts.isolated,
                base_resources: self
                    .workspace
                    .as_ref()
                    .ok_or_else(conflict)?
                    .base_resource_digest(),
                base_revision: base.revision,
                revision,
                entries,
            };
            draft_store::save(self.output_base(), &project.id, &self.actor_id, &data)?;
            self.drafts.retained = Some(revision);
            self.drafts.stored = true;
        }
        Ok(json!({"revision":revision,"draft":self.draft_status()?}))
    }

    pub(super) fn discard_draft(&mut self, revision: u64) -> Outcome<Value> {
        self.require_private_view()?;
        self.check(revision)?;
        if self.package_dirty
            || self.drafts.isolated
            || !self.redo.is_empty()
            || !self.undo.is_empty()
        {
            self.verify_source()?;
            let base = self.head()?.document.clone();
            let mut next = base.clone();
            next.revision = next
                .revision
                .max(revision)
                .checked_add(1)
                .ok_or_else(conflict)?;
            let checkout = self.fork_current()?;
            if self.managed_work_busy().is_some() {
                return Err((
                    "busy",
                    "Finish active work before discarding the draft.".into(),
                ));
            }
            if self.project()?.id_persisted {
                draft_store::remove(self.output_base(), &self.project()?.id, &self.actor_id)?;
            }
            self.switch_checkout(checkout, next, base, false)?;
            self.drafts.isolated = false;
            self.drafts.stored = false;
        }
        Ok(json!({"revision":self.doc.revision,"draft":self.draft_status()?}))
    }
    pub(super) fn unshelved(&self) -> bool {
        if let Some(h) = &self.drafts.head {
            (self.package_dirty && self.drafts.retained != Some(self.doc.revision))
                || h.views
                    .values()
                    .any(|s| s.package_dirty && s.drafts.retained != Some(s.doc.revision))
        } else {
            self.package_dirty
        }
    }
}
