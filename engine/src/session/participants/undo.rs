//! Global history and selective inverses must satisfy the current grant, even
//! if the caller had broader permissions when the change was recorded.
use super::*;
use crate::model::{Clip, Track};

fn same_clips(before: &[Clip], after: &[Clip]) -> bool {
    // Source row offsets may shift after an unrelated track gains a line.
    before.len() == after.len()
        && before.iter().zip(after).all(|(a, b)| {
            a.uid == b.uid
                && a.id == b.id
                && a.media == b.media
                && a.pattern == b.pattern
                && a.start == b.start
                && a.length == b.length
                && a.notes == b.notes
        })
}

fn same_track(a: &Track, b: &Track) -> bool {
    a.mix_uid == b.mix_uid
        && a.key_maps == b.key_maps
        && a.midi_chain == b.midi_chain
        && a.midi_channel == b.midi_channel
        && a.name == b.name
        && a.color == b.color
        && a.sound == b.sound
        && a.gain_db == b.gain_db
        && a.pan == b.pan
        && a.mute == b.mute
        && a.solo == b.solo
        && a.output == b.output
        && a.sends == b.sends
        && a.inserts == b.inserts
        && a.automation == b.automation
        && same_clips(&a.clips, &b.clips)
        && same_clips(&a.frozen_clips, &b.frozen_clips)
        && a.same_versions(b)
}

fn same_media(before: &Project, after: &Project) -> bool {
    before.media.len() == after.media.len()
        && before.media.iter().zip(&after.media).all(|(a, b)| {
            a.id == b.id
                && a.path == b.path
                && a.duration_seconds == b.duration_seconds
                && a.sample_rate == b.sample_rate
                && a.frames == b.frames
        })
}

impl Grant {
    pub(super) fn check_text_scope(&self, tracks: &BTreeSet<String>, global: bool) -> Outcome<()> {
        require(self.global() || (!global && tracks.is_subset(&self.tracks)))
    }

    pub(super) fn check_delta(&self, before: &Project, after: &Project) -> Outcome<()> {
        self.delta_scope().check_delta(before, after)
    }
}

impl DeltaScope<'_> {
    pub(super) fn check_delta(&self, before: &Project, after: &Project) -> Outcome<()> {
        let grant = self.grant;
        require(grant.project_id.as_ref() == Some(&before.id) && before.id == after.id)?;
        if !self.structure {
            require(
                before.id_persisted == after.id_persisted
                    && before.title == after.title
                    && before.tempo == after.tempo
                    && before.meter == after.meter
                    && before.bars == after.bars
                    && before.sections == after.sections
                    && before.mix_snapshots == after.mix_snapshots
                    && before.vcas.len() == after.vcas.len()
                    && before.vcas.iter().zip(&after.vcas).all(|(a, b)| {
                        a.id == b.id
                            && a.name == b.name
                            && a.tracks == b.tracks
                            && (grant.global()
                                || a.gain_db == b.gain_db
                                    && a.mute == b.mute
                                    && a.paused == b.paused
                                    && a.automation == b.automation)
                    })
                    && (before.modulation == after.modulation
                        || grant.global() && before.modulation.same_topology(&after.modulation))
                    && before.track_groups.len() == after.track_groups.len()
                    && before
                        .track_groups
                        .iter()
                        .zip(&after.track_groups)
                        .all(|(a, b)| a.same_definition(b))
                    && serde_json::to_vec(&before.time_map).map_err(|_| denied())?
                        == serde_json::to_vec(&after.time_map).map_err(|_| denied())?
                    && before
                        .tracks
                        .iter()
                        .map(|t| &t.id)
                        .eq(after.tracks.iter().map(|t| &t.id)),
            )?;
        }
        if before.parameter_macros != after.parameter_macros {
            for (project, other) in [(before, after), (after, before)] {
                for control in &project.parameter_macros {
                    let counterpart = other.parameter_macros.iter().find(|m| m.id == control.id);
                    if counterpart == Some(control) {
                        continue;
                    }
                    require(!control.uses_plugins() || self.plugins && grant.global())?;
                    if !self.structure {
                        require(counterpart.is_some_and(|m| {
                            m.name == control.name && m.targets == control.targets
                        }))?;
                        require(grant.global() || !control.targets.is_empty())?;
                        for target in &control.targets {
                            if !target.address.starts_with("plugin:") {
                                grant.parameter(project, &target.address)?;
                            }
                        }
                    }
                }
            }
        }
        if !same_media(before, after) {
            require(self.structure && self.files)?;
        }
        if !self.plugins {
            let instances = |t: &Track| !t.key_maps.instances.is_empty();
            require(
                before
                    .tracks
                    .iter()
                    .filter(|t| instances(t))
                    .map(|t| (&t.id, &t.key_maps.instances))
                    .eq(after
                        .tracks
                        .iter()
                        .filter(|t| instances(t))
                        .map(|t| (&t.id, &t.key_maps.instances))),
            )?;
        }
        if before.instrument_parts != after.instrument_parts
            || !before
                .plugin_devices()
                .map(|(t, _, slot, d)| (&t.id, &slot.id, d))
                .eq(after
                    .plugin_devices()
                    .map(|(t, _, slot, d)| (&t.id, &slot.id, d)))
        {
            require(self.structure && self.plugins)?;
        }
        if !self.structure {
            for (a, b) in before.tracks.iter().zip(&after.tracks) {
                if !grant.covers(&a.id) {
                    require(same_track(a, b))?;
                    continue;
                }
                require(
                    a.mix_uid == b.mix_uid
                        && a.output == b.output
                        && a.inserts == b.inserts
                        && a.sends.len() == b.sends.len()
                        && (grant.global() || a.solo == b.solo),
                )?;
                for (old, new) in a.sends.iter().zip(&b.sends) {
                    require(
                        old.id == new.id
                            && old.tap == new.tap
                            && old.target == new.target
                            && (old.gain_db == new.gain_db
                                || grant.covers(old.target.split(':').next().unwrap_or_default())),
                    )?;
                }
            }
        }
        self.check_curve_side(before, &before.curves, &after.curves)?;
        self.check_curve_side(after, &after.curves, &before.curves)
    }
}

impl Session {
    fn undo_participant(&self) -> Outcome<&Participant> {
        let connection = self
            .connection
            .or_else(|| self.contexts.connection())
            .ok_or_else(denied)?;
        let participant = self.participant(connection).ok_or_else(denied)?;
        participant.grant.may_restore()?;
        participant.grant.project(&self.doc)?;
        Ok(participant)
    }

    // Parsed values alone cannot reveal edits to equivalent spellings or
    // unplaced patterns. Changes also supplies the original text's owners.
    pub(in crate::session) fn check_undo_tracks(
        &self,
        tracks: &BTreeSet<String>,
        global: bool,
    ) -> Outcome<()> {
        if self.managed_id().is_none() {
            return Ok(());
        }
        self.undo_participant()?
            .grant
            .check_text_scope(tracks, global)
    }

    pub(in crate::session) fn check_undo_scope(
        &self,
        actor_id: &str,
        before: &Project,
        after: &Project,
    ) -> Outcome<()> {
        if self.managed_id().is_none() {
            return Ok(());
        }
        let participant = self.undo_participant()?;
        let grant = &participant.grant;
        require(
            participant.actor_id == actor_id
                || (self.package_path.is_none() && grant.has("manage")),
        )?;
        grant.check_delta(before, after)
    }

    pub(super) fn check_source_change(
        &self,
        connection: u64,
        grant: &Grant,
        command: &Command,
    ) -> Outcome<()> {
        use Command::*;
        let before = grant.project(&self.doc)?;
        let replacement;
        let text = match command {
            Undo { .. } => self.undo.last().map(|step| &step.source),
            Redo { .. } => self.redo.last().map(|step| &step.source),
            Apply { source, .. } => Some(source),
            Replace { from, to, .. } => {
                if from.is_empty() || !self.doc.source.contains(from) {
                    return Err(invalid("Specify a nonempty match in the project."));
                }
                replacement = self.doc.source.replacen(from, to, 1);
                Some(&replacement)
            }
            _ => return Err(denied()),
        }
        .ok_or_else(|| invalid("No history available."))?;
        // Checkpoints are separate from Project. Never let a text replacement
        // introduce state that was not authorized by the plug-in operation.
        let (after, states) =
            crate::format::parse_document(text, &self.temporary_id).map_err(invalid)?;
        if states != self.plugins.index {
            require(matches!(command, Undo { .. } | Redo { .. }) && grant.has("plugins"))?;
        }
        if self.package_path.is_some() && matches!(command, Undo { .. } | Redo { .. }) {
            self.check_draft_history(connection, before, &after)?;
            grant
                .delta_scope()
                .check_source_rows(before, &self.doc.source, &after, text)?;
        } else {
            grant.check_delta(before, &after)?;
        }
        Ok(())
    }
}
