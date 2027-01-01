//! Recheck a preview against the destination, local catalog and immutable
//! library. Only the ordinary device save publishes a project/history step.
#[path = "chain_presets/library.rs"]
mod library;
#[cfg(test)]
#[path = "chain_presets/tests.rs"]
mod tests;

use super::{Change, Outcome, Session, Value, format, invalid, io_error, json};
use crate::{
    ara_archive,
    edit::chain_presets::{Candidate, Chain},
    model::chain_presets::{ChainLoad, ChainPreview, ChainRouting, SKIP, SlotPreview},
    plugin_state::referenced_resources,
};
use library::{Library, digest};
use std::collections::HashSet;

impl Session {
    fn check_chain_ownership(&self, chain: &Chain) -> Outcome<()> {
        let archives: HashSet<_> = ara_archive::bindings(self.project()?)
            .filter_map(|binding| binding.archive_digest.as_deref())
            .collect();
        let mut remaining = 256 * 1024 * 1024_usize;
        for key in referenced_resources(&chain.states) {
            if archives.contains(key.digest()) {
                return Err(invalid("ARA documents cannot be used as chain state."));
            }
            remaining = remaining
                .checked_sub(key.len())
                .ok_or_else(|| invalid("Chain state exceeds 256 MiB."))?;
        }
        Ok(())
    }

    fn chain_slots(&self, chain: &Chain) -> Vec<SlotPreview> {
        chain
            .slots
            .iter()
            .map(|slot| {
                let state = slot
                    .device
                    .as_ref()
                    .and_then(|d| chain.states.get(&d.instance_id));
                let evidence = slot.device.as_ref().map(|d| {
                    self.discovery
                        .processor_status(d.format, &d.class_id, d.fingerprint.as_deref())
                        .diagnostics(d, state, None, None)
                });
                let field = |key: &str| evidence.as_ref()?.get(key)?.as_str().map(str::to_owned);
                SlotPreview {
                    slot: slot.id.clone(),
                    name: slot
                        .device
                        .as_ref()
                        .and_then(|d| chain.names.get(&d.instance_id))
                        .cloned(),
                    latency_frames: slot.latency_frames,
                    device: slot.device.clone(),
                    state_version: state.map(|s| s.version),
                    pinned_module: field("pinned_module"),
                    class_fingerprint: field("class_fingerprint"),
                }
            })
            .collect()
    }

    fn chain_candidate(
        &self,
        chain: &Chain,
        load: &ChainLoad,
        prefix: &str,
    ) -> Outcome<(Candidate, ChainRouting)> {
        let project = self.project()?;
        let affected = |id: &str| {
            id == load.track
                || load
                    .mappings
                    .values()
                    .any(|dest| dest != SKIP && dest.split(':').next() == Some(id))
        };
        if self.hosts.busy()
            || project.plugin_devices().any(|(track, _, _, device)| {
                affected(&track.id) && self.hosts.running(&device.instance_id)
            })
        {
            return Err(invalid(
                "Stop affected plug-ins before changing the chain or routing.",
            ));
        }
        let candidate = chain
            .candidate(project, &self.doc.source, load, prefix, |device| {
                self.discovery.device_comment(device)
            })
            .map_err(invalid)?;
        if candidate.instances.values().any(|id| {
            self.plugins.index.contains_key(id)
                || project
                    .plugin_devices()
                    .any(|(_, _, _, d)| d.instance_id == *id)
                || candidate.instances.contains_key(id)
        }) {
            return Err(invalid("Could not allocate fresh chain instance IDs."));
        }
        let (after, states) =
            format::parse_document(&candidate.source, &self.temporary_id).map_err(invalid)?;
        if !chain.parameters.sources.is_empty() {
            let retained = self.retained_curve_ids()?;
            if after
                .curves
                .sources
                .iter()
                .skip(project.curves.sources.len())
                .any(|s| retained.contains(&s.id))
            {
                return Err(invalid(
                    "A chain curve would reuse an existing resource ID.",
                ));
            }
        }
        self.check_device_change(&after, &states, &Change::Device)?;
        self.hosts.check_buses(&after).map_err(invalid)?;
        self.check_package_media(&after)?;
        let mut resolved = ChainRouting {
            output: None,
            sends: Vec::new(),
        };
        for (before, next) in project.tracks.iter().zip(&after.tracks) {
            if next.id == load.track {
                resolved.output.clone_from(&next.output);
            }
            for send in next.sends.iter().skip(before.sends.len()) {
                resolved.sends.push((next.id.clone(), send.clone()));
            }
        }
        Ok((candidate, resolved))
    }

    pub(super) fn load_chain_preset(
        &mut self,
        mut load: ChainLoad,
        preview: bool,
    ) -> Outcome<Value> {
        self.check_plugin_revision(load.revision)?;
        let expected = load.confirmation.take();
        if preview == expected.is_some() {
            return Err(invalid(
                "Only apply takes a confirmation from preview_chain_preset.",
            ));
        }
        let library = Library::new(self.settings.path())?;
        let chain = library.read(&load.preset)?;
        self.check_chain_ownership(&chain)?;
        library.verify(&load.preset, &chain)?;
        let slots = self.chain_slots(&chain);
        let references = chain.references().map_err(invalid)?;
        let missing = slots.iter().any(SlotPreview::needs_acknowledgement);
        // The private session ID prevents another checkout with identical
        // project text from inheriting a preview or reusing generated IDs.
        let seed = digest(
            &serde_json::to_vec(&(&self.temporary_id, &load, &slots))
                .map_err(|e| invalid(e.to_string()))?,
        );
        let candidate = self.chain_candidate(&chain, &load, &seed[..24]);
        self.verify_source()?;
        let mut problem = None;
        let mut confirmation = None;
        match &candidate {
            Ok(_) if missing && !load.allow_missing => {
                problem =
                    Some("Confirm offline placeholders for missing or unverified plug-ins.".into());
            }
            Ok((edit, _)) => {
                confirmation = Some(digest(format!("{seed}\n{}", edit.source).as_bytes()));
            }
            Err(("invalid", reason)) if preview => problem = Some(reason.clone()),
            Err(error) => return Err(error.clone()),
        }
        if preview {
            let selection = json!(load);
            let result = ChainPreview {
                revision: load.revision,
                track: load.track,
                preset: load.preset,
                owner: chain.owner,
                slots,
                output: chain.output,
                sends: chain.sends,
                parts: chain.parts,
                references,
                resolved: candidate.as_ref().ok().map(|(_, routes)| routes.clone()),
                parameter_curves: chain.parameters.instances.len(),
                problem,
                confirmation,
            };
            let mut reply = json!(result);
            reply["selection"] = selection;
            reply["preview"] = true.into();
            reply["changed"] = false.into();
            if let Ok((edit, _)) = candidate {
                reply["instances"] = json!(edit.instances);
                reply["slot_ids"] = json!(edit.slots);
            }
            return Ok(reply);
        }
        if let Some(reason) = problem {
            return Err(invalid(reason));
        }
        if expected != confirmation {
            return Err((
                "conflict",
                "Chain preview changed. Preview the mappings again.".into(),
            ));
        }
        let (edit, _) = candidate?;
        library.publish(self, &load.preset, &chain)?;
        self.check_plugin_revision(load.revision)?;
        self.save(edit.source, Change::Device)?;
        self.state.can_undo = !self.undo.is_empty();
        self.state.can_redo = !self.redo.is_empty();
        Ok(json!({
            "revision":self.doc.revision, "track":load.track, "preset":load.preset,
            "preview":false, "changed":true, "instances":edit.instances, "slot_ids":edit.slots,
            "status":self.state
        }))
    }
}
