//! Native activation is fixed for a worker lifetime. A project can describe
//! wiring offline, but only an approved worker can report real bus counts.
use super::{Chain, Hosts, Info, Project};
use crate::model::routing::AUX_BUSES;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Buses {
    pub(super) inputs: u32,
    pub(super) outputs: u32,
}

impl Buses {
    pub(super) fn resolve(p: &Project) -> Result<BTreeMap<&str, Self>, String> {
        let mut result = BTreeMap::<&str, Self>::new();
        let route = p.routing().map_err(|(_, e)| e)?;
        for (track, strip) in p.tracks.iter().zip(&route.timing) {
            for (slot, timing) in track.inserts.iter().zip(&strip.inserts) {
                if let Some(device) = &slot.device
                    && timing.input_mask | timing.output_mask != 0
                {
                    result.insert(
                        &device.instance_id,
                        Self {
                            inputs: timing.input_mask,
                            outputs: timing.output_mask,
                        },
                    );
                }
            }
        }
        Ok(result)
    }

    pub(super) fn valid(self, stages: usize) -> bool {
        let mask = self.inputs | self.outputs;
        mask == 0 || (stages == 1 && mask & 1 == 0 && mask < 1 << (AUX_BUSES + 1))
    }

    pub(super) fn check(self, instance: &str, inputs: u32, outputs: u32) -> Result<(), String> {
        if inputs > (AUX_BUSES + 1) as u32
            || !(1..=(AUX_BUSES + 1) as u32).contains(&outputs)
            || (self.inputs >> inputs) != 0
            || (self.outputs >> outputs) != 0
        {
            return Err(format!(
                "Plugin '{instance}' has {inputs} stereo inputs and {outputs} stereo outputs including main. The requested bus is unavailable."
            ));
        }
        Ok(())
    }
}

impl Info {
    pub(super) fn valid_layout(&self) -> bool {
        self.audio_inputs <= (AUX_BUSES + 1) as u32
            && (1..=(AUX_BUSES + 1) as u32).contains(&self.audio_outputs)
            && self.instrument == (self.audio_inputs == 0)
    }
}

impl Chain {
    fn wired(&self, buses: &BTreeMap<&str, Buses>) -> bool {
        self.devices
            .iter()
            .all(|d| d.buses == buses.get(d.instance.as_str()).copied().unwrap_or_default())
    }
}

impl Hosts {
    pub(crate) fn check_buses(&self, p: &Project) -> Result<(), String> {
        if self.groups.is_empty() && self.failed.is_empty() {
            return Ok(());
        }
        let buses = Buses::resolve(p)?;
        for group in &self.groups {
            for (device, info) in group.chain.devices.iter().zip(&group.worker.infos) {
                if let Some(b) = buses.get(device.instance.as_str()) {
                    b.check(&device.instance, info.audio_inputs, info.audio_outputs)?;
                }
            }
        }
        for failed in &self.failed {
            for (device, &(inputs, outputs)) in failed.chain.devices.iter().zip(&failed.layouts) {
                if let Some(b) = buses.get(device.instance.as_str()) {
                    b.check(&device.instance, inputs, outputs)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn reconcile_buses(&mut self, p: &Project) {
        if self.groups.is_empty() && self.failed.is_empty() {
            return;
        }
        let Ok(buses) = Buses::resolve(p) else { return };
        let before = self.groups.len() + self.failed.len();
        self.groups.retain(|g| g.chain.wired(&buses));
        self.failed.retain(|f| f.chain.wired(&buses));
        if before != self.groups.len() + self.failed.len() {
            self.error =
                Some("Plugin bus connections changed. Start the affected devices again.".into());
        }
    }
}
