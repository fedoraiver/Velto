//! Native instances never exist in the engine. Tests replace the entire
//! loader with metadata, including in the spawned test executable.
use super::{Bindings, Device, Info};
use crate::plugin_state::Snapshot;

#[cfg(not(test))]
pub(super) struct Rack {
    instances: Vec<super::native::Instance>,
    bridge: super::native::Bridge,
    _locks: Vec<std::fs::File>,
}

#[cfg(not(test))]
impl Rack {
    pub(super) fn new(
        devices: &[Device],
        states: Vec<Option<Snapshot>>,
        rate: u32,
    ) -> Result<Self, String> {
        let mut locks = vec![];
        let mut paths = vec![];
        for device in devices {
            let path = std::path::Path::new(&device.path);
            if !path.is_absolute()
                || !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("vst3"))
            {
                return Err("Invalid VST3 module path".into());
            }
            let (binary, lock, hash) =
                super::super::discovery::open_binary(path).map_err(|e| e.to_string())?;
            if hash != device.fingerprint {
                return Err("VST3 binary changed after approval".into());
            }
            locks.push(lock);
            paths.push(binary);
        }
        let bridge = super::native::Bridge::load()?;
        let mut instances = vec![];
        for ((device, file), state) in devices.iter().zip(paths).zip(states) {
            instances.push(bridge.create(&file, device, rate, state.as_ref())?);
        }
        Ok(Self {
            instances,
            bridge,
            _locks: locks,
        })
    }
    pub(super) fn inspect(&mut self) -> Result<Vec<Info>, String> {
        self.instances.iter_mut().map(|i| i.inspect()).collect()
    }
    pub(super) fn processors(&self) -> Vec<super::native::Processor> {
        self.instances.iter().map(|i| i.processor()).collect()
    }
    pub(super) fn editor(&self, index: usize, action: &str) -> bool {
        self.instances.get(index).is_some_and(|i| i.editor(action))
    }
    pub(super) fn pump(&self) {
        self.bridge.pump()
    }
    pub(super) fn bindings(&self, map: Option<&Bindings>) {
        for (index, instance) in self.instances.iter().enumerate() {
            instance.bindings(map.filter(|m| m.index == index));
        }
    }
}

#[cfg(test)]
pub(super) struct Rack(Vec<Info>);

#[cfg(test)]
impl Rack {
    pub(super) fn new(
        devices: &[Device],
        _: Vec<Option<Snapshot>>,
        _: u32,
    ) -> Result<Self, String> {
        if devices.iter().any(|d| d.path != "fixture") {
            return Err("Only silent fixtures are supported".into());
        }
        Ok(Self(
            devices
                .iter()
                .map(|_| Info {
                    latency_frames: 17,
                    ..Default::default()
                })
                .collect(),
        ))
    }
    pub(super) fn inspect(&self) -> Result<Vec<Info>, String> {
        Ok(self.0.clone())
    }
    pub(super) fn editor(&mut self, index: usize, action: &str) -> bool {
        let Some(status) = self.0.get_mut(index) else {
            return false;
        };
        match action {
            "open" => status.editor_open = true,
            "close" => {
                status.editor_open = false;
                status.editor_focused = false;
            }
            "focus" if status.editor_open => {
                status.editor_focused = true;
            }
            _ => return false,
        }
        true
    }
    pub(super) fn pump(&self) {}
    pub(super) fn bindings(&self, _: Option<&Bindings>) {}
}
