//! Native activation is fixed for a worker lifetime. A project can describe
//! wiring offline, but only an approved worker can report real bus counts.
use super::{
    Chain, Hosts, Project,
    shared::{Layout, STAGES},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Bus zero is implicit. Each list is also the slot order for its half of the mapping.
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Buses {
    pub(super) inputs: Vec<u32>,
    pub(super) outputs: Vec<u32>,
}

impl Buses {
    pub(super) fn resolve(p: &Project) -> Result<BTreeMap<&str, Self>, String> {
        let mut result = BTreeMap::<&str, Self>::new();
        let route = p.routing().map_err(|(_, e)| e)?;
        for (track, strip) in p.tracks.iter().zip(route.timing) {
            for (slot, timing) in track.inserts.iter().zip(strip.inserts) {
                if let Some(device) = &slot.device
                    && (!timing.input_buses.is_empty() || !timing.output_buses.is_empty())
                {
                    let buses = Self {
                        inputs: timing.input_buses,
                        outputs: timing.output_buses,
                    };
                    buses
                        .layout(1)
                        .map_err(|e| format!("Plugin '{}': {e}", device.instance_id))?;
                    result.insert(&device.instance_id, buses);
                }
            }
        }
        Ok(result)
    }

    pub(super) fn layout(&self, stages: usize) -> Result<Layout, &'static str> {
        if !(1..=STAGES).contains(&stages) {
            return Err("Invalid plugin chain length");
        }
        if stages != 1 && (!self.inputs.is_empty() || !self.outputs.is_empty()) {
            return Err("Auxiliary routing requires a single plugin per worker");
        }
        let layout = Layout::new(self.inputs.len(), self.outputs.len())?;
        for side in [&self.inputs, &self.outputs] {
            if side.first() == Some(&0) || side.windows(2).any(|p| p[0] >= p[1]) {
                return Err("Auxiliary bus numbers must be positive and strictly increasing");
            }
        }
        Ok(layout)
    }

    pub(super) fn valid(&self, stages: usize) -> bool {
        self.layout(stages).is_ok()
    }

    pub(super) fn check(&self, instance: &str, inputs: u32, outputs: u32) -> Result<(), String> {
        if outputs == 0 {
            return Err(format!(
                "Invalid bus declaration for plugin '{instance}': missing main output."
            ));
        }
        self.layout(1)
            .map_err(|e| format!("Plugin '{instance}': {e}"))?;
        for (direction, buses, count) in [
            ("input", &self.inputs, inputs),
            ("output", &self.outputs, outputs),
        ] {
            if let Some(index) = buses.iter().find(|&&index| index >= count) {
                return Err(format!(
                    "Plugin '{instance}' auxiliary {direction} {index} is unavailable. The reported {direction} count is {count} including main."
                ));
            }
        }
        Ok(())
    }
}

impl Chain {
    pub(super) fn wired(&self, buses: &BTreeMap<&str, Buses>) -> bool {
        self.devices
            .iter()
            .all(|d| &d.buses == buses.get(d.instance.as_str()).unwrap_or(&Buses::default()))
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
            for (device, layout) in failed.chain.devices.iter().zip(&failed.layouts) {
                if let Some(b) = buses.get(device.instance.as_str()) {
                    b.check(&device.instance, layout.inputs, layout.outputs)?;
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
            self.error = Some(super::HostError::Other(
                "Plugin bus connections changed. Start the affected devices again.".into(),
            ));
        }
    }
}
