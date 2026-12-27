//! Keyboard settings shared by the desktop editor and trusted action batches.
pub mod actions;
use crate::conditions;
use actions::{Binding, Keymap, Trigger};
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
    "layer.push",
    "layer.pop",
    "layer.reset",
    "layer.next",
    "layer.previous",
    "midi.note",
    "midi.note_on",
    "midi.note_off",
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
    pub target: String,
    pub channel: u8,
    pub velocity: u8,
    pub octave: i16,
    pub transpose: i16,
}

impl Default for Midi {
    fn default() -> Self {
        Self {
            target: "selected_track".into(),
            channel: 1,
            velocity: 100,
            octave: 0,
            transpose: 0,
        }
    }
}

impl Midi {
    pub fn valid(&self) -> bool {
        (1..=16).contains(&self.channel)
            && (1..=127).contains(&self.velocity)
            && (-10..=10).contains(&self.octave)
            && (-127..=127).contains(&self.transpose)
            && !self.target.trim().is_empty()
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
                if let Some(target) = args["target"].as_str().filter(|s| !s.trim().is_empty()) {
                    self.target = target.into()
                }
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

pub fn keys() -> Keymap {
    let mut keys = actions::defaults();
    for (key, command, layer, trigger) in [
        ("f8", "layer.toggle", "piano", Trigger::Press),
        ("f9", "layer.hold", "drums", Trigger::Hold),
    ] {
        keys.push(Binding {
            id: format!("switch-{layer}"),
            key: key.into(),
            command: command.into(),
            args: json!({"layer":layer}),
            trigger,
            ..Default::default()
        });
    }
    keys
}

pub fn layers() -> Vec<Layer> {
    let mut piano = Layer {
        id: "piano".into(),
        name: "Piano".into(),
        ..Default::default()
    };
    let mut drums = Layer {
        id: "drums".into(),
        name: "Drums".into(),
        ..Default::default()
    };
    drums.midi.channel = 10;
    for (layer, chars, first) in [
        (&mut piano, "awsedftgyhujkolp", 60),
        (&mut drums, "asdfghjkl", 36),
    ] {
        for (offset, key) in chars.chars().enumerate() {
            layer.bindings.push(Binding {
                id: format!("{}-{key}", layer.id),
                key: key.to_string(),
                command: "midi.note".into(),
                args: json!({"note":first+offset}),
                physical: true,
                ..Default::default()
            });
        }
    }
    for (key, delta) in [("z", -1), ("x", 1)] {
        piano.bindings.push(Binding {
            id: format!("octave-{key}"),
            key: key.into(),
            command: "midi.octave".into(),
            args: json!({"delta":delta}),
            physical: true,
            ..Default::default()
        });
    }
    vec![piano, drums]
}

pub fn validate(layers: &[Layer]) -> Result<(), String> {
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
    }
    let mut checked = HashSet::from([BASE]);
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

pub fn check_binding(b: &Binding) -> Result<(), String> {
    let key = normalize(&b.key)?;
    if key
        .split_whitespace()
        .any(|s| s.rsplit('+').next() == Some("escape"))
    {
        return Err("Escape is reserved for cancellation and layer reset".into());
    }
    conditions::validate(&b.when)?;
    check_args(b)
}

pub fn check_args(b: &Binding) -> Result<(), String> {
    if !b.args.is_null() && !b.args.is_object() {
        return Err("Expected a JSON object".into());
    }
    let a = &b.args;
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
        "layer.activate" | "layer.toggle" | "layer.push" | "layer.hold" => {
            if b.trigger == Trigger::Release && b.command == "layer.hold" {
                return Err("Layer hold needs a key press".into());
            }
            text("layer")
        }
        "midi.note" | "midi.note_on" => {
            number("note", 0, 127)?;
            if a.get("velocity").is_some() {
                number("velocity", 1, 127)?;
            }
            if a.get("channel").is_some() {
                number("channel", 1, 16)?;
            }
            if a.get("target").is_some() {
                text("target")?;
            }
            Ok(())
        }
        "midi.note_off" if a.get("note").is_some() => number("note", 0, 127),
        "midi.target" => text("target"),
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
