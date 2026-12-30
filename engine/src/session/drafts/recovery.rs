use super::*;
use crate::package_workspace::recovery::Recovery;

impl Session {
    pub(crate) fn set_recovery(&mut self, recovery: Option<Recovery>) {
        self.recovery = recovery;
    }

    pub(in crate::session) fn recovery_offer(&self) -> Option<Value> {
        let recovery = self.recovery.as_ref()?;
        let connection = self.connection?;
        if !self.private_view()
            || self.desktop_connection != Some(connection)
            || self.participant_actor(connection) != Some(actors::DESKTOP_ID)
            || !["edit", "manage", "files"]
                .iter()
                .all(|name| self.has_capability(connection, name))
        {
            return None;
        }
        let identity = self.actor_lookup(actors::DESKTOP_ID).ok()?;
        if identity.role != "owner" || !identity.tracks.is_empty() {
            return None;
        }
        let mut offer = recovery.summary();
        if self.package_dirty {
            offer["can_restore"] = json!(false);
        }
        Some(offer)
    }

    pub(in crate::session) fn resolve_workspace_recovery(
        &mut self,
        revision: u64,
        id: &str,
        action: &str,
    ) -> Outcome<Value> {
        self.require_private_view()?;
        self.check(revision)?;
        let offer = self.recovery_offer().ok_or_else(denied)?;
        if offer["id"] != id {
            return Err(conflict());
        }
        self.head()?.workspace.verify_original().map_err(changed)?;
        let prepared = match action {
            "restore" => {
                if offer["can_restore"] != true
                    || self.take.is_some()
                    || self.recordings.is_recording()
                {
                    return Err(conflict());
                }
                let (source, entries) = self
                    .recovery
                    .as_ref()
                    .ok_or_else(conflict)?
                    .candidate()
                    .map_err(changed)?;
                let next =
                    self.parse_view(source, revision.checked_add(1).ok_or_else(conflict)?)?;
                let mut checkout = self.fork_current()?;
                checkout
                    .restore_draft(&next.source, &entries)
                    .map_err(changed)?;
                Some((checkout, next, self.shared_document().clone()))
            }
            "discard" => None,
            _ => return Err(invalid("Choose restore or discard.")),
        };
        // Never give an unverified legacy directory the authority to replace
        // the package. Retain the complete original even for an explicit discard.
        let path = self
            .recovery
            .as_mut()
            .ok_or_else(conflict)?
            .preserve()
            .map_err(changed)?;
        self.recovery = None;
        if let Some((checkout, doc, base)) = prepared {
            self.switch_checkout(checkout, doc, base, true)?;
            self.drafts.isolated = true;
        }
        Ok(json!({"revision":self.doc.revision,"preserved_path":path}))
    }
}
