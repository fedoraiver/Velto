//! ASIO enumeration loads drivers, even for HostTrait::device_by_id. Retain
//! CPAL's metadata-only devices from one explicit scan for both directions.
use super::{AudioSettings, Device, DeviceList, DeviceTrait, Direction, HostTrait, StreamInfo};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Catalog {
    devices: BTreeMap<String, Device>,
    list: DeviceList,
}

impl Catalog {
    pub(super) fn scan() -> Self {
        // asio-sys can panic on an unknown sample type. A failed refresh must
        // discard stale IDs and leave WASAPI usable. Native faults are outside
        // the scope of Rust unwinding.
        let reason = match std::panic::catch_unwind(Self::discover) {
            Ok(Ok(catalog)) => return catalog,
            Ok(Err(error)) => error.to_string(),
            Err(_) => "the driver query panicked".into(),
        };
        let mut catalog = Self::default();
        catalog
            .list
            .warnings
            .push(format!("Cannot enumerate ASIO devices: {reason}"));
        catalog
    }

    fn discover() -> Result<Self, cpal::Error> {
        let host = cpal::host_from_id(cpal::HostId::Asio)?;
        let mut drivers = BTreeMap::new();
        // Drop the iterator (and its last native driver) before opening a stream.
        for device in host.devices()? {
            let id = device.id()?.to_string();
            // The SDK exposes driver names in fixed-size buffers. An ambiguous
            // name must never silently select whichever driver was listed first.
            drivers
                .entry(id)
                .and_modify(|slot| *slot = None)
                .or_insert(Some(device));
        }

        let mut catalog = Self::default();
        let list = &mut catalog.list;
        for (id, device) in drivers {
            let Some(device) = device else {
                list.warnings
                    .push(format!("Ambiguous ASIO device ID: {id}"));
                continue;
            };
            let description = device.description()?;
            for (direction, supported, endpoints) in [
                (
                    Direction::Output,
                    description.supports_output(),
                    &mut list.outputs,
                ),
                (
                    Direction::Input,
                    description.supports_input(),
                    &mut list.inputs,
                ),
            ] {
                if supported {
                    match direction.endpoint(&device, false) {
                        Ok(endpoint) if endpoint.id == id => endpoints.push(endpoint),
                        Ok(_) => list.warnings.push(format!(
                            "ASIO {} device ID changed during discovery: {id}",
                            direction.label()
                        )),
                        Err(error) => list.warnings.push(error),
                    }
                }
            }
            catalog.devices.insert(id, device);
        }
        Ok(catalog)
    }

    pub(super) fn append_to(&self, list: &mut DeviceList) {
        list.outputs.extend_from_slice(&self.list.outputs);
        list.inputs.extend_from_slice(&self.list.inputs);
        list.warnings.extend_from_slice(&self.list.warnings);
    }

    pub(super) fn resolve(
        &self,
        direction: Direction,
        id: &str,
        settings: &AudioSettings,
    ) -> Result<(Device, StreamInfo), String> {
        let device = self.devices.get(id).ok_or_else(|| {
            format!("ASIO device {id} unavailable. Refresh devices before opening it.")
        })?;
        let info = direction.select(&self.list, settings)?;
        if info.id != id || device.id().map_err(|e| e.to_string())?.to_string() != id {
            return Err(direction.unavailable());
        }
        Ok((device.clone(), info))
    }
}
