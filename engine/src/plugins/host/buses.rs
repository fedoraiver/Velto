//! Native activation is fixed for a worker lifetime. A project can describe
//! wiring offline, but only an approved worker can report real bus counts.
use super::{Chain, Hosts, PluginFormat, Project};
use crate::model::routing::{AUX_INPUT_BUSES, AUX_OUTPUT_BUSES};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const INPUTS: u32 = (AUX_INPUT_BUSES + 1) as u32;
const OUTPUTS: u32 = (AUX_OUTPUT_BUSES + 1) as u32;
const _: () = assert!(INPUTS <= OUTPUTS && OUTPUTS < u32::BITS);

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Buses {
    pub(super) inputs: u32,
    pub(super) outputs: u32,
}

impl Buses {
    pub(super) fn check_format(self, format: PluginFormat) -> Result<(), &'static str> {
        let (inputs, outputs) = format.auxiliary_buses();
        if self.inputs >> (inputs + 1) != 0 || self.outputs >> (outputs + 1) != 0 {
            return Err(match format {
                PluginFormat::Clap => "CLAP auxiliary buses are unsupported",
                PluginFormat::Vst3 => "Unsupported VST3 auxiliary bus",
                PluginFormat::Vst2 => "Unsupported VST2 auxiliary bus",
            });
        }
        Ok(())
    }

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
        self == Self::default()
            || (stages == 1
                && (self.inputs | self.outputs) & 1 == 0
                && self.inputs >> INPUTS == 0
                && self.outputs >> OUTPUTS == 0)
    }

    pub(super) fn check(self, instance: &str, inputs: u32, outputs: u32) -> Result<(), String> {
        if inputs > INPUTS || !(1..=OUTPUTS).contains(&outputs) {
            return Err(format!(
                "Plugin '{instance}' reports {inputs} inputs and {outputs} outputs. Expected 0 to {INPUTS} stereo inputs and 1 to {OUTPUTS} stereo outputs including main."
            ));
        }
        for (direction, mask, count) in [
            ("input", self.inputs, inputs),
            ("output", self.outputs, outputs),
        ] {
            if mask & 1 != 0 || mask >> count != 0 {
                let index = if mask & 1 != 0 { 0 } else { mask.ilog2() };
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
