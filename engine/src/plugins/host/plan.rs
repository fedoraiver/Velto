//! Resolve only on the control thread. The source project and export
//! routing keep their original insert reservations.
use super::{Hosts, Project, shared::Endpoint};
use std::collections::BTreeMap;

pub(crate) struct Plan {
    pub(crate) project: Project,
    pub(crate) endpoints: BTreeMap<(usize, usize), Endpoint>,
}

impl Hosts {
    pub(crate) fn reconcile_rate(&mut self, rate: u32) {
        let old = self.groups.len();
        self.groups.retain(|group| group.rate == rate);
        if self.groups.len() != old {
            self.error = Some("VST3 sample rate changed. Request another launch.".into());
        }
    }

    pub(super) fn plan(&self, p: &Project) -> Result<Option<Plan>, String> {
        if !self.groups.iter().any(|g| g.ready()) {
            return Ok(None);
        }
        let mut project = p.clone();
        let mut endpoints = BTreeMap::new();
        for group in self.groups.iter().filter(|g| g.ready()) {
            let i = project
                .tracks
                .iter()
                .position(|t| t.id == group.chain.track)
                .ok_or("Missing hosted track")?;
            let track = &mut project.tracks[i];
            let first = group.chain.devices[0].position;
            let instrument = group.worker.infos[0].instrument;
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
        Ok(Some(Plan { project, endpoints }))
    }

    pub(crate) fn prepare(&self, p: &Project, rate: u32) -> Result<Option<Plan>, String> {
        if self.groups.iter().any(|g| g.ready() && g.rate != rate) {
            return Err("Restart VST3 hosts at the selected device sample rate".into());
        }
        self.plan(p)
    }
}
