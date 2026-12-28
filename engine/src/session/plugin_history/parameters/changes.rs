//! Structured edits operate on validated public values. Only the adapter
//! knows how to splice a value into its version of the component state.
use super::{
    Binding, Command, Definition, Outcome, ParameterValue, Provider, Value, denied, invalid, json,
};
use crate::model::parameters::{Kind, ParameterChange};
use sha2::{Digest, Sha256};

pub(super) enum Update {
    Set(ParameterValue),
    Edit {
        version: u32,
        binding_id: String,
        change: ParameterChange,
    },
}

impl Update {
    pub(super) fn decode(command: Command) -> Outcome<(String, Self)> {
        match command {
            Command::SetParameter {
                address,
                value,
                record_at: None,
                ..
            } => Ok((address, Self::Set(value))),
            Command::EditPluginParameter {
                address,
                version,
                binding_id,
                change,
                ..
            } => Ok((
                address,
                Self::Edit {
                    version,
                    binding_id,
                    change,
                },
            )),
            _ => Err(invalid(
                "Use only plugin base values for a single instance.",
            )),
        }
    }

    pub(super) fn apply(
        self,
        instance: &str,
        binding: &Binding,
        field: &Definition,
        current: &ParameterValue,
    ) -> Outcome<ParameterValue> {
        let value = match self {
            Self::Set(value) => value,
            Self::Edit {
                version,
                binding_id,
                change,
            } => {
                if version != ParameterChange::VERSION {
                    return Err(invalid("Unsupported parameter edit version."));
                }
                if !editable(field) || binding_id != binding.field_id(instance, field) {
                    return Err(denied());
                }
                amend(current.clone(), change)?
            }
        };
        if !field.accepts(&value) {
            return Err(invalid(format!(
                "Invalid type or constraint for {}.",
                field.key
            )));
        }
        if let (ParameterValue::Order(before), ParameterValue::Order(after)) = (current, &value)
            && (before.len() != after.len() || after.iter().any(|id| !before.contains(id)))
        {
            return Err(invalid("Use each existing item ID exactly once."));
        }
        Ok(value)
    }
}

fn editable(field: &Definition) -> bool {
    field.provider == Provider::PluginState
        && field.writable
        && field.undoable
        && matches!(field.kind, Kind::Curve | Kind::Array)
}

impl Binding {
    // A stale client must not retarget a change across providers, formats,
    // module builds or grants. This digest is a precondition, never a grant.
    fn field_id(&self, instance: &str, field: &Definition) -> String {
        let identity = json!([
            ParameterChange::VERSION,
            Definition::VERSION,
            instance,
            self.module,
            self.class_id,
            self.plugin_version,
            self.plugin_id,
            self.state_version,
            self.registration,
            field
        ]);
        format!("{:x}", Sha256::digest(identity.to_string()))
    }

    pub(super) fn edit_descriptor(&self, instance: &str, field: &Definition) -> Value {
        if !editable(field) {
            return Value::Null;
        }
        let actions = match field.kind {
            Kind::Curve => json!(["insert_point", "move_point", "remove_point"]),
            Kind::Array => json!(["move_item"]),
            _ => return Value::Null,
        };
        json!({"version":ParameterChange::VERSION,"binding_id":self.field_id(instance, field),"actions":actions})
    }
}

fn amend(mut value: ParameterValue, change: ParameterChange) -> Outcome<ParameterValue> {
    use ParameterChange::*;
    match (&mut value, change) {
        (ParameterValue::Points(points), InsertPoint { point }) => {
            let i = points.partition_point(|p| p.x < point.x);
            points.insert(i, point);
        }
        (ParameterValue::Points(points), MovePoint { point }) => {
            let old = points
                .iter_mut()
                .find(|p| p.id == point.id)
                .ok_or_else(|| invalid("Unknown point ID."))?;
            *old = point;
        }
        (ParameterValue::Points(points), RemovePoint { id }) => {
            let i = points
                .iter()
                .position(|p| p.id == id)
                .ok_or_else(|| invalid("Unknown point ID."))?;
            points.remove(i);
        }
        (ParameterValue::Order(order), MoveItem { id, position }) if position < order.len() => {
            let i = order
                .iter()
                .position(|item| item == &id)
                .ok_or_else(|| invalid("Unknown item ID."))?;
            order.remove(i);
            order.insert(position, id);
        }
        _ => return Err(invalid("Unsupported parameter change or position.")),
    }
    Ok(value)
}
