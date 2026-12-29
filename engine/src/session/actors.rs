//! Managed actor credentials are independent of display names, project text,
//! settings, and the ephemeral token used by the session manager.
use super::{Outcome, Project, Session, conflict, invalid, templates};
use crate::media::access;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs::File, path::Path};

#[path = "actors/store.rs"]
mod store;
#[cfg(test)]
#[path = "actors/tests.rs"]
mod tests;

pub(super) const DESKTOP_ID: &str = "desktop";

// Deliberately neither Debug nor Serialize. Only the private issuing reply
// may take the credential. Lookups and subsequent logins never return it.
pub(super) struct Identity {
    pub(super) actor_id: String,
    pub(super) actor: String,
    pub(super) credential: Option<String>,
    pub(super) role: String,
    pub(super) tracks: Vec<String>,
    pub(super) capabilities: Option<Vec<String>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    actor_id: String,
    actor: String,
    digest: Option<String>,
    role: String,
    tracks: Vec<String>,
    capabilities: Option<Vec<String>>,
}

fn denied() -> (&'static str, String) {
    ("denied", "Actor authentication failed.".into())
}

fn hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn digest(credential: &str) -> Outcome<String> {
    if !hex(credential, 64) {
        return Err(denied());
    }
    Ok(format!("{:x}", Sha256::digest(credential.as_bytes())))
}

fn display_name(name: &str) -> Outcome<&str> {
    let name = name.trim();
    if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
        return Err(invalid(
            "Specify a participant name of 1 to 256 bytes without control characters.",
        ));
    }
    Ok(name)
}

impl Record {
    fn managing_owner(&self) -> bool {
        self.role == "owner"
            && self.tracks.is_empty()
            && self
                .capabilities
                .as_ref()
                .is_none_or(|items| items.iter().any(|c| c == "manage"))
    }

    fn identity(&self) -> Identity {
        Identity {
            actor_id: self.actor_id.clone(),
            actor: self.actor.clone(),
            credential: None,
            role: self.role.clone(),
            tracks: self.tracks.clone(),
            capabilities: self.capabilities.clone(),
        }
    }

    fn reconcile(&mut self, tracks: &BTreeSet<&str>) -> bool {
        let before = self.tracks.len();
        self.tracks.retain(|id| tracks.contains(id.as_str()));
        if self.tracks.len() == before {
            return false;
        }
        // An empty scope would otherwise *expand* a grant to the whole project.
        if self.tracks.is_empty() && self.role != "revoked" {
            self.role = "viewer".into();
            self.capabilities = None;
        }
        true
    }
}

// Bind to the original archive or text file. Never follow a newly substituted
// link or use a package's private workspace as an authorization namespace.
fn scope(path: &Path, project_id: &str) -> Outcome<String> {
    templates::check_destination(path)?;
    for ancestor in path.ancestors() {
        let meta = ancestor.symlink_metadata().map_err(|_| conflict())?;
        if templates::linked(&meta) || (ancestor == path && !meta.is_file()) {
            return Err(conflict());
        }
    }
    let file = File::open(path).map_err(|_| conflict())?;
    access::check_published(&file, path).map_err(|_| conflict())?;
    let canonical = path.canonicalize().map_err(|_| conflict())?;
    access::check_handle(&file, &canonical).map_err(|_| conflict())?;
    #[cfg(all(windows, target_arch = "x86_64"))]
    let path_key = crate::identity::path_key(&canonical);
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    let path_key = Sha256::digest(canonical.as_os_str().as_encoded_bytes());
    let key = Sha256::new()
        .chain_update(b"Velto.Actors.v1")
        .chain_update(path_key)
        .chain_update(project_id.as_bytes())
        .finalize();
    Ok(format!("{key:x}"))
}

impl Session {
    fn actor_store(&self, project: &Project) -> Outcome<store::Store> {
        if self.managed.is_none() || self.lease.is_none() {
            return Err(denied());
        }
        // An unpersisted ID is intentionally valid only for this opening.
        store::Store::open(scope(self.output_base(), &project.id)?)
    }

    /// Only a trusted manager bootstrap after exclusive creation may set
    /// create_owner. An existing directory cannot be claimed a second time.
    pub(super) fn actor_login(
        &self,
        name: &str,
        credential: Option<&str>,
        create_owner: bool,
    ) -> Outcome<Identity> {
        let name = display_name(name)?;
        let project = self.project()?;
        if self.doc.error.is_some() {
            return Err(conflict());
        }
        let mut store = self.actor_store(project)?;
        if create_owner {
            if credential.is_some() || !store.records.is_empty() || !project.id_persisted {
                return Err(denied());
            }
            self.verify_source()?;
        }
        if let Some(credential) = credential {
            let key = digest(credential)?;
            if name.contains(credential) {
                return Err(denied());
            }
            let record = store
                .records
                .iter()
                .find(|r| r.digest.as_ref() == Some(&key) && r.role != "revoked")
                .ok_or_else(denied)?;
            let mut identity = record.identity();
            identity.actor = name.into();
            return Ok(identity);
        }
        store.check_enrollment()?;
        let credential = format!(
            "{:032x}{:032x}",
            rand::random::<u128>(),
            rand::random::<u128>()
        );
        let record = Record {
            actor_id: format!("actor_{:032x}", rand::random::<u128>()),
            actor: name.into(),
            digest: Some(digest(&credential)?),
            role: if create_owner { "owner" } else { "viewer" }.into(),
            tracks: Vec::new(),
            capabilities: None,
        };
        let mut identity = record.identity();
        store.records.push(record);
        store.save(self.output_base(), &project.id)?;
        identity.credential = Some(credential);
        Ok(identity)
    }

    /// Called only after the private desktop pipe has verified the local user.
    pub(super) fn actor_desktop(&self) -> Outcome<Identity> {
        let project = self.project()?;
        let mut store = self.actor_store(project)?;
        if let Some(record) = store.records.iter().find(|r| r.actor_id == DESKTOP_ID) {
            // The verified pipe proves identity even when that identity has
            // lost access. The participant gate must enforce the stored role.
            return Ok(record.identity());
        }
        // Only bootstrap a project without a managing owner. A headless
        // creator retains control even while disconnected.
        let role = if store.records.iter().any(Record::managing_owner) {
            "viewer"
        } else {
            "owner"
        };
        let record = Record {
            actor_id: DESKTOP_ID.into(),
            actor: "Desktop".into(),
            digest: None,
            role: role.into(),
            tracks: Vec::new(),
            capabilities: None,
        };
        let identity = record.identity();
        store.records.push(record);
        store.save(self.output_base(), &project.id)?;
        Ok(identity)
    }

    /// For management and author rechecks only. A lookup never authenticates
    /// the caller and includes revoked actors for audit purposes.
    pub(super) fn actor_lookup(&self, actor_id: &str) -> Outcome<Identity> {
        self.actor_store(self.project()?)?
            .records
            .iter()
            .find(|r| r.actor_id == actor_id)
            .map(Record::identity)
            .ok_or_else(|| invalid("Unknown participant."))
    }

    /// The participant gate validates the caller, role, capability subset and
    /// scope before persisting, then applies the change to every live socket.
    pub(super) fn actor_save(
        &self,
        actor_id: &str,
        role: &str,
        tracks: &[String],
        capabilities: Option<&[String]>,
    ) -> Outcome<()> {
        let project = self.project()?;
        let mut store = self.actor_store(project)?;
        // An existing project can have only anonymous viewers until the
        // verified desktop joins. A grant change cannot bootstrap ownership.
        if !store.records.iter().any(Record::managing_owner) {
            return Err(denied());
        }
        let record = store
            .records
            .iter_mut()
            .find(|r| r.actor_id == actor_id)
            .ok_or_else(|| invalid("Unknown participant."))?;
        record.role = role.into();
        record.tracks = tracks.to_vec();
        record.capabilities = capabilities.map(<[String]>::to_vec);
        if !store.records.iter().any(Record::managing_owner) {
            return Err(invalid(
                "Keep at least one owner with project-wide management access.",
            ));
        }
        store.save(self.output_base(), &project.id)
    }

    pub(super) fn actor_reconcile(&self, project: &Project) -> Outcome<()> {
        if self.managed.is_none() {
            return Ok(());
        }
        let mut store = self.actor_store(project)?;
        let tracks = project.tracks.iter().map(|t| t.id.as_str()).collect();
        let mut changed = false;
        for record in &mut store.records {
            changed |= record.reconcile(&tracks);
        }
        if changed {
            store.save(self.output_base(), &project.id)?;
        }
        Ok(())
    }
}
