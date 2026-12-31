//! Parse project mappings without opening an adapter or acquiring a grant.
use super::{Index, Parsed, Project, Reader, identifier};
use crate::model::parameter_macros::{
    MAX_MACROS, MAX_TARGETS, MacroTarget, ParameterMacro, project_definition,
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Pending {
    controls: Vec<ParameterMacro>,
    indices: HashMap<String, usize>,
    targets: Vec<(usize, String, MacroTarget)>,
}

impl Pending {
    pub(super) fn read(&mut self, r: &mut Reader, kind: &str) -> Parsed<()> {
        let id = r.id()?;
        if kind == "parameter_macro" {
            if self.controls.len() >= MAX_MACROS {
                return Err(format!("Use at most {MAX_MACROS} parameter macros."));
            }
            if self
                .indices
                .insert(id.clone(), self.controls.len())
                .is_some()
            {
                return Err(format!("Duplicate parameter macro '{id}'."));
            }
            let value = r.number("Macro value", 0., 1.)?;
            let name = r.text()?;
            crate::edit::parameter_macros::validate_name(&name)?;
            self.controls.push(ParameterMacro {
                id,
                name,
                value,
                targets: vec![],
            });
        } else {
            if self.targets.len() >= MAX_MACROS * MAX_TARGETS {
                return Err("Too many macro targets.".into());
            }
            let address = r.word("parameter address")?.to_owned();
            let min = r.number("Lower endpoint", f64::MIN, f64::MAX)?;
            let max = r.number("Upper endpoint", f64::MIN, f64::MAX)?;
            let reverse = match r.word("polarity")? {
                "forward" => false,
                "reverse" => true,
                _ => return Err("Expected forward or reverse.".into()),
            };
            let binding_id = if r.more() {
                Some(r.word("binding ID")?.to_owned())
            } else {
                None
            };
            self.targets.push((
                r.at,
                id,
                MacroTarget {
                    address,
                    min,
                    max,
                    reverse,
                    binding_id,
                },
            ));
        }
        Ok(())
    }

    pub(super) fn resolve(
        mut self,
        r: &mut Reader,
        project: &mut Project,
        states: &Index,
    ) -> Parsed<()> {
        let previous_line = r.at;
        let mut seen = HashSet::new();
        let mut pins = HashSet::new();
        for (line, id, target) in self.targets {
            r.at = line;
            let index = *self.indices.get(&id).ok_or("Unknown parameter macro.")?;
            let control = &mut self.controls[index];
            if control.targets.len() >= MAX_TARGETS {
                return Err(format!("Use at most {MAX_TARGETS} targets per macro."));
            }
            if !seen.insert((index, target.address.clone())) {
                return Err("Duplicate macro target.".into());
            }
            if let Some(address) = target.address.strip_prefix("plugin:") {
                let (instance, key) = address.split_once(':').ok_or("Invalid plug-in address.")?;
                if !identifier(instance)
                    || !(1..=128).contains(&key.len())
                    || !key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    || !(states.contains_key(instance)
                        || project
                            .plugin_devices()
                            .any(|(_, _, _, device)| device.instance_id == instance))
                {
                    return Err("Unknown plug-in instance or invalid field.".into());
                }
                let pin = target.binding_id.as_deref().ok_or("Missing binding ID.")?;
                if pin.len() != 64
                    || !pin
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    || !pins.insert((index, pin.to_owned()))
                    || target.min >= target.max
                    || !(target.max - target.min).is_finite()
                {
                    return Err("Invalid or duplicate plug-in binding or range.".into());
                }
                // Field existence, type and grants require the current adapter.
                // A saved reference alone must never start or bind one.
            } else {
                if target.binding_id.is_some() || target.address.starts_with("macro:") {
                    return Err("Macro nesting and non-plug-in binding IDs are invalid.".into());
                }
                let field = project_definition(project, &target.address)
                    .ok_or("Unknown project parameter in macro.")?;
                target.map(&field, control.value)?;
            }
            control.targets.push(target);
        }
        r.at = previous_line;
        project.parameter_macros = self.controls;
        Ok(())
    }
}

#[cfg(test)]
#[path = "parameter_macros/tests.rs"]
mod tests;
