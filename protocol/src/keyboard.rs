//! Keyboard settings shared by the desktop editor and trusted action batches.
pub mod actions;
pub mod editor;
pub mod mapping;
pub mod presets;
pub mod zoom;
use crate::conditions;
use crate::live::{MidiAction, MidiInput, valid_targets};
use actions::{Binding, Keymap, Trigger};
use mapping::Mapping;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
pub const BASE: &str = "default";

pub fn next_id(keys: &Keymap) -> String {
    (1..)
        .map(|n| format!("binding-{n}"))
        .find(|id| keys.iter().all(|b| b.id != *id))
        .unwrap()
}

pub fn identify(keys: &mut Keymap) -> Result<(), String> {
    let mut ids = HashSet::new();
    for b in keys.iter().filter(|b| !b.id.is_empty()) {
        if !ids.insert(b.id.clone()) {
            return Err(format!("Duplicate binding ID '{}'", b.id));
        }
    }
    let mut next = 1;
    for b in keys.iter_mut().filter(|b| b.id.is_empty()) {
        loop {
            b.id = format!("binding-{next}");
            next += 1;
            if ids.insert(b.id.clone()) {
                break;
            }
        }
    }
    Ok(())
}
pub const COMMANDS: &[&str] = &[
    "layer.activate",
    "layer.toggle",
    "layer.hold",
    "layer.oneshot",
    "layer.push",
    "layer.pop",
    "layer.reset",
    "layer.next",
    "layer.previous",
    "midi.note",
    "midi.note_on",
    "midi.note_off",
    "midi.chord",
    "midi.cc",
    "midi.program_change",
    "midi.pitch_bend",
    "midi.aftertouch",
    "midi.sustain",
    "midi.octave",
    "midi.transpose",
    "midi.velocity",
    "midi.channel",
    "midi.target",
    "midi.panic",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fallback {
    #[default]
    Inherit,
    Block,
    Passthrough,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Midi {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub targets: Option<Vec<String>>,
    pub channel: u8,
    pub velocity: u8,
    pub octave: i16,
    pub transpose: i16,
}

impl Default for Midi {
    fn default() -> Self {
        Self {
            target: "selected_track".into(),
            targets: None,
            channel: 1,
            velocity: 100,
            octave: 0,
            transpose: 0,
        }
    }
}

pub fn performance(command: &str) -> Option<MidiAction> {
    Some(match command {
        "midi.note" | "midi.note_on" => MidiAction::NoteOn,
        "midi.chord" => MidiAction::Chord,
        "midi.cc" => MidiAction::Cc,
        "midi.program_change" => MidiAction::ProgramChange,
        "midi.pitch_bend" => MidiAction::PitchBend,
        "midi.aftertouch" => MidiAction::Aftertouch,
        "midi.sustain" => MidiAction::Sustain,
        _ => return None,
    })
}

impl Midi {
    pub fn input(
        &self,
        action: MidiAction,
        args: &Value,
        window: &str,
        id: &str,
    ) -> Result<MidiInput, String> {
        let mut message = if args.is_null() {
            json!({})
        } else {
            args.clone()
        };
        let fields = message.as_object_mut().ok_or("Expected a JSON object")?;
        if fields.iter().any(|(key, value)| {
            value.is_null()
                || !(action.fields().contains(&key.as_str())
                    || matches!(key.as_str(), "channel" | "target" | "targets"))
        }) {
            return Err("Unexpected or null MIDI binding field".into());
        }
        if !fields.contains_key("target") && !fields.contains_key("targets") {
            if let Some(targets) = &self.targets {
                fields.insert("targets".into(), json!(targets));
            } else {
                fields.insert(
                    "target".into(),
                    json!(if self.target.is_empty() {
                        "selected_track"
                    } else {
                        &self.target
                    }),
                );
            }
        }
        fields.entry("channel").or_insert(json!(self.channel));
        if action.is_note() {
            fields.entry("velocity").or_insert(json!(self.velocity));
        }
        message["action"] = json!(action);
        message["source"] = json!("keyboard");
        message["window"] = json!(window);
        message["trigger_id"] = json!(id);
        let mut input: MidiInput = serde_json::from_value(message).map_err(|e| e.to_string())?;
        input.validate()?;
        for note in input
            .note
            .iter_mut()
            .chain(input.notes.iter_mut().flatten())
        {
            let pitch = i16::from(*note) + self.octave * 12 + self.transpose;
            if !(0..=127).contains(&pitch) {
                return Err("Transposition would put a pitch outside 0 to 127".into());
            }
            *note = pitch as u8;
        }
        Ok(input)
    }

    pub fn valid(&self) -> bool {
        (1..=16).contains(&self.channel)
            && (1..=127).contains(&self.velocity)
            && (-10..=10).contains(&self.octave)
            && (-127..=127).contains(&self.transpose)
            && match &self.targets {
                Some(targets) => self.target.is_empty() && valid_targets(targets),
                None => self.target.is_empty() || valid_targets(std::slice::from_ref(&self.target)),
            }
    }

    pub fn pitch(&self, args: &Value) -> Option<u8> {
        let pitch = args["note"]
            .as_i64()?
            .checked_add(i64::from(self.octave * 12 + self.transpose))?;
        (0..=127).contains(&pitch).then_some(pitch as u8)
    }

    pub fn change(&mut self, command: &str, args: &Value) {
        let adjust = |current: i16, min, max| {
            args["value"]
                .as_i64()
                .or_else(|| {
                    args["delta"]
                        .as_i64()
                        .map(|d| i64::from(current).saturating_add(d))
                })
                .unwrap_or(i64::from(current))
                .clamp(min, max) as i16
        };
        match command {
            "midi.octave" => self.octave = adjust(self.octave, -10, 10),
            "midi.transpose" => self.transpose = adjust(self.transpose, -127, 127),
            "midi.velocity" => self.velocity = adjust(self.velocity.into(), 1, 127) as u8,
            "midi.channel" => self.channel = adjust(self.channel.into(), 1, 16) as u8,
            "midi.target" => {
                self.target = args["target"].as_str().unwrap_or_default().into();
                self.targets = args
                    .get("targets")
                    .and_then(|v| serde_json::from_value(v.clone()).ok());
            }
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layer {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub extends: Option<String>,
    pub fallback: Fallback,
    pub when: String,
    pub midi: Midi,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mapping: Option<Mapping>,
    pub bindings: Keymap,
}

impl Layer {
    pub fn title(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.id
        } else {
            &self.name
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryKeyboard {
    keys: Keymap,
    zoom_bindings: Keymap,
    layers: Vec<Layer>,
}

// Read this preset only when creating settings or explicitly restoring defaults.
// A saved list, including an empty one, always replaces the entire preset.
static FACTORY: std::sync::LazyLock<FactoryKeyboard> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/keyboard.json"))
        .expect("Invalid bundled keyboard preset")
});

pub fn keys() -> Keymap {
    FACTORY.keys.clone()
}

pub fn layers() -> Vec<Layer> {
    FACTORY.layers.clone()
}

pub fn validate(keys: &Keymap, layers: &[Layer]) -> Result<(), String> {
    let mut parents = HashMap::new();
    for layer in layers {
        if layer.id.trim().is_empty()
            || layer.id == BASE
            || parents
                .insert(layer.id.as_str(), layer.extends.as_deref())
                .is_some()
        {
            return Err(format!("Invalid or duplicate layer ID '{}'", layer.id));
        }
        conditions::validate(&layer.when)?;
        if !layer.midi.valid() {
            return Err(format!("Invalid MIDI defaults for '{}'", layer.id));
        }
        if let Some(mapping) = &layer.mapping {
            mapping.validate()?;
        }
    }
    let mut checked = HashSet::from([BASE]);
    for b in keys.iter().chain(layers.iter().flat_map(|l| &l.bindings)) {
        if b.tap_hold.is_some()
            || b.command == "layer.oneshot"
            || b.command == actions::CLOSE_LAST_FLOATING_WINDOW
            || contains_escape(&b.key)
        {
            check_binding(b)?;
            check_targets(b, |id| id == BASE || parents.contains_key(id))?;
        }
    }
    for layer in layers {
        let mut path = HashSet::new();
        let mut next = Some(layer.id.as_str());
        while let Some(id) = next {
            if checked.contains(id) {
                break;
            }
            if !path.insert(id) {
                return Err(format!("Layer inheritance cycle at '{id}'"));
            }
            next = *parents
                .get(id)
                .ok_or_else(|| format!("Unknown parent layer '{id}'"))?;
        }
        checked.extend(path);
    }
    Ok(())
}

pub fn check_targets(b: &Binding, exists: impl Fn(&str) -> bool) -> Result<(), String> {
    let hold = b.tap_hold.as_ref().map(|t| t.layer.as_str());
    let switch = b.args["layer"].as_str().filter(|_| {
        matches!(
            b.command.as_str(),
            "layer.activate" | "layer.toggle" | "layer.push" | "layer.hold" | "layer.oneshot"
        )
    });
    for id in hold.into_iter().chain(switch) {
        if !exists(id) {
            return Err(format!("Unknown layer '{id}'"));
        }
    }
    Ok(())
}

fn contains_escape(key: &str) -> bool {
    key.split_whitespace()
        .any(|s| s.split('+').any(|item| item.eq_ignore_ascii_case("escape")))
}

/// Cancellation always has first refusal. Only a plain press may use the
/// otherwise reserved key, including in layers and imported presets.
pub fn binding_key(b: &Binding) -> Result<String, String> {
    let key = normalize(&b.key)?;
    let close = b.command == actions::CLOSE_LAST_FLOATING_WINDOW;
    if contains_escape(&key) && !(close && key == "escape") {
        return Err("Escape is reserved for cancellation and Close last floating window.".into());
    }
    if close && (b.trigger != Trigger::Press || b.tap_hold.is_some()) {
        return Err("Close last floating window requires a press binding.".into());
    }
    Ok(key)
}

pub fn check_binding(b: &Binding) -> Result<(), String> {
    binding_key(b)?;
    conditions::validate(&b.when)?;
    check_args(b)
}

pub fn check_args(b: &Binding) -> Result<(), String> {
    if let Some(tap) = &b.tap_hold {
        if b.trigger != Trigger::Press || b.command == "layer.hold" {
            return Err("Tap-Hold needs a press binding with a valid tap action".into());
        }
        if tap.layer.trim().is_empty() || !(1..=5000).contains(&tap.threshold_ms) {
            return Err("Choose a hold layer and a threshold from 1 to 5000 ms".into());
        }
    }
    if !b.args.is_null() && !b.args.is_object() {
        return Err("Expected a JSON object".into());
    }
    let a = &b.args;
    if b.command == actions::CLOSE_LAST_FLOATING_WINDOW
        && a.as_object().is_some_and(|fields| !fields.is_empty())
    {
        return Err("Close last floating window takes no arguments.".into());
    }
    // Desktop silence actions choose their scope by ID. Never discard a track
    // argument and dispatch a global request instead.
    if a.as_object().is_some_and(|fields| !fields.is_empty())
        && matches!(
            actions::resolve(&b.command),
            Some(actions::Action::StopSounds | actions::Action::StopTrackSounds)
        )
    {
        return Err("Silence shortcuts take no arguments.".into());
    }
    if let Some(action) = performance(&b.command) {
        return Midi::default()
            .input(action, a, "main", "check")
            .map(|_| ());
    }
    if !a.is_null() && actions::resolve(&b.command).is_some_and(actions::Action::is_wrapper) {
        return actions::wrapper_instance(a)
            .map(|_| ())
            .map_err(str::to_owned);
    }
    let number = |field: &str, min, max| {
        if a[field].as_i64().is_some_and(|n| (min..=max).contains(&n)) {
            Ok(())
        } else {
            Err(format!("Expected {field} between {min} and {max}"))
        }
    };
    let text = |field: &str| {
        if a[field].as_str().is_some_and(|s| !s.trim().is_empty()) {
            Ok(())
        } else {
            Err(format!("Expected a nonempty {field}"))
        }
    };
    match b.command.as_str() {
        "layer.activate" | "layer.toggle" | "layer.push" | "layer.hold" | "layer.oneshot" => {
            if b.trigger == Trigger::Release && b.command == "layer.hold" {
                return Err("Layer hold needs a key press".into());
            }
            text("layer")
        }
        "midi.note_off" if a.get("note").is_some() => number("note", 0, 127),
        "midi.target" => {
            if a.get("target").is_none() && a.get("targets").is_none() {
                return Err("Specify target or targets".into());
            }
            Midi::default()
                .input(MidiAction::Sustain, a, "main", "check")
                .map(|_| ())
        }

        "midi.octave" | "midi.transpose" | "midi.velocity" | "midi.channel" => {
            if a.get("delta").is_some() {
                if a.get("value").is_some() {
                    return Err("Specify either delta or value".into());
                }
                return number("delta", -254, 254);
            }
            match b.command.as_str() {
                "midi.octave" => number("value", -10, 10),
                "midi.velocity" => number("value", 1, 127),
                "midi.channel" => number("value", 1, 16),
                _ => number("value", -127, 127),
            }
        }
        _ if b.command.is_empty() => Err("Missing command".into()),
        _ => Ok(()),
    }
}

// Keep the wire vocabulary independent of a GUI dependency. The desktop
// test checks every non-modifier key against the event adapter.
fn valid_key(key: &str) -> bool {
    (key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric())
        || key.strip_prefix('f').is_some_and(|n| {
            !n.starts_with('0') && n.parse::<u8>().is_ok_and(|i| (1..=35).contains(&i))
        })
        || matches!(
            key,
            "down"
                | "left"
                | "right"
                | "up"
                | "escape"
                | "tab"
                | "backspace"
                | "enter"
                | "insert"
                | "delete"
                | "home"
                | "end"
                | "pageup"
                | "pagedown"
                | "copy"
                | "cut"
                | "paste"
                | "space"
                | "colon"
                | "comma"
                | "minus"
                | "period"
                | "plus"
                | "equals"
                | "semicolon"
                | "backslash"
                | "slash"
                | "pipe"
                | "questionmark"
                | "exclamationmark"
                | "openbracket"
                | "closebracket"
                | "opencurlybracket"
                | "closecurlybracket"
                | "backtick"
                | "quote"
                | "browserback"
                | "intlbackslash"
        )
}

pub fn normalize(sequence: &str) -> Result<String, String> {
    let mut result = Vec::new();
    for stroke in sequence.split_whitespace() {
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        let mut key = None;
        for item in stroke.split('+') {
            let lower = item.to_ascii_lowercase();
            match lower.as_str() {
                "ctrl" | "control" | "cmd" if !ctrl => ctrl = true,
                "alt" if !alt => alt = true,
                "shift" if !shift => shift = true,
                _ if key.is_none() && valid_key(&lower) => key = Some(lower),
                _ if key.is_none() => return Err(format!("Unknown key '{item}'")),
                _ => return Err(format!("Invalid key combination '{stroke}'")),
            }
        }
        let key = key.ok_or_else(|| format!("Expected a key in '{stroke}'"))?;
        result.push(format!(
            "{}{}{}{}",
            if ctrl { "ctrl+" } else { "" },
            if alt { "alt+" } else { "" },
            if shift { "shift+" } else { "" },
            key
        ));
    }
    if result.is_empty() || result.len() > 8 {
        return Err("Enter between one and eight key combinations.".into());
    }
    Ok(result.join(" "))
}
