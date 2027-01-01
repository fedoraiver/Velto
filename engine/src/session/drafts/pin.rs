//! An opening already has an ID. Publication makes it durable without
//! attributing a header edit to a participant or adding a history step.
use super::*;
use history::Step;

pub(super) fn persisted(mut doc: Document, id: &str) -> Outcome<Document> {
    let project = doc.project.as_ref().ok_or_else(conflict)?;
    if doc.error.is_some() || project.id != id {
        return Err(conflict());
    }
    if !project.id_persisted {
        identity::set(&mut doc.source, id);
        let project = format::parse_with_id(&doc.source, id).map_err(invalid)?;
        if !project.id_persisted || project.id != id {
            return Err(conflict());
        }
        doc.project = Some(project);
    }
    Ok(doc)
}

// Each step owns its destination. Walk from the top so a former header-only
// step cannot displace the musical transaction immediately above it.
pub(super) fn remove_empty_steps(stack: &mut Vec<Step>, source: &str) {
    stack.reverse();
    stack.dedup_by(|a, b| a.source == b.source);
    stack.reverse();
    if stack.last().is_some_and(|s| s.source == source) {
        stack.pop();
    }
}

impl Session {
    pub(in crate::session) fn project_id_persisted(&self) -> bool {
        self.shared_workspace()
            .is_some_and(Workspace::project_id_persisted)
    }

    pub(super) fn unpinned_base(&self) -> bool {
        self.drafts
            .base
            .as_ref()
            .map_or(!self.project_id_persisted(), |base| {
                base.project.as_ref().is_some_and(|p| !p.id_persisted)
            })
    }

    // Until a parked checkout can adopt the new header, its old snapshots
    // cannot be published or checkpointed under the durable project ID.
    pub(super) fn check_draft_identity(&self) -> Outcome<()> {
        if self.project_id_persisted() && self.unpinned_base() {
            return Err(conflict());
        }
        Ok(())
    }

    // Only the header changed. Preserve the running session, selections,
    // prepared media and plug-in state, including on a parked checkout.
    fn install_identity(&mut self, next: Document, history: (Vec<Step>, Vec<Step>)) {
        self.watcher.saved(&next.source);
        self.retrospective.clear();
        self.doc = next;
        self.purge_preview = None;
        self.merges = Default::default();
        self.changes = Default::default();
        self.install_stacks(history);
    }

    pub(in crate::session) fn save_first_identity(
        &mut self,
        message: Option<&str>,
    ) -> Outcome<Value> {
        // An ID-less package can only take this opening's random ID, even
        // when the user has already applied a header in the working copy.
        let id = &self.temporary_id;
        let mut next = persisted(self.doc.clone(), id)?;
        if next.source != self.doc.source {
            if self.take.is_some() || self.recordings.is_recording() {
                return Err((
                    "busy",
                    "Finish recording before saving the project ID.".into(),
                ));
            }
            next.revision = next.revision.checked_add(1).ok_or_else(conflict)?;
        }
        let history = self.rebase_stacks(&next)?;
        let workspace = self.workspace.as_mut().ok_or_else(conflict)?;
        workspace.bind_project_id(id);
        let (before, after) = workspace
            .preview_identity(&self.doc.source, &next.source, id)
            .map_err(changed)?;
        let pending = self.prepare_version(&before, &after, None, message)?;
        self.workspace
            .as_mut()
            .ok_or_else(conflict)?
            .save_identity_previewed(&self.doc.source, &next.source, id, &after)
            .map_err(changed)?;
        self.install_identity(next, history);
        Ok(self.complete_version(pending))
    }

    // Other workspaces still own their edits and comparison bases. Advance
    // just the identity, even if a later text merge will have conflicts.
    pub(super) fn pin_parked_view(&mut self) -> Outcome<()> {
        if !self.project_id_persisted() || !self.unpinned_base() || self.drafts.adopt {
            return Ok(());
        }
        self.drafts.retained = None;
        self.verify_source()?;
        let head = self.drafts.head.as_ref().ok_or_else(denied)?;
        let id = &head.document.project.as_ref().ok_or_else(conflict)?.id;
        let mut base = persisted(self.drafts.base.clone().ok_or_else(conflict)?, id)?;
        let mut next = persisted(self.doc.clone(), id)?;
        next.revision = next.revision.checked_add(1).ok_or_else(conflict)?;
        let history = self.rebase_stacks(&next)?;
        let workspace = self.workspace.as_mut().ok_or_else(conflict)?;
        workspace
            .refresh_draft_origin(&head.workspace)
            .map_err(changed)?;
        workspace
            .pin_draft_identity(&self.doc.source, &next.source, id)
            .map_err(changed)?;
        if base.source == head.document.source && workspace.can_rebase_resources(&head.workspace) {
            base.revision = head.document.revision;
        }
        self.drafts.seen = Some(head.document.revision);
        let same = next.source == base.source;
        self.drafts.base = Some(base);
        self.install_identity(next, history);
        if same && !self.drafts.isolated && self.only_history_resources() {
            self.package_dirty = false;
            self.drafts.pending = Default::default();
        }
        if self.package_dirty
            || self.drafts.stored
            || !self.undo.is_empty()
            || !self.redo.is_empty()
        {
            self.checkpoint_workspace(false);
        }
        Ok(())
    }

    pub(super) fn pin_parked_views(&mut self, previous: &str) {
        // The package is durable. Keep a failed checkout for a later retry,
        // including its previous recovery journal until the replacement exists.
        if let Err((_, reason)) = self.pin_parked_view() {
            self.package_error = Some(reason);
        } else if (self.drafts.retained == Some(self.doc.revision) || self.drafts.adopt)
            && let Err((_, reason)) =
                self.drafts
                    .policy
                    .location()
                    .remove(self.output_base(), previous, "local_shared")
        {
            self.package_error = Some(reason);
        }
        let mut views = std::mem::take(&mut self.drafts.head.as_mut().unwrap().views);
        for view in views.values_mut() {
            swap(&mut self.drafts.head, &mut view.drafts.head);
            if let Err((_, reason)) = view.pin_parked_view() {
                view.package_error = Some(reason);
            }
            swap(&mut self.drafts.head, &mut view.drafts.head);
        }
        self.drafts.head.as_mut().unwrap().views = views;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "p_open";

    fn text(gain: i32, pinned: bool) -> String {
        let header = if pinned {
            "velto 1 id p_open"
        } else {
            "velto 1"
        };
        format!(
            "// intro\r\n  {header}  // header\r\ntitle \"Test\"\r\n\
             tempo 120\r\nmeter 4/4\r\nbars 4\r\n\
             track a \"A\"\r\n  gain {gain}\r\nend\r\n\
             track b \"B\"\r\n  gain -9\r\nend\r\nfinish"
        )
    }

    fn passive(source: &str) -> Session {
        let mut session = Session::empty(
            PathBuf::from("project.velto"),
            SettingsStore::passive(PathBuf::new()),
            Watcher::passive(),
        );
        session.temporary_id = ID.into();
        session.doc.source = source.into();
        session.doc.project = Some(format::parse_with_id(source, ID).unwrap());
        session
    }

    fn step(id: u64, source: String) -> Step {
        Step {
            id,
            actor_id: format!("actor_{id}"),
            name: format!("edit {id}"),
            source,
            ..Default::default()
        }
    }

    #[test]
    fn pinning_preserves_both_stacks_at_every_manual_identity_boundary() {
        let states = [
            text(-8, false),
            text(-6, false),
            text(-6, true),
            text(-4, true),
        ];
        for cursor in 0..states.len() {
            let mut s = passive(&states[cursor]);
            s.undo = (0..cursor)
                .map(|i| step(i as u64 + 1, states[i].clone()))
                .collect();
            s.redo = (cursor + 1..states.len())
                .rev()
                .map(|i| step(i as u64, states[i].clone()))
                .collect();
            let next = persisted(s.doc.clone(), ID).unwrap();
            let (undo, redo) = s.rebase_stacks(&next).unwrap();
            let mut expected_undo = vec![step(1, text(-8, true)), step(3, text(-6, true))];
            expected_undo.retain(|s| s.id <= cursor as u64);
            let mut expected_redo = vec![step(3, text(-4, true)), step(1, text(-6, true))];
            expected_redo.retain(|s| s.id > cursor as u64);
            assert_eq!(undo, expected_undo);
            assert_eq!(redo, expected_redo);
            assert_eq!(s.doc.source, states[cursor]);
            assert_eq!(s.undo.len() + s.redo.len(), 3);
        }
    }

    #[test]
    fn pinning_rebases_music_without_overwriting_a_foreign_header() {
        let mut s = passive(&text(-6, false));
        s.undo.push(step(1, text(-8, false)));
        let shared = s
            .parse_view(text(-6, true).replace("gain -9", "gain -5"), 7)
            .unwrap();
        let (undo, _) = s.rebase_stacks(&shared).unwrap();
        assert_eq!(
            undo,
            [step(1, text(-8, true).replace("gain -9", "gain -5"))]
        );
        let foreign = text(-4, true).replace(ID, "p_other");
        s.redo.push(step(2, foreign.clone()));
        assert!(s.rebase_stacks(&shared).is_err());
        assert_eq!(s.undo, [step(1, text(-8, false))]);
        assert_eq!(s.redo, [step(2, foreign)]);
        assert!(!s.project().unwrap().id_persisted);
    }
}
