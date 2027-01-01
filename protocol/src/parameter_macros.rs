//! A project macro is a base-value control. Its targets are stable parameter
//! addresses, never other macros, automation samples or live host grants.
use crate::{
    Project,
    media::ClipParameter,
    parameters::{Definition, Kind, Parameter, ParameterValue, Provider},
    routing::SendRoute,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MAX_MACROS: usize = 128;
pub const MAX_TARGETS: usize = 128;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParameterMacro {
    pub id: String,
    pub name: String,
    pub value: f64,
    pub targets: Vec<MacroTarget>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MacroTarget {
    pub address: String,
    pub min: f64,
    pub max: f64,
    pub reverse: bool,
    /// Pins the resolved plug-in field and write route. Never a capability.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binding_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum MacroChange {
    /// Start at zero without writing any target.
    Add {
        id: String,
        name: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Delete {
        id: String,
    },
    /// Use native endpoints, 0 and 1 for switches, or zero-based choice indices.
    Bind {
        id: String,
        address: String,
        min: f64,
        max: f64,
        reverse: bool,
        /// Copy macro_binding_id from the current plug-in row. Omit for project fields.
        #[serde(skip_serializing_if = "Option::is_none")]
        binding_id: Option<String>,
    },
    /// Change only the mapping. The next set_parameter applies it.
    Remap {
        id: String,
        address: String,
        min: f64,
        max: f64,
        reverse: bool,
    },
    /// Removing a mapping leaves its last written value intact.
    Unbind {
        id: String,
        address: String,
    },
}

impl MacroChange {
    pub fn id(&self) -> &str {
        match self {
            Self::Add { id, .. }
            | Self::Rename { id, .. }
            | Self::Delete { id }
            | Self::Bind { id, .. }
            | Self::Remap { id, .. }
            | Self::Unbind { id, .. } => id,
        }
    }

    pub fn address(&self) -> Option<&str> {
        match self {
            Self::Bind { address, .. }
            | Self::Remap { address, .. }
            | Self::Unbind { address, .. } => Some(address),
            _ => None,
        }
    }
}

impl ParameterMacro {
    pub fn resolve<'a>(project: &'a Project, address: &str) -> Option<&'a Self> {
        let id = address.strip_prefix("macro:")?;
        project.parameter_macros.iter().find(|m| m.id == id)
    }

    pub fn address(&self) -> String {
        format!("macro:{}", self.id)
    }

    pub fn describe(&self) -> Value {
        let mut row = Definition {
            key: self.id.clone(),
            provider: Provider::Macro,
            source: json!(self.id),
            kind: Kind::Scalar,
            unit: Some("normalized".into()),
            min: Some(0.),
            max: Some(1.),
            step: None,
            choices: vec![],
            readable: true,
            writable: true,
            automatable: false,
            realtime: false,
            undoable: true,
        }
        .describe(self.address(), Some(json!(self.value)));
        row["macro_id"] = json!(self.id);
        row["title"] = json!(self.name);
        row["target_count"] = json!(self.targets.len());
        row
    }

    pub fn uses_plugins(&self) -> bool {
        self.targets.iter().any(|t| t.binding_id.is_some())
    }
}

/// Send and media rows predate Definition. Read their actual descriptor limits,
/// including enum order, instead of duplicating the catalog's native ranges.
pub fn project_definition(project: &Project, address: &str) -> Option<Definition> {
    if let Some((_, parameter)) = Parameter::resolve(project, address) {
        return Some(parameter.definition());
    }
    let row = if let Some((track, send)) = SendRoute::resolve(project, address) {
        send.describe(track)
    } else {
        let (track, clip, key) = ClipParameter::resolve(project, address)?;
        key.describe(track, clip, clip.media.as_ref()?)
    };
    Some(Definition {
        key: row["key"].as_str()?.to_owned(),
        provider: Provider::Track,
        source: json!(address),
        kind: serde_json::from_value(row["type"].clone()).ok()?,
        unit: row["unit"].as_str().map(str::to_owned),
        min: row["min"].as_f64(),
        max: row["max"].as_f64(),
        step: row["step"].as_f64(),
        choices: serde_json::from_value(row["choices"].clone()).unwrap_or_default(),
        readable: row.get("value").is_some(),
        writable: row["writable"].as_bool()?,
        automatable: row["automatable"].as_bool()?,
        realtime: false,
        undoable: true,
    })
}

/// A bounded domain makes the initial binding usable without guessing a unit.
pub fn bounds(field: &Definition) -> Option<(f64, f64)> {
    if !field.readable || !field.writable || !field.undoable || field.provider == Provider::Window {
        return None;
    }
    let (lo, mut hi) = match field.kind {
        Kind::Scalar | Kind::Integer => (field.min?, field.max?),
        Kind::Boolean => (0., 1.),
        Kind::Enum => (0., field.choices.len().checked_sub(1)? as f64),
        _ => return None,
    };
    if matches!(field.kind, Kind::Scalar | Kind::Integer)
        && let Some(step) = field.step
        && field.snap(hi) != hi
        && !(field.kind == Kind::Scalar && field.accepts(&ParameterValue::Number(hi)))
    {
        let snapped = field.snap(hi);
        hi = if snapped > hi {
            snapped - step
        } else {
            snapped
        };
    }
    (lo < hi && (hi - lo).is_finite()).then_some((lo, hi))
}

impl MacroTarget {
    /// Convert from a normalized position once, before staging any writes.
    /// Validate both endpoints even when only one is used by this gesture.
    pub fn map(&self, field: &Definition, position: f64) -> Result<ParameterValue, String> {
        let (lo, hi) = bounds(field).ok_or("Expected a bounded, writable, reversible field.")?;
        if !(0.0..=1.0).contains(&position)
            || !(lo <= self.min && self.min < self.max && self.max <= hi)
        {
            return Err("Invalid macro position or target range.".into());
        }
        let typed = |n: f64| {
            let value = match field.kind {
                Kind::Scalar => ParameterValue::Number(n),
                Kind::Integer if n.fract() == 0. && n.abs() < (1_u64 << 53) as f64 => {
                    ParameterValue::Integer(n as i64)
                }
                Kind::Boolean if n == 0. || n == 1. => ParameterValue::Switch(n == 1.),
                Kind::Enum if n.fract() == 0. => {
                    ParameterValue::Text(field.choices.get(n as usize)?.clone())
                }
                _ => return None,
            };
            field.accepts(&value).then_some(value)
        };
        let error = "Macro endpoints and values must follow the target type and step.";
        let min = typed(self.min).ok_or(error)?;
        let max = typed(self.max).ok_or(error)?;
        // Complementary switches must remain opposite even at the midpoint.
        if field.kind == Kind::Boolean {
            return Ok(ParameterValue::Switch((position >= 0.5) ^ self.reverse));
        }
        let fraction = if self.reverse {
            1. - position
        } else {
            position
        };
        if fraction == 0. {
            return Ok(min);
        }
        if fraction == 1. {
            return Ok(max);
        }
        let raw = fraction.mul_add(self.max - self.min, self.min);
        let snapped = match field.kind {
            Kind::Enum => raw.round(),
            Kind::Integer if field.step.is_none() => raw.round(),
            _ => field.snap(raw),
        };
        typed(snapped.clamp(self.min, self.max)).ok_or_else(|| error.into())
    }
}

#[cfg(test)]
mod tests;
