//! Resolve only on the plan owner. Each graph gets a private routing copy.
use super::{Device, Hosts, PluginFormat, Project, shared::Endpoint};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

pub(crate) struct Plan {
    pub(crate) project: Project,
    pub(crate) endpoints: BTreeMap<(usize, usize), Endpoint>,
    pub(crate) silent: Vec<usize>,
    pub(crate) tail_frames: usize,
}

impl Hosts {
    pub(crate) fn reconcile_rate(&mut self, rate: u32) {
        let old = self.groups.len();
        self.groups.retain(|group| {
            if group.rate == rate {
                return true;
            }
            if let Some(fallback) = group.fallback(None) {
                self.failed.push(fallback)
            }
            false
        });
        if self.groups.len() != old {
            self.error = Some(super::HostError::Other(
                "Plugin sample rate changed. Request another launch.".into(),
            ));
        }
    }

    pub(super) fn plan(&self, p: &Project) -> Result<Option<Plan>, String> {
        if self.failed.is_empty() && !self.groups.iter().any(|g| !g.worker.infos.is_empty()) {
            return Ok(None);
        }
        let mut project = p.clone();
        let buses = super::Buses::resolve(p)?;
        let mut endpoints = BTreeMap::new();
        let mut silent = Vec::new();
        let mut tails: Vec<_> = p
            .tracks
            .iter()
            .map(|t| vec![0usize; t.inserts.len()])
            .collect();
        let mut budget = super::schedule::BUDGET;
        let lanes = p.curves.prepare_lanes()?;
        for failed in &self.failed {
            let Some(i) = project
                .tracks
                .iter()
                .position(|t| t.id == failed.chain.track)
            else {
                continue;
            };
            for (n, d) in failed.chain.devices.iter().enumerate() {
                let slot = project.tracks[i]
                    .inserts
                    .get_mut(d.position)
                    .ok_or("Missing failed plugin slot")?;
                slot.latency_frames = if n == 0 { failed.latency } else { 0 };
            }
            let first = failed
                .chain
                .devices
                .first()
                .ok_or("Missing failed plugin")?;
            tails[i][first.position] = failed.tail_frames;
            if failed.instrument {
                let layout = failed
                    .layouts
                    .first()
                    .ok_or("Missing failed instrument layout")?;
                check_instrument_track(p, i, first, layout.inputs)?;
                silent.push(i)
            }
        }
        for group in self.groups.iter().filter(|g| !g.worker.infos.is_empty()) {
            let i = project
                .tracks
                .iter()
                .position(|t| t.id == group.chain.track)
                .ok_or("Missing hosted track")?;
            let track = &mut project.tracks[i];
            let first = group.chain.devices[0].position;
            let info = &group.worker.infos[0];
            let instrument = info.instrument;
            let latency = group.latency(self.offline.is_some());
            if instrument {
                check_instrument_track(p, i, &group.chain.devices[0], info.audio_inputs)?;
            }
            for (device, info) in group.chain.devices.iter().zip(&group.worker.infos) {
                if !info.instrument
                    && p.instrument_parts
                        .iter()
                        .any(|part| part.instance == device.instance)
                {
                    return Err(format!(
                        "Plugin '{}' must be an instrument to receive instrument parts.",
                        device.instance
                    ));
                }
                let slot = track
                    .inserts
                    .get_mut(device.position)
                    .ok_or("Missing hosted slot")?;
                if slot.device.as_ref().is_none_or(|d| {
                    d.instance_id != device.instance
                        || d.format != device.format
                        || d.class_id != device.class_id
                        || d.bypassed
                }) {
                    return Err("Stale plugin placement".into());
                }
                tails[i][device.position] = info.tail_frames as usize;
                let requested = buses
                    .get(device.instance.as_str())
                    .cloned()
                    .unwrap_or_default();
                requested.check(&device.instance, info.audio_inputs, info.audio_outputs)?;
                if requested != device.buses || !requested.valid(group.chain.devices.len()) {
                    return Err(
                        "Plugin bus activation changed. Restart the affected device.".into(),
                    );
                }
                slot.latency_frames = if device.position == first {
                    latency.total_frames()
                } else {
                    0
                };
            }
            let mut endpoint = group.worker.map.endpoint(group.generation, instrument)?;
            endpoint.offline = self.offline.clone();
            endpoint.schedule =
                super::Schedule::prepare(p, group, latency.pipeline_frames, &lanes, &mut budget)?;
            endpoints.insert((i, first), endpoint);
        }
        let route = project.routing().map_err(|(_, e)| e)?;
        let mut incoming = vec![0usize; tails.len()];
        let mut keys: Vec<_> = p
            .tracks
            .iter()
            .map(|t| vec![0usize; t.inserts.len()])
            .collect();
        let mut tail_frames = 0;
        for &i in &route.order {
            // A key joins at its destination slot. An auxiliary return
            // leaves before later processors and cannot carry their tails.
            let mut end = incoming[i];
            for (tail, key) in tails[i].iter_mut().zip(&keys[i]) {
                end = end.max(*key).saturating_add(*tail);
                *tail = end;
            }
            for edge in route.edges[i].iter().filter(|e| e.enabled) {
                let end = edge.output_bus.map_or(end, |(slot, _)| tails[i][slot]);
                if let (Some(j), Some(slot)) = (edge.target, edge.sidechain) {
                    keys[j][slot] = keys[j][slot].max(end);
                } else if let Some(j) = edge.target {
                    incoming[j] = incoming[j].max(end)
                } else {
                    tail_frames = tail_frames.max(end)
                }
            }
        }
        Ok(Some(Plan {
            project,
            endpoints,
            silent,
            tail_frames,
        }))
    }

    pub(crate) fn prepare(&self, p: &Project, rate: u32) -> Result<Option<Plan>, String> {
        if self.groups.iter().any(|g| g.ready() && g.rate != rate) {
            return Err("Restart plugin hosts at the selected device sample rate".into());
        }
        self.plan(p)
    }
}

// Only a VST2 instrument with a main bus can consume audio alongside notes.
// A failed worker retains the same placement rules until it is removed.
fn check_instrument_track(
    p: &Project,
    index: usize,
    device: &Device,
    inputs: u32,
) -> Result<(), String> {
    if device.position != 0 {
        return Err("A plugin instrument must be the first insert on its track.".into());
    }
    if device.format == PluginFormat::Vst2 && inputs > 0 {
        return Ok(());
    }
    let track = &p.tracks[index];
    if track.clips.iter().any(|clip| clip.media.is_some()) {
        return Err(
            "Place media clips and instruments without audio inputs on separate tracks.".into(),
        );
    }
    if p.tracks.iter().any(|t| {
        t.output.as_ref() == Some(&track.id) || t.sends.iter().any(|s| s.target == track.id)
    }) {
        return Err("An instrument without audio inputs requires a source track.".into());
    }
    Ok(())
}
