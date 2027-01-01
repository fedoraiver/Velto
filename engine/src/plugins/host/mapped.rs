//! Generation-scoped access to continuous parameters of an approved VST3 worker.
//! A staged change is only a candidate. Only normal project publication restores it.
use super::{Gesture, Hosts, Index, Manager, PluginFormat, Project, Snapshot, StateRef};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WindowField {
    pub id: String,
    pub min: f64,
    pub max: f64,
}
impl WindowField {
    pub(crate) fn valid(&self) -> bool {
        !self.id.trim().is_empty()
            && self.id.len() <= 256
            && !self.id.chars().any(char::is_control)
            && self.max > self.min
            && (self.max - self.min).is_finite()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub window: Option<WindowField>,
    pub index: usize,
    pub instance: String,
    pub before: Option<StateRef>,
    pub version: String,
    pub points: Vec<(u32, Option<f64>)>,
}

pub(super) type Reply = (Vec<(u32, f64)>, Option<Gesture>);

// Conversion through display units and the JSON control pipe can perturb the
// last bits of a normalized value. Keep a round trip out of project history.
pub(crate) fn same_normalized(left: f64, right: f64) -> bool {
    (left - right).abs() <= 8. * f64::EPSILON
}

#[derive(Clone, PartialEq)]
pub(crate) struct MappingTarget {
    pub generation: u64,
    pub instance: String,
    pub module: String,
    pub fingerprint: String,
    pub class_id: String,
    pub version: String,
    pub writable: bool,
}

#[cfg(all(
    test,
    any(
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    )
))]
impl Manager {
    pub(crate) fn silent_mapping_module(&mut self, cid: &str) {
        use velto_protocol::plugins::{PluginClass, PluginModule, PluginSource};
        self.catalog.discovered = true;
        self.catalog.modules.push(PluginModule {
            scan: None,
            format: PluginFormat::Vst3,
            id: "fixture".into(),
            path: "fixture".into(),
            fingerprint: Some("a".repeat(64)),
            source: PluginSource::File,
            classes: vec![PluginClass {
                role: Default::default(),
                plugin_id: String::new(),
                cid: cid.into(),
                name: "Silent".into(),
                vendor: "Test".into(),
            }],
            duplicates: vec![],
            error: None,
        });
    }
}

impl Hosts {
    pub(crate) fn mapping_target(
        &self,
        instance: &str,
        project: &Project,
        current: &Index,
        manager: &Manager,
        ids: impl Iterator<Item = u32>,
    ) -> Option<MappingTarget> {
        let group = self
            .groups
            .iter()
            .find(|g| g.ready() && g.chain.contains(instance))?;
        let (device, info) = group
            .chain
            .devices
            .iter()
            .zip(&group.worker.infos)
            .find(|(d, _)| d.instance == instance)?;
        if device.format != PluginFormat::Vst3
            || !group.chain.current(project, current)
            || !manager.matches_processor(&device.module_id, &device.fingerprint, &device.class_id)
            || !ids.into_iter().all(|id| {
                info.parameters
                    .iter()
                    .any(|p| p.id == id && p.steps == 0 && p.automatable)
            })
        {
            return None;
        }
        Some(MappingTarget {
            generation: group.generation,
            instance: instance.into(),
            module: device.module_id.clone(),
            fingerprint: device.fingerprint.clone(),
            class_id: device.class_id.clone(),
            version: info.plugin_version.clone()?,
            writable: info.history,
        })
    }

    pub(crate) fn read_window_field(
        &mut self,
        target: &MappingTarget,
        field: WindowField,
    ) -> Result<f64, String> {
        let g = self
            .groups
            .iter_mut()
            .find(|g| g.generation == target.generation && g.ready())
            .ok_or("Stale editor generation")?;
        let (index, d) = g
            .chain
            .devices
            .iter()
            .enumerate()
            .find(|(_, d)| {
                d.format == PluginFormat::Vst3
                    && d.instance == target.instance
                    && d.module_id == target.module
                    && d.class_id == target.class_id
                    && d.fingerprint == target.fingerprint
            })
            .ok_or("Unexpected editor identity")?;
        let info = &g.worker.infos[index];
        if !field.valid()
            || !info.editor_open
            || info.plugin_version.as_ref() != Some(&target.version)
        {
            return Err("Unavailable editor field".into());
        }
        let range = field.min..=field.max;
        let (values, gesture) = g.worker.mapped(Request {
            index,
            instance: d.instance.clone(),
            before: d.state.clone(),
            version: target.version.clone(),
            points: vec![],
            window: Some(field),
        })?;
        match values.as_slice() {
            [(0, value)]
                if gesture.is_none()
                    && range.contains(value)
                    && g.worker.infos[index].editor_open =>
            {
                Ok(*value)
            }
            _ => Err("Invalid editor readback".into()),
        }
    }

    pub(crate) fn mapped_parameters(
        &mut self,
        target: &MappingTarget,
        points: Vec<(u32, Option<f64>)>,
    ) -> Result<(Vec<f64>, Option<Snapshot>), String> {
        let g = self
            .groups
            .iter_mut()
            .find(|g| g.generation == target.generation && g.ready())
            .ok_or("Stale VST3 generation")?;
        let (index, device) = g
            .chain
            .devices
            .iter()
            .enumerate()
            .find(|(_, d)| {
                d.instance == target.instance
                    && d.format == PluginFormat::Vst3
                    && d.module_id == target.module
                    && d.fingerprint == target.fingerprint
                    && d.class_id == target.class_id
            })
            .ok_or("Stale VST3 identity")?;
        let info = &g.worker.infos[index];
        if info.plugin_version.as_ref() != Some(&target.version)
            || points
                .iter()
                .any(|(_, v)| v.is_some() && (!info.history || !target.writable))
        {
            return Err("Unsupported VST3 parameter mapping".into());
        }
        let (values, candidate) = g.worker.mapped(Request {
            window: None,
            index,
            instance: device.instance.clone(),
            before: device.state.clone(),
            version: target.version.clone(),
            points: points.clone(),
        })?;
        if values.len() != points.len()
            || values
                .iter()
                .zip(&points)
                .any(|(&(id, value), &(key, _))| key != id || !(0.0..=1.0).contains(&value))
        {
            return Err("VST3 mapping readback mismatch".into());
        }
        let changed = values
            .iter()
            .zip(&points)
            .any(|(&(_, value), &(_, desired))| {
                desired.is_some_and(|n| !same_normalized(n, value))
            });
        if changed != candidate.is_some() {
            return Err("Unexpected VST3 staging result".into());
        }
        let state = if let Some(c) = candidate {
            let state = c.state.ok_or("Missing staged VST3 state")?;
            if c.index != index
                || c.instance != device.instance
                || c.before != device.state
                || !device.state_matches(&c.after)
                || Some(&c.after) == device.state.as_ref()
                || StateRef::capture(&device.plugin_id(), 1, &state)? != c.after
                || device
                    .state
                    .as_ref()
                    .or_else(|| g.worker.infos[index].initial.as_ref().map(|c| &c.reference))
                    .is_some_and(|s| s.controller.is_some() && state.controller.is_none())
            {
                return Err("Stale or invalid staged VST3 state".into());
            }
            Some(state)
        } else {
            None
        };
        Ok((values.into_iter().map(|(_, v)| v).collect(), state))
    }
}
