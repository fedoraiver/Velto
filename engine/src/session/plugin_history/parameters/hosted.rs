//! A local, pinned declaration can expose a controller already running under
//! a separate host grant. No handler, plugin path or state codec is accepted.
use super::{
    Binding, Definition, Kind, Module, Outcome, ParameterValue, Proposal, Provider, Registration,
    Session, Snapshot, Value,
    changes::Update,
    denied, invalid, json,
    registry::{Match, data, digest, name, registry},
};
use crate::{
    model::plugins::PluginFormat,
    plugin_state::Index,
    plugins::host::{MappingTarget, WindowField},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const BAD: &str = "Expected a pinned VST3 module and a complete, reversible adapter match.";

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    version: u32,
    module_id: String,
    fingerprint: String,
    binding: Match,
}

pub(in crate::session::plugin_history) struct HostGrant {
    root: PathBuf,
    plan: Plan,
    fields: Vec<Definition>,
    parts: BTreeMap<u32, PartRoute>,
}

impl HostGrant {
    /// The pinned adapter's target when bound, never a project version or a live grant.
    pub(in crate::session::plugin_history) fn expected_plugin_version(
        &self,
        target: &MappingTarget,
    ) -> Option<&str> {
        let binding = &self.plan.binding;
        (binding.instance_id == target.instance
            && binding.class_id == target.class_id
            && self.plan.module_id == target.module
            && self.plan.fingerprint == target.fingerprint)
            .then_some(binding.plugin_version.as_str())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PartRoute {
    id: String,
    midi_channel: u8,
    output: u32,
}

impl PartRoute {
    fn matches(&self, project: &crate::model::Project, instance: &str) -> bool {
        project.instrument_parts.iter().any(|p| {
            p.instance == instance
                && p.id == self.id
                && p.midi_channel == self.midi_channel
                && p.output == self.output
        })
    }
}

fn param_id(field: &Definition) -> u32 {
    field.source.as_u64().expect("validated ParamID") as u32
}

fn window_field(field: &Definition) -> Option<WindowField> {
    let f = WindowField {
        id: field.source.as_str()?.to_owned(),
        min: field.min?,
        max: field.max?,
    };
    f.valid().then_some(f)
}

fn bounds(field: &Definition) -> (f64, f64) {
    (field.min.unwrap(), field.max.unwrap())
}

fn normalized(field: &Definition, value: &ParameterValue) -> Outcome<f64> {
    let (min, max) = bounds(field);
    let n = value
        .number()
        .filter(|_| field.accepts(value))
        .ok_or_else(|| invalid("Expected a number in the mapped range."))?;
    Ok((n - min) / (max - min))
}

impl Session {
    pub(crate) fn bind_adapter_host(
        &mut self,
        root: PathBuf,
        path: &Path,
        pin: &str,
        allow_access: bool,
    ) -> Result<(), String> {
        let bytes = data(path)?;
        if digest(&bytes) != pin {
            return Err("Host adapter match SHA-256 mismatch.".into());
        }
        let plan: Plan =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .map_err(|_| BAD)?;
        let m = &plan.binding;
        m.verify(&root, None)?;
        let id = &m.instance_id;
        let project = self
            .doc
            .project
            .as_ref()
            .filter(|_| self.doc.error.is_none())
            .ok_or(BAD)?;
        let (_, _, _, device) = project
            .plugin_devices()
            .find(|(_, _, _, d)| d.instance_id == *id)
            .ok_or(BAD)?;
        let required: &[&str] = if allow_access {
            &["plugins.load", "windows.control"]
        } else {
            &["plugins.load"]
        };
        if plan.version != 1
            || plan.module_id.trim().is_empty()
            || m.permissions != required
            || device.format != PluginFormat::Vst3
            || device.class_id != m.class_id
            || device.fingerprint.as_ref() != Some(&plan.fingerprint)
            || self.plugins.active.contains_key(id)
            || self.plugins.hosted.contains_key(id)
            || self
                .plugins
                .index
                .get(id)
                .is_some_and(|s| s.plugin != device.plugin_id() || s.version != 1)
        {
            return Err(BAD.into());
        }
        let mut ids = BTreeSet::new();
        let mut keys = BTreeSet::new();
        let mut fields = vec![];
        let mut window = false;
        let mut parts = BTreeMap::new();
        for p in &m.parameters {
            let mut descriptor = p.clone();
            let part = descriptor.as_object_mut().ok_or(BAD)?.remove("part");
            let f: Definition = serde_json::from_value(descriptor).map_err(|_| BAD)?;
            let (Some(min), Some(max)) = (f.min, f.max) else {
                return Err(BAD.into());
            };
            match f.provider {
                Provider::Vst3
                    if f.source.as_u64().is_some_and(|n| n < u32::MAX as u64)
                        && ids.insert(param_id(&f)) =>
                {
                    if let Some(part) = part {
                        let route: PartRoute = serde_json::from_value(part).map_err(|_| BAD)?;
                        if !route.matches(project, id) {
                            return Err("The declared instrument part, MIDI channel and stereo output must match the project.".into());
                        }
                        parts.insert(param_id(&f), route);
                    }
                }
                Provider::Window
                    if part.is_none()
                        && allow_access
                        && !window
                        && !f.writable
                        && !f.automatable
                        && !f.realtime
                        && window_field(&f).is_some() =>
                {
                    window = true
                }
                _ => return Err(BAD.into()),
            }
            if f.kind != Kind::Scalar
                || !name(&f.key)
                || !keys.insert(f.key.clone())
                || !f.readable
                || f.undoable != f.writable
                || f.step.is_some()
                || !(max > min && (max - min).is_finite())
            {
                return Err(BAD.into());
            }
            fields.push(f);
        }
        if window != allow_access
            || !parts.is_empty() && fields.iter().any(|f| f.automatable || f.realtime)
        {
            return Err(BAD.into());
        }
        self.plugins.hosted.insert(
            id.clone(),
            HostGrant {
                root,
                plan,
                fields,
                parts,
            },
        );
        Ok(())
    }

    pub(super) fn host_binding(
        &self,
        instance: &str,
        states: &Index,
    ) -> Outcome<(MappingTarget, Binding)> {
        let grant = self.plugins.hosted.get(instance).ok_or_else(denied)?;
        // Only the pinned local adapter can name internal controls. An edit to
        // a project can invalidate that choice but cannot authorize a new one.
        let project = self.project()?;
        if !grant
            .parts
            .values()
            .all(|part| part.matches(project, instance))
        {
            return Err(denied());
        }
        let plan = &grant.plan;
        let m = &plan.binding;
        let target = self
            .hosts
            .mapping_target(
                instance,
                project,
                states,
                &self.discovery,
                grant
                    .fields
                    .iter()
                    .filter(|f| f.provider == Provider::Vst3)
                    .map(param_id),
            )
            .ok_or_else(denied)?;
        if self.doc.error.is_some()
            || self.plugins.active.contains_key(instance)
            || target.version != m.plugin_version
            || target.class_id != m.class_id
            || target.module != plan.module_id
            || target.fingerprint != plan.fingerprint
            || registry(&grant.root, &m.registry_sha256).is_err()
        {
            return Err(denied());
        }
        let mut binding = Binding {
            module: Some(Module {
                id: target.module.clone(),
                fingerprint: target.fingerprint.clone(),
            }),
            class_id: target.class_id.clone(),
            plugin_version: target.version.clone(),
            plugin_id: PluginFormat::Vst3.plugin_id(&target.class_id),
            state_version: 1,
            registration: Some(Registration {
                id: m.adapter_id.clone(),
                version: m.adapter_version.clone(),
                sha256: m.sha256.clone(),
            }),
            editor_generation: grant
                .fields
                .iter()
                .any(|f| f.provider == Provider::Window)
                .then_some(target.generation),
            fallback: None,
            fields: grant.fields.clone(),
        };
        for field in &mut binding.fields {
            field.key = format!("host.{}.{}", target.generation, field.key);
            field.writable &= target.writable;
        }
        binding.resolve()?;
        Ok((target, binding))
    }

    pub(super) fn mapped_rows(
        &mut self,
        instance: &str,
        key: Option<&str>,
        allow_window: bool,
    ) -> Outcome<Vec<Value>> {
        self.check_plugin_revision(self.doc.revision)?;
        let (target, binding) = self.host_binding(instance, &self.plugins.index)?;
        let fields = match key {
            Some(key) => std::slice::from_ref(binding.field(key).map_err(|_| denied())?),
            None => &binding.fields[..],
        };
        let mut rows = Vec::new();
        if allow_window && let Some(field) = fields.iter().find(|f| f.provider == Provider::Window)
        {
            let request = window_field(field).ok_or_else(denied)?;
            match self.hosts.read_window_field(&target, request) {
                Ok(value) => {
                    let value = ParameterValue::Number(value);
                    if !field.accepts(&value) {
                        return Err(invalid("Invalid editor readback."));
                    }
                    let mut row = binding.describe(None, instance, field, value);
                    row["generation"] = json!(target.generation);
                    row["value_source"] = json!("editor_range");
                    rows.push(row);
                }
                Err(e) if key.is_some() => return Err(invalid(e)),
                // A closed or inaccessible editor must not hide standard parameters.
                Err(_) => {}
            }
        }
        let native = fields.iter().filter(|f| f.provider == Provider::Vst3);
        let points: Vec<_> = native.clone().map(|f| (param_id(f), None)).collect();
        let values = if points.is_empty() {
            Vec::new()
        } else {
            self.hosts
                .mapped_parameters(&target, points)
                .map_err(invalid)?
                .0
        };
        if self.host_binding(instance, &self.plugins.index)?.0 != target {
            return Err(denied());
        }
        self.verify_source()?;
        for (field, value) in native.zip(values) {
            let (min, max) = bounds(field);
            let mapped = ParameterValue::Number(if value == 1. {
                max
            } else {
                value.mul_add(max - min, min)
            });
            if !field.accepts(&mapped) {
                return Err(invalid("Invalid mapped VST3 readback."));
            }
            let mut row = binding.describe(None, instance, field, mapped);
            row["generation"] = json!(target.generation);
            row["value_source"] = json!("host_controller");
            row["normalized_value"] = json!(value);
            let id = param_id(field);
            if let Some(part) = self
                .plugins
                .hosted
                .get(instance)
                .and_then(|g| g.parts.get(&id))
            {
                row["part_id"] = json!(part.id);
                row["midi_channel"] = json!(part.midi_channel);
                row["output"] = json!(part.output);
                // mapping_target verified this continuous, automatable ParamID
                // on the same worker. Only the native address accepts curves.
                row["native_address"] = json!(format!("plugin:{instance}:vst3_{id}"));
            }
            rows.push(row);
        }
        Ok(rows)
    }

    pub(super) fn stage_host_parameters(
        &mut self,
        instance: &str,
        updates: Vec<(String, Update)>,
    ) -> Outcome<(Proposal, Option<Snapshot>)> {
        let (target, binding) = self.host_binding(instance, &self.plugins.index)?;
        let mut values = BTreeMap::new();
        for (key, update) in updates {
            let field = binding.field(&key).map_err(|_| denied())?;
            if !field.writable || !field.undoable {
                return Err(denied());
            }
            let Update::Set(value) = update else {
                return Err(invalid("Expected a VST3 scalar value."));
            };
            // Validate every intermediate value even if a later edit replaces it.
            normalized(field, &value)?;
            values.insert(key, value);
        }
        let points = values
            .iter()
            .map(|(key, value)| {
                let field = binding.field(key)?;
                Ok((param_id(field), Some(normalized(field, value)?)))
            })
            .collect::<Outcome<_>>()?;
        if let Some(old) = self.plugins.index.get(instance) {
            self.checked_snapshot(instance, old)?;
        }
        let (_, staged) = self
            .hosts
            .mapped_parameters(&target, points)
            .map_err(invalid)?;
        if self.host_binding(instance, &self.plugins.index)?.0 != target {
            return Err(denied());
        }
        Ok((
            Proposal {
                binding,
                values,
                host: Some(target),
            },
            staged,
        ))
    }

    pub(in crate::session) fn check_host_write(&self, change: &super::Change) -> Outcome<()> {
        if let super::Change::Plugin {
            proposal: Some(proposal),
            instance,
            ..
        } = change
            && let Some(target) = &proposal.host
            && self.host_binding(instance, &self.plugins.index)?.0 != *target
        {
            return Err(denied());
        }
        Ok(())
    }

    // The ordinary save path has now restored and verified the opaque streams.
    // Require controller readback from that same generation before each rename.
    pub(super) fn verify_host_write(
        &mut self,
        target: &MappingTarget,
        next: &Index,
        proposal: &Proposal,
    ) -> Outcome<()> {
        let (current, binding) = self.host_binding(&target.instance, next)?;
        if current != *target || binding != proposal.binding {
            return Err(denied());
        }
        let mut points = Vec::new();
        let mut expected = Vec::new();
        for (key, value) in &proposal.values {
            let field = binding.field(key)?;
            points.push((param_id(field), None));
            expected.push(normalized(field, value)?);
        }
        let (actual, _) = self
            .hosts
            .mapped_parameters(target, points)
            .map_err(invalid)?;
        if !actual
            .iter()
            .zip(expected)
            .all(|(&a, e)| crate::plugins::host::same_normalized(a, e))
        {
            return Err(invalid("Live VST3 controller readback mismatch."));
        }
        if self.host_binding(&target.instance, next)?.0 != *target {
            return Err(denied());
        }
        Ok(())
    }
}
