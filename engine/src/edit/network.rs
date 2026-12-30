//! A network owns the source's main output, its optional first instrument
//! and the generated strips. The ordinary project graph executes all of them.
mod write;

use super::{Edit, Text, find_track};
use crate::model::{
    Project,
    network::{self, Kind, Network, PlannedTrack},
    plugins::PluginDevice,
    routing::Tap,
};
use std::collections::{HashMap, HashSet};

fn same_processor(a: &PluginDevice, b: &PluginDevice) -> bool {
    a.instance_id == b.instance_id
        && a.format == b.format
        && a.class_id == b.class_id
        && a.fingerprint == b.fingerprint
}

pub(crate) fn validate_networks(project: &Project, source: &str) -> Result<(), String> {
    let networks = network::read(source)?;
    check_layout(project, &networks)
}

fn check_layout(project: &Project, networks: &[Network]) -> Result<(), String> {
    if networks.is_empty() {
        return Ok(());
    }
    let tracks: HashMap<_, _> = project.tracks.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut owners = HashMap::new();
    let mut instruments = HashMap::new();
    for net in networks {
        for node in &net.nodes {
            if node.kind == Kind::Instrument {
                if tracks.contains_key(node.id.as_str()) {
                    return Err(format!("Instrument ID '{}' is already a track.", node.id));
                }
                instruments.insert(net.source.as_str(), node.id.as_str());
            } else {
                owners.insert(node.id.as_str(), net.source.as_str());
            }
        }
        for row in net.plan()? {
            let track = tracks
                .get(row.id.as_str())
                .ok_or_else(|| format!("Network '{}' needs track '{}'.", net.id, row.id))?;
            let source = row.id == net.source;
            // Send levels, strip controls, bypass and latency are editable
            // without changing the identity of a port or a processor.
            let slots_match = row.inserts.iter().zip(&track.inserts).all(|(a, b)| {
                a.id == b.id
                    && a.device
                        .as_ref()
                        .zip(b.device.as_ref())
                        .is_some_and(|(a, b)| same_processor(a, b))
            });
            if track.output != row.output
                || track.inserts.len() < row.inserts.len()
                || !slots_match
                || (!source
                    && (track.inserts.len() != row.inserts.len()
                        || track.sends.len() != row.sends.len()
                        || !row.sends.iter().all(|a| {
                            track
                                .sends
                                .iter()
                                .any(|b| a.id == b.id && a.tap == b.tap && a.target == b.target)
                        })))
            {
                return Err(format!(
                    "Track '{}' no longer matches network '{}'. Use edit_network to change its routes or devices.",
                    row.id, net.id
                ));
            }
            if source && !row.inserts.is_empty() && track.clips.iter().any(|c| c.media.is_some()) {
                return Err("Place media clips and plugin instruments on separate tracks.".into());
            }
        }
    }
    // Outgoing routes on generated strips were checked above. Only the
    // declared source may feed them from outside, through its main output.
    for track in &project.tracks {
        if track
            .output
            .as_deref()
            .is_some_and(|to| instruments.contains_key(to))
            || track.sends.iter().any(|s| {
                let mut parts = s.target.split(':');
                let target = parts.next().unwrap_or_default();
                instruments
                    .get(target)
                    .is_some_and(|&slot| parts.next().is_none_or(|insert| insert == slot))
                    || matches!(&s.tap, Tap::Output { insert, .. }
                    if instruments.get(track.id.as_str()).copied() == Some(insert.as_str()))
            })
        {
            return Err("A network instrument requires a source without incoming audio or extra instrument routes.".into());
        }
        if owners.contains_key(track.id.as_str()) {
            continue;
        }
        if track
            .output
            .as_deref()
            .and_then(|id| owners.get(id))
            .is_some_and(|owner| *owner != track.id.as_str())
            || track.sends.iter().any(|s| {
                let target = s.target.split(':').next().unwrap_or_default();
                owners.contains_key(target)
            })
        {
            return Err(format!(
                "Track '{}' connects to an internal network port.",
                track.id
            ));
        }
    }
    Ok(())
}

fn check_edit(
    project: &Project,
    previous: Option<&Network>,
    next: &Network,
    states: &HashSet<&str>,
) -> Result<(), String> {
    let source = find_track(project, &next.source)?;
    if let Some(id) = &next.target {
        find_track(project, id)?;
    }
    if let Some(old) = previous {
        if old.source != next.source || (next.nodes.is_empty() && old.target != next.target) {
            return Err("Keep the network source and use its current target for removal.".into());
        }
    } else if next.nodes.is_empty() {
        return Err(format!("Unknown network '{}'.", next.id));
    }
    if !source.frozen_clips.is_empty() {
        return Err("Thaw the source before editing its network.".into());
    }
    let occupied: HashSet<_> = project
        .tracks
        .iter()
        .flat_map(|t| {
            std::iter::once(t.id.as_str()).chain(
                t.all_clips()
                    .filter_map(|c| c.uid.split_once(':').map(|p| p.0)),
            )
        })
        .collect();
    let placed: HashSet<_> = project
        .plugin_devices()
        .map(|(_, _, _, d)| d.instance_id.as_str())
        .collect();
    let old_nodes = previous.map_or(&[][..], |net| net.nodes.as_slice());
    for node in &next.nodes {
        let old = old_nodes.iter().find(|n| n.id == node.id);
        if old.is_some_and(|n| n.kind != node.kind) {
            return Err("Use a new node ID to change the node kind.".into());
        }
        if old.is_none() && occupied.contains(node.id.as_str()) {
            return Err(format!("Track ID '{}' is already in use.", node.id));
        }
        if node.kind == Kind::Instrument
            && old.is_none()
            && !old_nodes.iter().any(|n| n.kind == Kind::Instrument)
            && (source.inserts.first().is_some_and(|s| s.device.is_some())
                || project
                    .instrument_parts
                    .iter()
                    .any(|p| p.track == source.id))
        {
            return Err("The source already has a first-slot device or an instrument part.".into());
        }
        if let Some(device) = &node.device {
            let id = device.instance_id.as_str();
            if !old
                .and_then(|n| n.device.as_ref())
                .is_some_and(|d| same_processor(d, device))
                && (placed.contains(id) || states.contains(id))
            {
                return Err(format!(
                    "Plugin instance '{id}' already has a placement or checkpoint. Use a fresh instance ID."
                ));
            }
        }
    }
    Ok(())
}

pub fn edit_network(project: &Project, source: &str, network: Network) -> Result<Edit, String> {
    let plan = network.plan()?;
    let networks = network::read(source)?;
    check_layout(project, &networks)?;
    let index = networks.iter().position(|n| n.id == network.id);
    let previous = index.map(|i| &networks[i]);
    let mut text = Text::new(source, project);
    let rows = write::Rows::scan(&text, index)?;
    check_edit(project, previous, &network, &rows.states)?;
    if previous == Some(&network) {
        return Ok(text.finish(None));
    }
    rows.apply(&mut text, project, previous, &network, &plan)?;
    let edit = text.finish(None);
    // Resolve all references and the complete physical routing graph together.
    // This catches cycles and delay limits across network boundaries as well as
    // dangling keys, parts, automation and sidechains before returning an edit.
    crate::format::parse_with_id(&edit.source, &project.id)?;
    Ok(edit)
}

#[cfg(test)]
mod tests;
