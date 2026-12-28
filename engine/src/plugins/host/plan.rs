//! Resolve only on the plan owner. Each graph gets a private routing copy.
use super::{Hosts, Project, shared::Endpoint};
use std::collections::BTreeMap;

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
            if let Some(fallback) = group.fallback() {
                self.failed.push(fallback)
            }
            false
        });
        if self.groups.len() != old {
            self.error = Some("VST3 sample rate changed. Request another launch.".into());
        }
    }

    pub(super) fn plan(&self, p: &Project) -> Result<Option<Plan>, String> {
        if self.failed.is_empty() && !self.groups.iter().any(|g| !g.worker.infos.is_empty()) {
            return Ok(None);
        }
        let mut project = p.clone();
        let mut endpoints = BTreeMap::new();
        let mut silent = Vec::new();
        let mut tails = vec![0usize; p.tracks.len()];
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
                project.tracks[i].inserts[d.position].latency_frames =
                    if n == 0 { failed.latency } else { 0 };
            }
            if failed.instrument {
                check_instrument_track(&project.tracks[i])?;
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
            let instrument = group.worker.infos[0].instrument;
            let latency = if self.offline.is_some() {
                group.native_latency()
            } else {
                group.latency()
            };
            for info in &group.worker.infos {
                tails[i] = tails[i].saturating_add(info.tail_frames as usize);
            }
            if instrument {
                check_instrument_track(track)?;
            }
            if instrument
                && (first != 0
                    || p.tracks.iter().any(|t| {
                        t.output.as_ref() == Some(&track.id)
                            || t.sends.iter().any(|s| s.target == track.id)
                    }))
            {
                return Err("A VST3 instrument must be the first insert on a source track".into());
            }
            for device in &group.chain.devices {
                let slot = track
                    .inserts
                    .get_mut(device.position)
                    .ok_or("Missing hosted slot")?;
                if slot
                    .device
                    .as_ref()
                    .is_none_or(|d| d.instance_id != device.instance || d.bypassed)
                {
                    return Err("Stale VST3 placement".into());
                }
                let target = format!("{}:{}", track.id, slot.id);
                if p.tracks
                    .iter()
                    .any(|t| t.sends.iter().any(|s| s.target == target))
                {
                    return Err("This VST3 host supports stereo main buses only".into());
                }
                slot.latency_frames = if device.position == first { latency } else { 0 };
            }
            let mut endpoint = group.worker.map.endpoint(group.generation, instrument);
            endpoint.offline = self.offline.clone();
            endpoint.schedule = super::Schedule::prepare(p, group, &lanes, &mut budget)?;
            endpoints.insert((i, first), endpoint);
        }
        let route = project.routing().map_err(|(_, e)| e)?;
        let mut incoming = vec![0usize; tails.len()];
        let mut tail_frames = 0;
        for &i in &route.order {
            let end = incoming[i].saturating_add(tails[i]);
            for edge in route.edges[i].iter().filter(|e| e.enabled) {
                if let Some(j) = edge.target {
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
            return Err("Restart VST3 hosts at the selected device sample rate".into());
        }
        self.plan(p)
    }
}

// A hosted instrument replaces the channel input. Do not let that discard
// media at the head of the same chain, including after worker failure.
fn check_instrument_track(track: &crate::model::Track) -> Result<(), String> {
    if track.clips.iter().any(|clip| clip.media.is_some()) {
        return Err("Place media clips and VST3 instruments on separate tracks.".into());
    }
    Ok(())
}
