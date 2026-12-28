//! Native instances never exist in the engine. Tests replace the entire
//! loader with metadata, including in the spawned test executable.
use super::{Bindings, Checkpoint, Device, Gesture, Info};
use crate::plugin_state::{Snapshot, StateRef};

/// Control-thread state only. No plugin bytes or resource paths enter a Block.
pub(super) struct Binding {
    instance: String,
    plugin: String,
    current: Option<StateRef>,
    pub(super) initial: Option<Checkpoint>,
    pub(super) enabled: bool,
}

impl Binding {
    pub(super) fn probe(rack: &mut Rack, devices: &[Device]) -> Result<Vec<Self>, String> {
        let mut bytes = 0;
        devices
            .iter()
            .enumerate()
            .map(|(index, device)| {
                let plugin = format!("vst3_{}", device.class_id);
                let initial = rack.capture(index, 0).ok().flatten();
                if let Some(saved) = &device.state {
                    if saved.plugin != plugin
                        || saved.version != 1
                        || !initial
                            .as_ref()
                            .is_some_and(|s| StateRef::capture(&plugin, 1, s).as_ref() == Ok(saved))
                    {
                        return Err("VST3 startup state readback mismatch".into());
                    }
                }
                let enabled = initial.is_some();
                let initial = initial.filter(|_| device.state.is_none());
                if let Some(s) = &initial {
                    bytes += s.component.len() + s.controller.as_ref().map_or(0, Vec::len);
                    if bytes > 256 * 1024 * 1024 {
                        return Err("VST3 initial snapshots exceed 256 MiB".into());
                    }
                }
                Ok(Self {
                    initial: match initial {
                        Some(s) => Some(Checkpoint {
                            reference: StateRef::capture(&plugin, 1, &s)?,
                            bytes: Some(std::sync::Arc::new(s)),
                        }),
                        None => None,
                    },
                    instance: device.instance.clone(),
                    plugin,
                    current: device.state.clone(),
                    enabled,
                })
            })
            .collect()
    }

    fn matches(&self, state: &Snapshot) -> bool {
        match &self.current {
            Some(saved) => StateRef::capture(&self.plugin, 1, state).as_ref() == Ok(saved),
            None => self.initial.as_ref().and_then(|c| c.bytes.as_deref()) == Some(state),
        }
    }

    pub(super) fn gesture(
        &mut self,
        rack: &mut Rack,
        index: usize,
    ) -> Result<Option<Gesture>, String> {
        if !self.enabled {
            return Ok(None);
        }
        let Some(state) = rack.capture(index, 1)? else {
            return Ok(None);
        };
        if self.matches(&state) {
            return Ok(None);
        }
        let after = StateRef::capture(&self.plugin, 1, &state)?;
        let had_controller = self.current.as_ref().map_or_else(
            || {
                self.initial
                    .as_ref()
                    .is_some_and(|c| c.reference.controller.is_some())
            },
            |s| s.controller.is_some(),
        );
        if had_controller && state.controller.is_none() {
            return Err("VST3 controller state was lost".into());
        }
        Ok(Some(Gesture {
            index,
            instance: self.instance.clone(),
            before: self.current.replace(after.clone()),
            after,
            state: Some(state),
        }))
    }

    pub(super) fn restore(
        &mut self,
        rack: &mut Rack,
        index: usize,
        instance: &str,
        before: Option<StateRef>,
        after: Option<StateRef>,
        state: Option<Snapshot>,
    ) -> Result<(), String> {
        if !self.enabled
            || self.instance != instance
            || before != self.current
            || after.is_some() != state.is_some()
            || after
                .as_ref()
                .is_some_and(|s| s.plugin != self.plugin || s.version != 1)
            || !rack
                .capture(index, 2)?
                .as_ref()
                .is_some_and(|s| self.matches(s))
        {
            return Err("Stale or unverified VST3 state".into());
        }
        let target = state
            .as_ref()
            .or_else(|| self.initial.as_ref().and_then(|c| c.bytes.as_deref()))
            .ok_or("Missing initial VST3 state")?;
        rack.restore(index, target)?;
        if rack.capture(index, 2)?.as_ref() != Some(target) {
            return Err("VST3 restore readback mismatch".into());
        }
        self.current = after;
        Ok(())
    }
}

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
        offline: bool,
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
            instances.push(bridge.create(
                &file,
                device,
                rate,
                instances.len(),
                offline,
                state.as_ref(),
            )?);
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
    fn capture(&mut self, index: usize, mode: u32) -> Result<Option<Snapshot>, String> {
        self.instances[index].capture(mode)
    }
    fn restore(&mut self, index: usize, state: &Snapshot) -> Result<(), String> {
        self.instances[index].restore(state)
    }
    pub(super) fn bindings(&self, map: Option<&Bindings>) {
        for (index, instance) in self.instances.iter().enumerate() {
            instance.bindings(map.filter(|m| m.index == index));
        }
    }
}

#[cfg(test)]
pub(super) struct Rack(Vec<Fixture>);

#[cfg(test)]
struct Fixture {
    info: Info,
    live: Snapshot,
    pending: bool,
    bad_restore: bool,
}

#[cfg(test)]
impl Rack {
    pub(super) fn new(
        devices: &[Device],
        states: Vec<Option<Snapshot>>,
        _: u32,
        _: bool,
    ) -> Result<Self, String> {
        if devices.iter().any(|d| d.path != "fixture") {
            return Err("Only silent fixtures are supported".into());
        }
        Ok(Self(
            states
                .into_iter()
                .map(|state| Fixture {
                    info: Info {
                        audio_inputs: 3,
                        audio_outputs: 2,
                        latency_frames: 17,
                        parameters: state
                            .as_ref()
                            .filter(|s| s.component.starts_with(b"LFO"))
                            .map(|_| super::Param {
                                id: 42,
                                value: 0.125,
                                steps: 0,
                                automatable: true,
                                title: "Depth".into(),
                            })
                            .into_iter()
                            .collect(),
                        ..Default::default()
                    },
                    live: state.unwrap_or(Snapshot {
                        component: vec![0, 255, 17],
                        controller: Some(vec![]),
                    }),
                    pending: false,
                    bad_restore: false,
                })
                .collect(),
        ))
    }
    pub(super) fn inspect(&mut self) -> Result<Vec<Info>, String> {
        // As in a native handshake, send parameter metadata only at startup.
        let infos = self.0.iter().map(|f| f.info.clone()).collect();
        for fixture in &mut self.0 {
            fixture.info.parameters.clear();
        }
        Ok(infos)
    }
    pub(super) fn editor(&mut self, index: usize, action: &str) -> bool {
        let Some(f) = self.0.get_mut(index) else {
            return false;
        };
        let status = &mut f.info;
        match action {
            "open" => status.editor_open = true,
            "close" => {
                status.editor_open = false;
                status.editor_focused = false;
            }
            "focus" if status.editor_open => {
                status.editor_focused = true;
            }
            "move" | "silent" if status.editor_open => f.live.component[0] += 1,
            "move_point" if status.editor_open => {
                // Three (x, y) pairs in percent. Select and drag the middle point.
                let [b'L', b'F', b'O', 0, 0, 50, y, 100, 0, ..] = f.live.component.as_mut_slice()
                else {
                    return false;
                };
                let Some([selection, ..]) = f.live.controller.as_deref_mut() else {
                    return false;
                };
                *y = y.saturating_add(10).min(100);
                *selection = 1;
            }
            "end" if status.editor_open => f.pending = true,
            "bad_restore" => f.bad_restore = true,
            _ => return false,
        }
        true
    }
    pub(super) fn pump(&self) {}
    fn capture(&mut self, index: usize, mode: u32) -> Result<Option<Snapshot>, String> {
        let f = &mut self.0[index];
        if mode == 1 && !std::mem::take(&mut f.pending) {
            return Ok(None);
        }
        Ok(Some(f.live.clone()))
    }
    fn restore(&mut self, index: usize, state: &Snapshot) -> Result<(), String> {
        let f = &mut self.0[index];
        f.live = state.clone();
        if f.bad_restore {
            f.live.controller = None;
        }
        Ok(())
    }
    pub(super) fn bindings(&self, _: Option<&Bindings>) {}
}
