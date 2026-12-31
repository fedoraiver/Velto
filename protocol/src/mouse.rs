//! Contextual mouse actions use the same binding rows and expression language as keys.
use crate::{
    conditions,
    keyboard::actions::{Binding, Keymap, Trigger},
};
use serde_json::Value;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    MidiClip,
    MediaClip,
    EmptyLane,
    ArrangementRuler,
    ArrangementLoopBand,
    EmptyRoll,
    Note,
    TrackName,
    PluginDevice,
    PluginCatalog,
    Parameter,
    Divider,
    Automation,
    PianoKey,
}

use Target::*;

/// Each surface supplies hit geometry and object identity. Its suggested action
/// may be a shared desktop command instead of a target-local operation.
pub const CATALOG: &[(Target, &str, &str, &str)] = &[
    (
        MidiClip,
        "midi_clip",
        "clip.open_piano",
        "Open MIDI clip in piano roll",
    ),
    (
        MediaClip,
        "media_clip",
        "clip.open_media",
        "Open media clip editor",
    ),
    (
        EmptyLane,
        "empty_lane",
        "clip.create_at_pointer",
        "Create clip at pointer",
    ),
    (
        ArrangementRuler,
        "arrangement_ruler",
        "velto.deselect",
        "Deselect clip",
    ),
    (
        ArrangementLoopBand,
        "arrangement_loop_band",
        "velto.reset_loop_range",
        "Reset loop range",
    ),
    (
        EmptyRoll,
        "empty_roll",
        "note.create_at_pointer",
        "Create note at pointer",
    ),
    (
        Note,
        "note",
        "note.delete_at_pointer",
        "Delete note at pointer",
    ),
    (TrackName, "track_name", "track.rename", "Rename track"),
    (
        PluginDevice,
        "plugin_device",
        "plugin.open_editor",
        "Open plug-in editor",
    ),
    (
        PluginCatalog,
        "plugin_catalog",
        "plugin.place",
        "Add plug-in to selected track",
    ),
    (Parameter, "parameter", "parameter.reset", "Reset parameter"),
    (Divider, "divider", "divider.reset", "Reset divider"),
    (
        Automation,
        "automation",
        "automation.add_point",
        "Add automation point",
    ),
    (
        PianoKey,
        "piano_key",
        "piano.select_pitch",
        "Select notes of this pitch",
    ),
];

impl Target {
    pub fn is_ruler(self) -> bool {
        matches!(self, ArrangementRuler | ArrangementLoopBand)
    }

    pub fn id(self) -> &'static str {
        CATALOG.iter().find(|row| row.0 == self).unwrap().1
    }

    /// Whether this surface can handle the resolved action directly.
    pub fn owns(self, command: &str) -> bool {
        CATALOG.iter().any(|row| row.0 == self && row.2 == command)
    }
}

pub fn local(command: &str) -> Option<Target> {
    // A desktop command suggested for the ruler can still be bound elsewhere.
    CATALOG
        .iter()
        .find(|row| row.2 == command && !row.0.is_ruler())
        .map(|row| row.0)
}

pub fn defaults() -> Keymap {
    serde_json::from_str(include_str!("../../assets/mouse.json")).expect("Invalid mouse bindings")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Button {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Gesture {
    pub button: Button,
    pub modifiers: Modifiers,
    pub double: bool,
}

pub fn parse(key: &str) -> Option<Gesture> {
    let mut modifiers = Modifiers::default();
    let mut click = None;
    for part in key.trim().split('+') {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "cmd" | "control" if !modifiers.ctrl => modifiers.ctrl = true,
            "shift" if !modifiers.shift => modifiers.shift = true,
            "alt" if !modifiers.alt => modifiers.alt = true,
            "left" if click.is_none() => click = Some((Button::Left, false)),
            "double_left" if click.is_none() => click = Some((Button::Left, true)),
            "right" if click.is_none() => click = Some((Button::Right, false)),
            "double_right" if click.is_none() => click = Some((Button::Right, true)),
            _ => return None,
        }
    }
    let (button, double) = click?;
    Some(Gesture {
        button,
        modifiers,
        double,
    })
}

/// Resolve a primary click.
pub fn resolve<'a>(
    bindings: &'a Keymap,
    view: &Value,
    target: Target,
    modifiers: Modifiers,
    available: impl FnMut(&Binding, &Value) -> bool,
) -> Option<(&'a Binding, Gesture)> {
    resolve_button(bindings, view, target, Button::Left, modifiers, available)
}

/// Single and double clicks compete for the same first click on each button.
/// Resolve the winner before counting clicks so a double cannot perform two edits.
pub fn resolve_button<'a>(
    bindings: &'a Keymap,
    view: &Value,
    target: Target,
    button: Button,
    modifiers: Modifiers,
    mut available: impl FnMut(&Binding, &Value) -> bool,
) -> Option<(&'a Binding, Gesture)> {
    if view["windowFocus"] != true
        || view["textInputFocus"] != false
        || view["terminalFocus"] != false
    {
        return None;
    }
    let mut context = Value::Object(
        conditions::KEYS
            .iter()
            .filter_map(|&key| view.get(key).map(|v| (key.to_owned(), v.clone())))
            .collect(),
    );
    context["mouseTarget"] = Value::from(target.id());
    bindings
        .iter()
        .filter_map(|b| {
            let gesture = parse(&b.key)?;
            if !b.enabled
                || b.trigger != Trigger::Press
                || b.physical
                || b.tap_hold.is_some()
                || gesture.button != button
                || gesture.modifiers != modifiers
                || conditions::evaluate(&b.when, &context) != Ok(true)
            {
                return None;
            }
            let eligible = match local(&b.command) {
                Some(owner) => {
                    target == owner
                        && (b.args.is_null()
                            || b.args.as_object().is_some_and(|obj| obj.is_empty()))
                }
                None => available(b, &context),
            };
            eligible.then_some((b, gesture))
        })
        .max_by_key(|(b, _)| b.priority)
}
