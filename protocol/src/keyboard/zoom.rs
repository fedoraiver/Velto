//! Local navigation gestures. The keyboard action catalog handles discrete steps.
use super::{
    FACTORY,
    actions::{Binding, Keymap, Trigger},
    identify,
};
use crate::{conditions, mouse::Modifiers};
use serde_json::json;

pub fn defaults() -> Keymap {
    FACTORY.zoom_bindings.clone()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Wheel,
    Pinch,
    DragLeft,
    DragMiddle,
    DragRight,
}

pub const INPUTS: &[(Input, &str, &str)] = &[
    (Input::Wheel, "wheel", "Wheel"),
    (Input::Pinch, "pinch", "Pinch"),
    (Input::DragLeft, "drag_left", "Left drag"),
    (Input::DragMiddle, "drag_middle", "Middle drag"),
    (Input::DragRight, "drag_right", "Right drag"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gesture {
    pub input: Input,
    pub modifiers: Modifiers,
}

pub fn parse(key: &str) -> Option<Gesture> {
    let mut modifiers = Modifiers::default();
    let mut input = None;
    for part in key.trim().split('+') {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "cmd" | "control" if !modifiers.ctrl => modifiers.ctrl = true,
            "alt" if !modifiers.alt => modifiers.alt = true,
            "shift" if !modifiers.shift => modifiers.shift = true,
            name if input.is_none() => input = Some(INPUTS.iter().find(|i| i.1 == name)?.0),
            _ => return None,
        }
    }
    Some(Gesture {
        input: input?,
        modifiers,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Scroll,
    ScrollX,
    ScrollY,
    Pan,
    ZoomX,
    ZoomY,
    ZoomBoth,
    ZoomControl,
}

use Operation::*;

pub const COMMANDS: &[(Operation, &str, &str)] = &[
    (Scroll, "view.scroll", "Scroll with the wheel"),
    (ScrollX, "view.scroll_x", "Scroll horizontally"),
    (ScrollY, "view.scroll_y", "Scroll vertically"),
    (Pan, "view.pan", "Drag to pan"),
    (ZoomX, "view.zoom_x", "Zoom horizontally"),
    (ZoomY, "view.zoom_y", "Zoom vertically"),
    (ZoomBoth, "view.zoom_both", "Zoom both axes"),
    (ZoomControl, "view.zoom_control", "Zoom the hovered control"),
];

impl Operation {
    pub fn accepts(self, input: Input) -> bool {
        match input {
            Input::Wheel => self != Pan,
            Input::Pinch => matches!(self, ZoomX | ZoomY | ZoomBoth | ZoomControl),
            Input::DragLeft | Input::DragMiddle | Input::DragRight => self == Pan,
        }
    }
}

fn binding(row: &Binding) -> Result<(Gesture, Operation), String> {
    let gesture = parse(&row.key).ok_or_else(|| format!("Invalid gesture '{}'", row.key))?;
    let operation = COMMANDS
        .iter()
        .find(|c| c.1 == row.command)
        .ok_or_else(|| format!("Unknown navigation command '{}'", row.command))?
        .0;
    if !operation.accepts(gesture.input) {
        return Err(format!("Cannot use '{}' with '{}'", row.key, row.command));
    }
    if row.trigger != Trigger::Press
        || row.tap_hold.is_some()
        || row.physical
        || !(row.args.is_null() || row.args.as_object().is_some_and(|args| args.is_empty()))
    {
        return Err(
            "Navigation gestures require a press without arguments, physical keys or Tap-Hold"
                .into(),
        );
    }
    Ok((gesture, operation))
}

pub fn validate(rows: &mut Keymap) -> Result<(), String> {
    identify(rows)?;
    // A hovered panel need not have keyboard focus. These are the only two
    // context keys supplied by every surface, including detached editors.
    let context = json!({"panel":"","mouseTarget":""});
    for (index, row) in rows.iter().enumerate() {
        binding(row)
            .and_then(|_| conditions::evaluate(&row.when, &context))
            .map_err(|e| format!("zoom_bindings[{index}] ({}): {e}", row.id))?;
    }
    Ok(())
}

/// Winners retain display order. A later row wins at the same priority.
pub fn resolve(
    rows: &[Binding],
    panel: &str,
    target: &str,
    available: impl Fn(Operation) -> bool,
) -> Vec<(Gesture, Operation)> {
    let context = json!({"panel":panel,"mouseTarget":target});
    let mut winners: Vec<(Gesture, Operation, i32)> = Vec::new();
    for row in rows.iter().filter(|row| row.enabled) {
        let Ok((gesture, operation)) = binding(row) else {
            continue;
        };
        if !available(operation) || conditions::evaluate(&row.when, &context) != Ok(true) {
            continue;
        }
        let entry = (gesture, operation, row.priority);
        if let Some(previous) = winners.iter_mut().find(|w| w.0 == gesture) {
            if previous.2 <= row.priority {
                *previous = entry;
            }
        } else {
            winners.push(entry);
        }
    }
    winners.into_iter().map(|(g, op, _)| (g, op)).collect()
}

#[cfg(test)]
mod tests;
