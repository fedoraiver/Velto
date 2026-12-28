//! Resolve only on the control thread. The source project and export
//! routing keep their original insert reservations.
use super::{Hosts, Project, shared::Endpoint};
use std::collections::BTreeMap;

pub(crate) struct Plan {
    pub(crate) project: Project,
    pub(crate) endpoints: BTreeMap<(usize, usize), Endpoint>,
    pub(crate) silent: Vec<usize>,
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
                slot.latency_frames = if device.position == first {
                    group.latency()
                } else {
                    0
                };
            }
            endpoints.insert(
                (i, first),
                group.worker.map.endpoint(group.generation, instrument),
            );
        }
        project.routing().map_err(|(_, e)| e)?;
        Ok(Some(Plan {
            project,
            endpoints,
            silent,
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
