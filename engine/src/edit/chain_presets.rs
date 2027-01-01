//! Capture a linear insert chain, then build one append-only edit against
//! another project. No source fragments, paths or execution grants are stored.
mod routes;

use super::{Text, code, find_track, key_map, parts, quoted, write_curves};
use crate::{
    model::{
        Project,
        chain_presets::{ChainLoad, ChainSummary},
        curves::{Curves, Target},
        identifier,
        key_map::KeyMap,
        network,
        plugins::{InstrumentPart, PluginDevice, PluginFormat, plugin_device_names},
        routing::{Insert, MAX_INSERT_FRAMES, MAX_INSERTS, SendRoute},
    },
    plugin_state::Index,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Chain {
    pub name: String,
    pub owner: String,
    pub slots: Vec<Insert>,
    pub states: Index,
    pub names: BTreeMap<String, String>,
    keys: BTreeMap<String, KeyMap>,
    pub parts: Vec<InstrumentPart>,
    pub output: Option<String>,
    pub sends: Vec<(String, SendRoute)>,
    pub parameters: Curves,
}

fn require_linear(source: &str, track: &str) -> Result<(), String> {
    if network::read(source)?
        .iter()
        .any(|network| network.source == track || network.nodes.iter().any(|node| node.id == track))
    {
        return Err("Choose a linear track outside a mixer network.".into());
    }
    Ok(())
}

impl Chain {
    pub(crate) fn capture(
        project: &Project,
        source: &str,
        states: &Index,
        track: &str,
        name: &str,
    ) -> Result<Self, String> {
        let owner = find_track(project, track)?;
        require_linear(source, track)?;
        let ids: HashSet<_> = owner
            .inserts
            .iter()
            .filter_map(|slot| Some(slot.device.as_ref()?.instance_id.as_str()))
            .collect();
        let mut instances: Vec<_> = project
            .curves
            .instances
            .iter()
            .filter(|item| {
                matches!(Target::parse(&item.target),
                Some(Target::Plugin { instance, .. }) if ids.contains(instance))
            })
            .cloned()
            .collect();
        // Keep links inside the chain editable. A driver on another track
        // contributes only the linked axis, never its target or any binding.
        let lanes: HashSet<_> = instances.iter().map(|i| i.id.clone()).collect();
        let mut sources = Vec::new();
        let mut used: HashSet<_> = project
            .curves
            .sources
            .iter()
            .map(|s| s.id.clone())
            .collect();
        let mut counter = 0;
        for lane in &mut instances {
            if lane
                .link
                .as_ref()
                .is_some_and(|link| !lanes.contains(&link.driver))
            {
                let stages = std::mem::take(&mut lane.chain);
                let mut shape = project.curves.effective_source(lane)?.into_owned();
                lane.chain = stages;
                lane.link = None;
                loop {
                    counter += 1;
                    shape.id = format!("axis_{counter}");
                    if used.insert(shape.id.clone()) {
                        break;
                    }
                }
                lane.source.clone_from(&shape.id);
                sources.push(shape);
            }
        }
        let selected: HashSet<_> = instances.iter().map(|i| i.source.as_str()).collect();
        sources.extend(
            project
                .curves
                .sources
                .iter()
                .filter(|s| selected.contains(s.id.as_str()))
                .cloned(),
        );
        let parameters = Curves {
            sources,
            instances,
            presets: Vec::new(),
        };
        let chain = Self {
            name: name.trim().into(),
            owner: track.into(),
            slots: owner.inserts.clone(),
            names: plugin_device_names(source)
                .into_iter()
                .filter(|(id, _)| ids.contains(id.as_str()))
                .collect(),
            states: states
                .iter()
                .filter(|(id, _)| ids.contains(id.as_str()))
                .map(|(id, state)| (id.clone(), state.clone()))
                .collect(),
            keys: owner.key_maps.instances.clone(),
            parts: project
                .instrument_parts
                .iter()
                .filter(|part| ids.contains(part.instance.as_str()))
                .cloned()
                .collect(),
            output: owner.output.clone(),
            sends: project
                .tracks
                .iter()
                .flat_map(|t| {
                    t.sends.iter().filter_map(move |send| {
                        (t.id == track
                            || send
                                .target
                                .split_once(':')
                                .is_some_and(|(id, _)| id == track))
                        .then(|| (t.id.clone(), send.clone()))
                    })
                })
                .collect(),
            parameters,
        };
        chain.validate()?;
        Ok(chain)
    }

    pub(crate) fn summary(&self, id: String) -> ChainSummary {
        ChainSummary {
            id,
            name: self.name.clone(),
            slots: self.slots.len(),
            states: self.states.len(),
            parameter_curves: self.parameters.instances.len(),
            sends: self.sends.len(),
        }
    }

    /// Library data has the same trust level as external project text. Only
    /// exact native references can cross projects, never an opaque adapter ID.
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty()
            || self.name.chars().count() > 64
            || self.name.chars().any(char::is_control)
            || self.name.contains(['\u{2028}', '\u{2029}'])
        {
            return Err("Use 1 to 64 printable characters for a chain name.".into());
        }
        if !identifier(&self.owner) || self.slots.len() > MAX_INSERTS {
            return Err("Invalid chain owner or insert count.".into());
        }
        let mut slots = HashSet::new();
        let mut ids = HashSet::new();
        for slot in &self.slots {
            if !identifier(&slot.id)
                || !slots.insert(&slot.id)
                || slot.latency_frames > MAX_INSERT_FRAMES
            {
                return Err("Invalid chain insert.".into());
            }
            let Some(device) = &slot.device else {
                continue;
            };
            let id = &device.instance_id;
            if !ids.insert(id.as_str())
                || PluginDevice::new(
                    device.format,
                    id.clone(),
                    &device.class_id,
                    device.fingerprint.as_deref(),
                    device.bypassed,
                )? != *device
            {
                return Err("Invalid or duplicate chain device.".into());
            }
            if let Some(state) = self.states.get(id)
                && (state.plugin != device.plugin_id()
                    || state.version != 1
                    || (device.format != PluginFormat::Vst3 && state.controller.is_some()))
            {
                return Err(format!("Incompatible saved state for device '{id}'."));
            }
        }
        if ids.is_empty() {
            return Err("Choose a track with at least one plug-in.".into());
        }
        for (id, name) in &self.names {
            if !ids.contains(id.as_str()) || name.len() > 256 || name.chars().any(char::is_control)
            {
                return Err("Invalid chain device name.".into());
            }
        }
        if self
            .states
            .keys()
            .chain(self.keys.keys())
            .any(|id| !ids.contains(id.as_str()))
        {
            return Err("Unexpected device data in this chain.".into());
        }
        for map in self.keys.values() {
            map.validate()?;
        }
        for part in &self.parts {
            parts::validate_fields(part)?;
            if !ids.contains(part.instance.as_str()) {
                return Err("Unknown instrument in this chain.".into());
            }
        }
        self.references()?;
        self.validate_parameters(&ids)
    }

    fn validate_parameters(&self, ids: &HashSet<&str>) -> Result<(), String> {
        let curves = &self.parameters;
        if !curves.presets.is_empty() {
            return Err("Only plug-in parameter lanes can be saved in a chain.".into());
        }
        let lanes: HashSet<_> = curves.instances.iter().map(|i| &i.id).collect();
        let mut sources = HashSet::new();
        for source in &curves.sources {
            source.validate()?;
            if !sources.insert(&source.id) {
                return Err("Duplicate parameter curve source.".into());
            }
        }
        if lanes.len() != curves.instances.len() {
            return Err("Duplicate parameter curve instance.".into());
        }
        for lane in &curves.instances {
            if !matches!(Target::parse(&lane.target),
                Some(Target::Plugin { instance, .. }) if ids.contains(instance))
                || !sources.contains(&lane.source)
                || lane.note_id.is_some()
                || lane.chain.iter().any(|stage| !identifier(&stage.id))
            {
                return Err("Invalid plug-in parameter lane.".into());
            }
            if lane
                .link
                .as_ref()
                .is_some_and(|link| !lanes.contains(&link.driver))
            {
                return Err("Unknown driver for a chain parameter curve.".into());
            }
        }
        Ok(())
    }
}

// One fresh namespace per destination revision and selection. Preview and
// commit use identical IDs. The parser also rejects collisions with existing IDs.
struct Ids<'a> {
    prefix: &'a str,
    next: usize,
}

impl Ids<'_> {
    fn fresh(&mut self) -> String {
        self.next += 1;
        format!("chain_{}_{}", self.prefix, self.next)
    }
}

type Remap = BTreeMap<String, String>;

pub(crate) struct Candidate {
    pub source: String,
    pub instances: Remap,
    pub slots: Remap,
}

impl Chain {
    pub(crate) fn candidate(
        &self,
        project: &Project,
        source: &str,
        load: &ChainLoad,
        prefix: &str,
        comment: impl Fn(&PluginDevice) -> Option<String>,
    ) -> Result<Candidate, String> {
        require_linear(source, &load.track)?;
        self.check_mappings(project, load)?;
        let track = find_track(project, &load.track)?;
        if track.inserts.len() + self.slots.len() > MAX_INSERTS {
            return Err("The combined chain exceeds the insert limit.".into());
        }
        if !self.parts.is_empty() && !track.inserts.is_empty() {
            return Err("A shared instrument requires an empty destination chain.".into());
        }
        let mut ids = Ids { prefix, next: 0 };
        let mut instances = Remap::new();
        let mut slots = Remap::new();
        let mut text = Text::new(source, project);
        let finish = text
            .lines
            .iter()
            .position(|line| code(line) == "finish")
            .unwrap();
        let end = text.end(track.line);
        let nl = text.newline;
        for slot in &self.slots {
            let name = ids.fresh();
            text.insert(
                end,
                format!("    insert {name} {}{nl}", slot.latency_frames),
            );
            slots.insert(slot.id.clone(), name.clone());
            let Some(original) = &slot.device else {
                continue;
            };
            let id = ids.fresh();
            instances.insert(original.instance_id.clone(), id.clone());
            let device = PluginDevice {
                instance_id: id.clone(),
                ..original.clone()
            };
            if let Some(label) = comment(&device) {
                text.insert(finish, format!("{label}{nl}"));
            }
            let mode = if device.bypassed { "bypass" } else { "on" };
            let hash = device.fingerprint.as_deref().unwrap_or("-");
            let class = if device.format == PluginFormat::Clap {
                quoted(&device.class_id)
            } else {
                device.class_id
            };
            text.insert(
                finish,
                format!(
                    "plugin_device {id} {} {name} {} {class} {hash} {mode}{nl}",
                    track.id,
                    device.format.key()
                ),
            );
            if let Some(state) = self.states.get(&original.instance_id) {
                text.insert(finish, format!("{}{nl}", state.declaration(&id)));
            }
            if let Some(map) = self.keys.get(&original.instance_id) {
                for key in &map.keys {
                    text.insert(finish, format!("{}{nl}", key_map::row(Some(&id), key)));
                }
            }
        }
        let mut returns = Remap::new();
        for original in &self.parts {
            let part = InstrumentPart {
                id: ids.fresh(),
                track: if original.track == self.owner {
                    track.id.clone()
                } else {
                    load.mappings[&original.track].clone()
                },
                instance: instances[&original.instance].clone(),
                ..original.clone()
            };
            if part.output > 1 {
                returns.insert(original.send_id(), part.send_id());
            }
            text.insert(finish, format!("{}{nl}", parts::declaration(&part)));
        }
        self.write_routes(&mut text, project, load, &slots, &returns, &mut ids)?;
        let curves = self.remap_parameters(&instances, &mut ids)?;
        let mut rows = String::new();
        write_curves(&mut rows, &curves);
        text.insert(finish, rows.replace('\n', nl));
        Ok(Candidate {
            source: text.finish(None).source,
            instances,
            slots,
        })
    }

    fn remap_parameters(&self, instances: &Remap, ids: &mut Ids<'_>) -> Result<Curves, String> {
        let mut curves = self.parameters.clone();
        let mut sources = Remap::new();
        let mut lanes = Remap::new();
        for source in &mut curves.sources {
            let id = ids.fresh();
            sources.insert(std::mem::replace(&mut source.id, id.clone()), id);
        }
        for lane in &mut curves.instances {
            let id = ids.fresh();
            lanes.insert(std::mem::replace(&mut lane.id, id.clone()), id);
        }
        for lane in &mut curves.instances {
            let Some(Target::Plugin {
                format,
                instance,
                param_id,
                ..
            }) = Target::parse(&lane.target)
            else {
                return Err("Invalid plug-in parameter target.".into());
            };
            lane.target = format!("plugin:{}:{}_{param_id}", instances[instance], format.key());
            lane.transform.id = ids.fresh();
            lane.source = sources[&lane.source].clone();
            if let Some(link) = &mut lane.link {
                link.driver = lanes[&link.driver].clone();
            }
        }
        Ok(curves)
    }
}
