//! Managed grants belong to actors. A client identifies only one live connection.
use super::{Command, Document, Outcome, Project, Session, Value, actors, invalid, json};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

#[path = "participants/access.rs"]
mod access;
#[path = "participants/curves.rs"]
mod curves;
#[path = "participants/drafts.rs"]
mod drafts;
#[path = "participants/local.rs"]
mod local;
#[cfg(test)]
#[path = "participants/tests.rs"]
mod tests;
#[path = "participants/undo.rs"]
mod undo;

#[derive(Default)]
pub(super) struct Participants {
    connections: BTreeMap<u64, Participant>,
    independent: BTreeSet<u64>,
    reconciliation_failed: bool,
    desktop_epoch: u64,
    // A socket replacement changes desktop_epoch. A grant edit also invalidates
    // window ownership, even if the desktop was offline for the entire edit.
    desktop_policy: u64,
    pending_tracks: BTreeMap<String, BTreeSet<String>>,
}

struct Participant {
    actor_id: String,
    actor: String,
    session_id: String,
    client_id: String,
    grant: Grant,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct EditorScope {
    session: String,
    policy: u64,
    grant: Grant,
}

#[derive(Clone, PartialEq, Eq)]
struct Grant {
    role: &'static str,
    capabilities: BTreeSet<&'static str>,
    tracks: BTreeSet<String>,
    project_id: Option<String>,
}

// Reviewers check the same affected tracks as authors, without needing the
// capabilities to perform the edits themselves.
struct DeltaScope<'a> {
    grant: &'a Grant,
    structure: bool,
    files: bool,
    plugins: bool,
}

const OWNER_CAPABILITIES: &[&str] = &[
    "edit",
    "structure",
    "propose",
    "review",
    "manage",
    "files",
    "plugins",
    "devices",
    "transport",
    "undo",
    "save",
];

fn denied() -> (&'static str, String) {
    ("denied", "Participant permission denied.".into())
}

fn require(allowed: bool) -> Outcome<()> {
    allowed.then_some(()).ok_or_else(denied)
}

impl Grant {
    fn new(
        doc: &Document,
        role: &str,
        tracks: &[String],
        capabilities: Option<&[String]>,
    ) -> Outcome<Self> {
        Self::for_project(doc.project.as_ref(), role, tracks, capabilities)
    }

    fn for_project(
        project: Option<&Project>,
        role: &str,
        tracks: &[String],
        capabilities: Option<&[String]>,
    ) -> Outcome<Self> {
        if role == "contributor" && tracks.is_empty() {
            return Err(invalid("A contributor requires at least one track ID."));
        }
        let (role, defaults): (_, &[&'static str]) = match role {
            "owner" => ("owner", OWNER_CAPABILITIES),
            "editor" => (
                "editor",
                &["edit", "structure", "propose", "review", "undo"],
            ),
            "contributor" => ("contributor", &["edit", "propose", "undo"]),
            "reviewer" => ("reviewer", &["propose", "review"]),
            "viewer" => ("viewer", &[]),
            "revoked" => ("revoked", &[]),
            _ => return Err(invalid("Unknown participant role.")),
        };
        let mut effective = BTreeSet::new();
        if let Some(requested) = capabilities {
            for key in requested {
                let Some(capability) = defaults
                    .iter()
                    .copied()
                    .chain((role == "editor").then_some("save"))
                    .find(|&name| name == key)
                else {
                    return Err(invalid("Choose capabilities allowed by this role."));
                };
                if !effective.insert(capability) {
                    return Err(invalid("Specify each capability only once."));
                }
            }
        } else {
            effective.extend(defaults.iter().copied());
        }
        let mut scope = BTreeSet::new();
        for id in tracks {
            if !project.is_some_and(|p| p.tracks.iter().any(|t| t.id == *id))
                || !scope.insert(id.clone())
            {
                return Err(invalid("Specify unique, existing track IDs."));
            }
        }
        Ok(Self {
            role,
            capabilities: effective,
            tracks: scope,
            project_id: project.map(|p| p.id.clone()),
        })
    }

    fn from_identity(doc: &Document, identity: &actors::Identity) -> Outcome<Self> {
        Self::new(
            doc,
            &identity.role,
            &identity.tracks,
            identity.capabilities.as_deref(),
        )
    }

    fn has(&self, capability: &str) -> bool {
        self.capabilities.contains(capability)
    }

    fn global(&self) -> bool {
        self.tracks.is_empty()
    }

    fn covers(&self, track: &str) -> bool {
        self.global() || self.tracks.contains(track)
    }

    fn delta_scope(&self) -> DeltaScope<'_> {
        DeltaScope {
            grant: self,
            structure: self.global() && self.has("structure"),
            files: self.has("files"),
            plugins: self.has("plugins"),
        }
    }

    fn review_scope(&self) -> Outcome<DeltaScope<'_>> {
        require(self.has("review"))?;
        Ok(DeltaScope {
            grant: self,
            structure: self.global(),
            files: true,
            plugins: true,
        })
    }

    fn project<'a>(&self, doc: &'a Document) -> Outcome<&'a Project> {
        doc.project
            .as_ref()
            .filter(|p| doc.error.is_none() && self.project_id.as_ref() == Some(&p.id))
            .ok_or_else(denied)
    }

    fn may_grant(&self, next: &Grant) -> Outcome<()> {
        require(
            self.global() && self.has("manage") && next.capabilities.is_subset(&self.capabilities),
        )
    }

    fn view(&self, actor_id: &str) -> Value {
        json!({"actor_id":actor_id, "role":self.role, "tracks":self.tracks, "capabilities":self.capabilities})
    }
}

impl Participant {
    fn desktop(&self) -> bool {
        self.actor_id == actors::DESKTOP_ID
    }

    fn view(&self, following: Option<&str>) -> Value {
        let mut value = self.grant.view(&self.actor_id);
        value["actor"] = json!(self.actor);
        value["session_id"] = json!(self.session_id);
        value["client_id"] = json!(self.client_id);
        value["following"] = json!(following.is_some());
        if let Some(target) = following {
            value["following_client_id"] = json!(target);
        }
        value
    }
}

impl Participants {
    fn editor_scope(&self, connection: u64, session: &str, doc: &Document) -> Option<EditorScope> {
        let desktop = self.connections.get(&connection)?;
        desktop.grant.project(doc).ok()?;
        (desktop.desktop()
            && desktop.session_id == session
            && !self.reconciliation_failed
            && !self.independent.contains(&connection)
            && desktop.grant.global()
            && desktop.grant.has("plugins")
            && desktop.grant.has("edit"))
        .then(|| EditorScope {
            session: session.to_owned(),
            policy: self.desktop_policy,
            grant: desktop.grant.clone(),
        })
    }

    // On a failed store write, keep the intersection until the removal is
    // durable. A later save may already have reused a missing textual ID.
    fn reconciliation_scope<'a>(&self, project: &'a Project) -> Cow<'a, Project> {
        let mut scope = Cow::Borrowed(project);
        if let Some(retained) = self.pending_tracks.get(&project.id) {
            scope
                .to_mut()
                .tracks
                .retain(|track| retained.contains(&track.id));
        }
        scope
    }

    fn reconciled(&mut self, scope: &Project, result: Outcome<()>) {
        self.reconciliation_failed = result.is_err();
        if self.reconciliation_failed {
            self.pending_tracks.insert(
                scope.id.clone(),
                scope.tracks.iter().map(|t| t.id.clone()).collect(),
            );
        } else {
            self.pending_tracks.remove(&scope.id);
        }
    }

    // The desktop already participates in the separate desktop lifetime check.
    pub(super) fn len(&self) -> usize {
        self.connections
            .values()
            .filter(|p| !p.desktop() && p.grant.role != "revoked")
            .count()
    }

    fn register(
        &mut self,
        connection: u64,
        session_id: &str,
        identity: actors::Identity,
        doc: &Document,
    ) -> Outcome<Value> {
        let grant = Grant::from_identity(doc, &identity)?;
        require(
            (grant.role != "revoked" || identity.actor_id == actors::DESKTOP_ID)
                && !self.connections.contains_key(&connection),
        )?;
        let participant = Participant {
            actor_id: identity.actor_id,
            actor: identity.actor,
            session_id: session_id.to_owned(),
            client_id: format!("client_{:032x}", rand::random::<u128>()),
            grant,
        };
        let mut reply = participant.view(None);
        // The credential never enters a participant row, including the caller's own row.
        if let Some(credential) = identity.credential {
            reply["credential"] = Value::String(credential);
        }
        self.connections.insert(connection, participant);
        Ok(reply)
    }

    fn reconcile(&mut self, project: &Project) {
        let tracks: BTreeSet<_> = project.tracks.iter().map(|t| t.id.as_str()).collect();
        for participant in self.connections.values_mut() {
            let grant = &mut participant.grant;
            let scoped = !grant.global();
            grant.tracks.retain(|id| tracks.contains(id.as_str()));
            if grant.project_id.as_ref() != Some(&project.id) || (scoped && grant.global()) {
                // Never turn an exhausted scope into unrestricted access.
                if grant.role != "revoked" {
                    grant.role = "viewer";
                }
                grant.capabilities.clear();
                grant.tracks.clear();
                grant.project_id = None;
            }
        }
    }

    fn update(&mut self, actor_id: &str, grant: &Grant) -> Vec<u64> {
        if actor_id == actors::DESKTOP_ID {
            self.desktop_epoch = self.desktop_epoch.wrapping_add(1);
            self.desktop_policy = self.desktop_policy.wrapping_add(1);
        }
        let mut revoked = Vec::new();
        for (&connection, participant) in &mut self.connections {
            if participant.actor_id == actor_id {
                participant.grant = grant.clone();
                if grant.role == "revoked" {
                    revoked.push(connection);
                }
            }
        }
        revoked
    }
}

impl Session {
    // On attachment the document can already contain this project. Always
    // reconcile offline grants before admitting the first client.
    pub(super) fn reconcile_attached_participants(&mut self) {
        if self.managed_id().is_some()
            && let Some(project) = self.doc.project.as_ref()
        {
            let scope = self.participants.reconciliation_scope(project);
            let result = self.actor_reconcile(&scope);
            self.participants.reconciled(&scope, result);
        }
    }

    pub(super) fn reconcile_participants(&mut self, project: &Project) {
        if self.managed_id().is_none() {
            return;
        }
        if self
            .doc
            .project
            .as_ref()
            .is_some_and(|old| old.id != project.id)
        {
            self.participants.desktop_policy = self.participants.desktop_policy.wrapping_add(1);
        }
        // An ordinary edit with identical track IDs cannot invalidate a scope.
        // Avoid opening the credential store for every note or mixer change.
        if !self.participants.reconciliation_failed
            && self.doc.project.as_ref().is_some_and(|old| {
                old.id == project.id
                    && old
                        .tracks
                        .iter()
                        .map(|t| &t.id)
                        .eq(project.tracks.iter().map(|t| &t.id))
            })
        {
            return;
        }
        self.participants.reconcile(project);
        let scope = self.participants.reconciliation_scope(project);
        let result = self.actor_reconcile(&scope);
        self.participants.reconciled(&scope, result);
        if self.participants.reconciliation_failed
            || !self
                .desktop_connection
                .is_some_and(|id| self.desktop_media_access(id))
        {
            self.media_relink.invalidate();
        }
        self.recheck_audio_owner();
    }

    fn ensure_reconciled(&mut self) -> Outcome<()> {
        if self.participants.reconciliation_failed {
            self.reconcile_attached_participants();
        }
        require(!self.participants.reconciliation_failed)
    }

    pub(super) fn bind_session(
        &mut self,
        connection: u64,
        session_id: &str,
        actor: &str,
        credential: Option<&str>,
    ) -> Outcome<Value> {
        require(self.managed_id() == Some(session_id))?;
        self.ensure_reconciled()?;
        if self.participants.connections.contains_key(&connection) {
            return Err(("denied", "This connection is already bound.".into()));
        }
        let identity = self.actor_login(actor, credential, false)?;
        require(identity.actor_id != actors::DESKTOP_ID)?;
        let mut reply = self
            .participants
            .register(connection, session_id, identity, &self.doc)?;
        reply["project"] = json!(self.output_base());
        Ok(reply)
    }

    pub(super) fn register_desktop(&mut self, connection: u64, session_id: &str) -> Outcome<()> {
        require(
            self.managed_id() == Some(session_id) && self.desktop_connection == Some(connection),
        )?;
        self.ensure_reconciled()?;
        if let Some(existing) = self.participants.connections.get(&connection) {
            return require(existing.desktop() && existing.session_id == session_id);
        }
        let identity = self.actor_desktop()?;
        require(identity.actor_id == actors::DESKTOP_ID && identity.credential.is_none())?;
        self.participants
            .register(connection, session_id, identity, &self.doc)?;
        self.participants.desktop_epoch = self.participants.desktop_epoch.wrapping_add(1);
        Ok(())
    }

    /// Delayed work must still belong to the original desktop grant.
    pub(crate) fn draft_epoch(&self) -> Option<u64> {
        if self.managed.is_none() || self.package_path.is_none() {
            return Some(0);
        }
        if self.actor_id != actors::DESKTOP_ID
            || self.participant_actor(self.desktop_connection?)? != actors::DESKTOP_ID
        {
            return None;
        }
        Some(self.participants.desktop_epoch)
    }

    pub(super) fn editor_scope(&self) -> Option<EditorScope> {
        if self.draft_epoch()? == 0 || !self.private_view() {
            return None;
        }
        self.participants
            .editor_scope(self.desktop_connection?, self.managed_id()?, &self.doc)
    }

    pub(crate) fn draft_authority(&self) -> Option<u64> {
        let epoch = self.draft_epoch()?;
        if epoch == 0 {
            return Some(0);
        }
        let grant = &self.participant(self.desktop_connection?)?.grant;
        (grant.role == "owner"
            && grant.global()
            && OWNER_CAPABILITIES.iter().all(|key| grant.has(key)))
        .then_some(epoch)
    }

    fn participant(&self, connection: u64) -> Option<&Participant> {
        let participant = self.participants.connections.get(&connection)?;
        (!self.participants.reconciliation_failed
            && participant.grant.role != "revoked"
            && (!participant.desktop() || self.desktop_connection == Some(connection)))
        .then_some(participant)
    }

    pub(super) fn use_independent(&mut self, connection: u64, independent: bool) {
        if independent != self.participants.independent.contains(&connection) {
            self.media_relink.disconnect(connection);
        }
        if independent {
            self.participants.independent.insert(connection);
        } else {
            self.participants.independent.remove(&connection);
        }
    }

    pub(super) fn alone_in_shared_workspace(&self, connection: u64) -> bool {
        self.shares_workspace(connection)
            && !self
                .participants
                .connections
                .keys()
                .any(|&id| id != connection && self.shares_workspace(id))
    }

    pub(super) fn shares_workspace(&self, connection: u64) -> bool {
        self.participant(connection).is_some_and(|p| {
            !self.participants.independent.contains(&connection)
                && (p.desktop()
                    || matches!(p.grant.role, "owner" | "editor") && p.grant.has("edit"))
        })
    }

    pub(super) fn participant_actor(&self, connection: u64) -> Option<&str> {
        Some(&self.participant(connection)?.actor_id)
    }

    pub(super) fn participant_client_id(&self, connection: u64) -> Option<&str> {
        Some(&self.participant(connection)?.client_id)
    }

    pub(super) fn participant_connection(&self, client_id: &str) -> Outcome<u64> {
        self.participants
            .connections
            .keys()
            .copied()
            .find(|&connection| self.participant_client_id(connection) == Some(client_id))
            .ok_or_else(|| invalid("Unknown participant client."))
    }

    pub(super) fn has_capability(&self, connection: u64, capability: &str) -> bool {
        self.participant(connection)
            .is_some_and(|p| p.grant.has(capability))
    }

    fn participant_view(&self, connection: u64) -> Option<Value> {
        let participant = self.participants.connections.get(&connection)?;
        if participant.desktop() && self.desktop_connection != Some(connection) {
            return None;
        }
        let following = self
            .is_following(connection)
            .and_then(|id| self.participant_client_id(id));
        let mut row = participant.view(following);
        row["project"] = json!(self.output_base());
        Some(row)
    }

    pub(super) fn participants_view(&self, session_id: &str) -> Outcome<Value> {
        let rows: Vec<_> = self
            .participants
            .connections
            .keys()
            .filter_map(|&id| self.participant_view(id))
            .collect();
        let caller = self
            .connection
            .and_then(|id| self.participant_client_id(id));
        Ok(
            json!({"session_id":session_id, "project": self.output_base(), "client_id":caller, "participants":rows}),
        )
    }

    pub(super) fn set_participant(
        &mut self,
        actor_id: &str,
        role: &str,
        tracks: &[String],
        capabilities: Option<&[String]>,
    ) -> Outcome<Value> {
        let grant = Grant::new(&self.doc, role, tracks, capabilities)?;
        if let Some(connection) = self.connection {
            self.participant(connection)
                .ok_or_else(denied)?
                .grant
                .may_grant(&grant)?;
        }
        if self.doc.error.is_some() && !grant.capabilities.is_empty() {
            return Err(invalid("Fix the project before granting access."));
        }
        // Save first. A failed store update must leave every live grant unchanged.
        self.actor_save(actor_id, grant.role, tracks, capabilities)?;
        if actor_id == actors::DESKTOP_ID {
            // Grant updates run against the published document. The running
            // windows belong to the working copy, including unpublished devices.
            self.media_relink.invalidate();
            self.with_published_document(Self::expire_desktop_editors);
        }
        for connection in self.participants.update(actor_id, &grant) {
            // Keep the connection visible to managers, but release its selection
            // and all incoming follow edges immediately.
            self.forget_client_context(connection);
        }
        self.recheck_audio_owner();
        Ok(self
            .participants
            .connections
            .iter()
            .find(|(_, p)| p.actor_id == actor_id)
            .and_then(|(&id, _)| self.participant_view(id))
            .unwrap_or_else(|| {
                let mut row = grant.view(actor_id);
                row["session_id"] = json!(self.managed_id());
                row["project"] = json!(self.output_base());
                row
            }))
    }

    pub(super) fn drop_participant(&mut self, connection: u64) {
        if self.desktop_connection == Some(connection)
            && self.participants.connections.contains_key(&connection)
        {
            self.expire_desktop_editors();
        }
        self.media_relink.disconnect(connection);
        self.participants.independent.remove(&connection);
        if self.participants.connections.remove(&connection).is_some() {
            if self.input_owner == Some(connection) {
                self.recheck_audio_owner();
            }
            self.managed_participant_left();
        }
    }
}
