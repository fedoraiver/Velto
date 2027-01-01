//! A mapping addresses a track or an insert, never its bus number. Preserve
//! the original auxiliary bus on both sides even when a slot is renamed.
use super::{Chain, ChainLoad, Ids, Project, Remap, Text, code, find_track, identifier};
use crate::model::{
    chain_presets::SKIP,
    routing::{Tap, input_bus_index},
};
use std::collections::BTreeMap;

fn inlet(address: &str) -> Result<(&str, &str), String> {
    let (endpoint, suffix) = match address.split_once(':') {
        Some((_, rest)) if rest.contains(':') => {
            let (endpoint, number) = address.rsplit_once(':').unwrap();
            input_bus_index(number)?;
            (endpoint, &address[endpoint.len()..])
        }
        _ => (address, ""),
    };
    if endpoint.split(':').count() > 2 || !endpoint.split(':').all(identifier) {
        return Err("Invalid chain send destination.".into());
    }
    Ok((endpoint, suffix))
}

impl Chain {
    pub(crate) fn references(&self) -> Result<BTreeMap<String, bool>, String> {
        let mut endpoints = BTreeMap::new();
        if let Some(output) = &self.output {
            if output == &self.owner || !identifier(output) {
                return Err("Invalid chain output.".into());
            }
            endpoints.insert(output.clone(), false);
        }
        for (from, send) in &self.sends {
            let (target, _) = inlet(&send.target)?;
            if !identifier(from) || !identifier(&send.id) || !(-90.0..=12.0).contains(&send.gain_db)
            {
                return Err("Invalid chain send.".into());
            }
            if from == &self.owner {
                if target.split(':').next() == Some(self.owner.as_str()) {
                    return Err("A chain cannot route to itself.".into());
                }
                if let Tap::Output { insert, .. } = &send.tap
                    && !self
                        .slots
                        .iter()
                        .any(|s| s.id == *insert && s.device.is_some())
                {
                    return Err("Unknown chain output insert.".into());
                }
                endpoints.insert(target.to_owned(), false);
            } else {
                let Some((track, insert)) = target.split_once(':') else {
                    return Err("Expected a sidechain send into this chain.".into());
                };
                if track != self.owner || !self.slots.iter().any(|s| s.id == insert) {
                    return Err("Unexpected send outside this chain.".into());
                }
                let key = match &send.tap {
                    Tap::Output { insert, .. } => format!("{from}:{insert}"),
                    _ => from.clone(),
                };
                endpoints.insert(key, false);
            }
        }
        for part in &self.parts {
            if part.track != self.owner {
                endpoints.insert(part.track.clone(), true);
            }
        }
        Ok(endpoints)
    }

    pub(super) fn check_mappings(&self, project: &Project, load: &ChainLoad) -> Result<(), String> {
        let references = self.references()?;
        if !references.keys().eq(load.mappings.keys()) {
            return Err("Map all external chain endpoints before applying.".into());
        }
        let mut tracks = BTreeMap::new();
        for (source, target) in &load.mappings {
            if target == SKIP && !references[source] {
                continue;
            }
            let (id, slot) = target
                .split_once(':')
                .map_or((target.as_str(), None), |(track, slot)| (track, Some(slot)));
            let track = find_track(project, id)?;
            if id == load.track
                || source.contains(':') != slot.is_some()
                || slot.is_some_and(|slot| !track.inserts.iter().any(|s| s.id == slot))
            {
                return Err(format!(
                    "Choose a compatible external destination for '{source}'."
                ));
            }
            let owner = source.split(':').next().unwrap();
            if tracks.insert(owner, id).is_some_and(|old| old != id) {
                return Err(format!("Map all inserts from '{owner}' to the same track."));
            }
        }
        Ok(())
    }

    pub(super) fn write_routes(
        &self,
        text: &mut Text<'_>,
        project: &Project,
        load: &ChainLoad,
        slots: &Remap,
        returns: &Remap,
        ids: &mut Ids<'_>,
    ) -> Result<(), String> {
        let track = find_track(project, &load.track)?;
        let nl = text.newline;
        if let Some(output) = self.output.as_ref().map(|id| &load.mappings[id])
            && output != SKIP
            && track.output.as_ref() != Some(output)
        {
            let end = text.end(track.line);
            let row = format!("output {output}");
            if let Some(i) = (track.line + 1..end)
                .rev()
                .find(|&i| code(text.lines[i]).split_whitespace().next() == Some("output"))
            {
                text.replace(i, &row);
            } else {
                text.insert(end, format!("    {row}{nl}"));
            }
        }
        for (from, send) in &self.sends {
            let (target, suffix) = inlet(&send.target)?;
            let mut tap = send.tap.clone();
            let (source, id, destination) = if from == &self.owner {
                let mapped = &load.mappings[target];
                if mapped == SKIP {
                    continue;
                }
                if let Tap::Output { insert, .. } = &mut tap {
                    *insert = slots[insert.as_str()].clone();
                }
                let id = returns
                    .get(&send.id)
                    .cloned()
                    .unwrap_or_else(|| ids.fresh());
                (track, id, format!("{mapped}{suffix}"))
            } else {
                let mapped = match &mut tap {
                    Tap::Output { insert, .. } => {
                        let endpoint = &load.mappings[&format!("{from}:{insert}")];
                        if endpoint == SKIP {
                            continue;
                        }
                        let (id, slot) = endpoint.split_once(':').unwrap();
                        *insert = slot.into();
                        id
                    }
                    _ => load.mappings[from].as_str(),
                };
                if mapped == SKIP {
                    continue;
                }
                let slot = &slots[target.split_once(':').unwrap().1];
                (
                    find_track(project, mapped)?,
                    ids.fresh(),
                    format!("{}:{slot}{suffix}", track.id),
                )
            };
            text.insert(
                text.end(source.line),
                format!(
                    "    send {id} {} {destination} {}{nl}",
                    tap.key(),
                    send.gain_db
                ),
            );
        }
        Ok(())
    }
}
