//! Patch only the declaration or binding the caller changed. Source order is
//! independent of ownership, so deletion also handles forward references.
use super::{Text, code, quoted};
use crate::{
    model::{
        Project, identifier,
        parameter_macros::{MacroChange, MacroTarget, ParameterMacro},
    },
    plugin_state::Index,
};
use std::collections::BTreeMap;

pub(crate) fn validate_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
        return Err("Use a nonblank, single-line macro name of at most 256 bytes.".into());
    }
    Ok(())
}

fn header(id: &str, value: f64, name: &str) -> String {
    format!("parameter_macro {id} {value} {}", quoted(name))
}

fn mapping(id: &str, target: &MacroTarget) -> Result<String, String> {
    let MacroTarget {
        address,
        min,
        max,
        reverse,
        binding_id,
    } = target;
    // Do not let a wire value introduce syntax, even before the full parse.
    if address.is_empty()
        || !address
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b":._-".contains(&b))
        || !min.is_finite()
        || !max.is_finite()
        || min >= max
    {
        return Err("Invalid macro address or range.".into());
    }
    let direction = if *reverse { "reverse" } else { "forward" };
    let mut row = format!("macro_target {id} {address} {min} {max} {direction}");
    if let Some(pin) = binding_id {
        if pin.len() != 64 || !pin.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Invalid macro binding ID.".into());
        }
        row.push(' ');
        row.push_str(pin);
    }
    Ok(row)
}

fn append(text: &mut Text, row: String) -> Result<(), String> {
    let at = text
        .lines
        .iter()
        .position(|line| code(line) == "finish")
        .ok_or("Missing finish.")?;
    text.insert(at, format!("{row}{}", text.newline));
    Ok(())
}

fn locate(text: &Text, kind: &str, id: &str, address: Option<&str>) -> Result<usize, String> {
    text.lines
        .iter()
        .position(|line| {
            let mut words = code(line).split_whitespace();
            words.next() == Some(kind)
                && words.next() == Some(id)
                && address.is_none_or(|a| words.next() == Some(a))
        })
        .ok_or_else(|| "Missing macro declaration or target.".into())
}

pub(crate) fn change(
    project: &Project,
    source: &str,
    change: &MacroChange,
) -> Result<String, String> {
    use MacroChange::*;
    let id = change.id();
    if !identifier(id) {
        return Err("Invalid macro ID.".into());
    }
    let mut text = Text::new(source, project);
    let current = project.parameter_macros.iter().find(|m| m.id == id);
    if let Add { name, .. } = change {
        if current.is_some() {
            return Err("Duplicate parameter macro.".into());
        }
        validate_name(name)?;
        append(&mut text, header(id, 0., name))?;
        return Ok(text.finish(None).source);
    }
    let control = current.ok_or("Unknown parameter macro.")?;
    match change {
        Add { .. } => unreachable!(),
        Rename { name, .. } => {
            validate_name(name)?;
            if control.name != *name {
                let line = locate(&text, "parameter_macro", id, None)?;
                text.replace(line, &header(id, control.value, name));
            }
        }
        Delete { .. } => {
            for line in 1..text.lines.len() {
                let mut words = code(text.lines[line]).split_whitespace();
                if matches!(words.next(), Some("parameter_macro" | "macro_target"))
                    && words.next() == Some(id)
                {
                    text.replace(line, "");
                }
            }
        }
        Bind {
            address,
            min,
            max,
            reverse,
            binding_id,
            ..
        } => {
            let target = MacroTarget {
                address: address.clone(),
                min: *min,
                max: *max,
                reverse: *reverse,
                binding_id: binding_id.clone(),
            };
            append(&mut text, mapping(id, &target)?)?;
        }
        Remap {
            address,
            min,
            max,
            reverse,
            ..
        } => {
            let previous = control
                .targets
                .iter()
                .find(|t| t.address == *address)
                .ok_or("Unknown macro target.")?;
            let next = MacroTarget {
                min: *min,
                max: *max,
                reverse: *reverse,
                ..previous.clone()
            };
            if &next != previous {
                let line = locate(&text, "macro_target", id, Some(address))?;
                text.replace(line, &mapping(id, &next)?);
            }
        }
        Unbind { address, .. } => {
            let line = locate(&text, "macro_target", id, Some(address))?;
            text.replace(line, "");
        }
    }
    Ok(text.finish(None).source)
}

/// The ordinary project transaction has already staged base edits. Look up
/// declarations again because inserting a missing property shifts later rows.
pub(crate) fn apply(
    project: &Project,
    source: &str,
    control: &ParameterMacro,
    value: f64,
    references: &Index,
) -> Result<String, String> {
    let mut text = Text::new(source, project);
    if value != control.value {
        let line = locate(&text, "parameter_macro", &control.id, None)?;
        text.replace(line, &header(&control.id, value, &control.name));
    }
    if !references.is_empty() {
        let mut rows = BTreeMap::new();
        for (line, &raw) in text.lines.iter().enumerate() {
            let mut words = code(raw).split_whitespace();
            if words.next() == Some("plugin_state")
                && let Some(instance) = words.next()
            {
                rows.insert(instance, line);
            }
        }
        for (id, state) in references {
            let declaration = state.declaration(id);
            if let Some(&line) = rows.get(id.as_str()) {
                text.replace(line, &declaration);
            } else {
                append(&mut text, declaration)?;
            }
        }
    }
    Ok(text.finish(None).source)
}
