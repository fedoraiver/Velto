//! Panel definitions live in desktop preferences. Layouts only place their stable IDs.
mod buttons;
mod editor;
mod render;

use crate::{
    actions::{self, Binding},
    layout::{Op, Panel},
    music_controls::{Number, Options},
    preferences::Desktop,
    tr,
};
use egui::Color32;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use velto_protocol::parameters::Parameter;

pub(crate) use buttons::{local_action, valid_arguments};
pub use editor::Editor;
pub(crate) use editor::{argument_fields, track_choice};

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Library {
    last_id: u64,
    items: BTreeMap<u64, Definition>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Definition {
    name: String,
    columns: usize,
    base: Option<Panel>,
    last_control: u64,
    controls: Vec<Control>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Control {
    id: u64,
    label: String,
    width: u16,
    height: u16,
    color: Option<Color32>,
    #[serde(default, skip_serializing_if = "Options::is_default")]
    options: Options,
    kind: Kind,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Button {
        binding: Box<Binding>,
        arguments: Value,
    },
    Number(Number),
    Knob(Number),
    Fader(Number),
    Meter(Option<String>),
    Envelope(String),
    Switch(Switch),
    Plugin(Option<crate::plugins::parameters::Binding>),
    Status(String),
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Switch {
    Loop,
    Metronome,
    Track(String),
}

impl Library {
    pub fn all(&self) -> impl Iterator<Item = Panel> + '_ {
        Panel::ALL
            .into_iter()
            .chain(self.items.keys().copied().map(Panel::Custom))
    }

    pub fn contains(&self, panel: Panel) -> bool {
        match panel {
            Panel::Custom(id) => self.items.contains_key(&id),
            _ => true,
        }
    }

    pub fn title(&self, id: u64, zh: bool) -> String {
        self.items
            .get(&id)
            .map(|p| p.name.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{} {id}", tr(zh, "Custom panel")))
    }

    pub fn valid(&self) -> bool {
        self.items.iter().all(|(&id, p)| {
            let mut ids = HashSet::new();
            (1..=self.last_id).contains(&id)
                && (1..=12).contains(&p.columns)
                && !matches!(p.base, Some(Panel::Custom(_)))
                && p.controls.iter().all(|c| {
                    (1..=p.last_control).contains(&c.id)
                        && ids.insert(c.id)
                        && (64..=800).contains(&c.width)
                        && (24..=240).contains(&c.height)
                })
        })
    }
}

impl Desktop {
    fn create_panel(&mut self, template: Option<Panel>, zh: bool) -> Option<Panel> {
        let id = self.panels.last_id.checked_add(1)?;
        let mut definition = match template {
            Some(Panel::Custom(source)) => self.panels.items.get(&source)?.clone(),
            _ => Definition {
                name: String::new(),
                columns: 3,
                base: template,
                last_control: 0,
                controls: vec![],
            },
        };
        if let Some(source) = template {
            definition.name = format!("{} ({})", source.title(zh, &self.panels), tr(zh, "Copy"));
        }
        self.panels.last_id = id;
        self.panels.items.insert(id, definition);
        let panel = Panel::Custom(id);
        self.workspace.apply(Op::Show(panel));
        Some(panel)
    }

    fn delete_panel(&mut self, id: u64) {
        self.panels.items.remove(&id);
        self.workspace.forget(Panel::Custom(id));
        for layout in self.layouts.values_mut() {
            layout.forget(Panel::Custom(id));
        }
    }
}

impl Definition {
    fn add(&mut self, kind: Kind) -> Option<u64> {
        self.last_control = self.last_control.checked_add(1)?;
        self.controls.push(Control {
            id: self.last_control,
            label: String::new(),
            width: match kind {
                Kind::Fader(_) | Kind::Knob(_) | Kind::Meter(_) | Kind::Plugin(_) => 220,
                Kind::Envelope(_) => 284,
                _ => 144,
            },
            height: match kind {
                Kind::Knob(_) => 52,
                Kind::Envelope(_) => 64,
                _ => 32,
            },
            color: None,
            options: Options::default(),
            kind,
        });
        Some(self.last_control)
    }
}

impl Kind {
    fn choices() -> [Self; 9] {
        [
            Self::Button {
                binding: Box::default(),
                arguments: json!({}),
            },
            Self::Number(Number::Tempo),
            Self::Knob(Number::MasterGain),
            Self::Fader(Number::MasterGain),
            Self::Meter(None),
            Self::Envelope(String::new()),
            Self::Switch(Switch::Metronome),
            Self::Status("track".into()),
            Self::Plugin(None),
        ]
    }
    fn name(&self) -> &'static str {
        match self {
            Self::Button { .. } => "Button",
            Self::Number(_) => "Number",
            Self::Knob(_) => "Knob",
            Self::Fader(_) => "Fader",
            Self::Meter(_) => "Level meter",
            Self::Envelope(_) => "Envelope",
            Self::Switch(_) => "Switch",
            Self::Status(_) => "Read-only status",
            Self::Plugin(_) => "Plug-in parameter",
        }
    }
}

fn binding_label(address: &str, zh: bool) -> String {
    if let Some(id) = address
        .strip_prefix("send:")
        .and_then(|s| s.strip_suffix(":gain"))
    {
        return format!("{id} · {}", tr(zh, "Send gain (dB)"));
    }
    let Some((id, key)) = address
        .strip_prefix("track:")
        .and_then(|s| s.split_once(':'))
    else {
        return address.to_owned();
    };
    let name = match Parameter::from_key(key) {
        Some(Parameter::Gain) => "Gain (dB)",
        Some(Parameter::Pan) => "Pan",
        Some(Parameter::Mute) => "Mute",
        Some(Parameter::Solo) => "Solo",
        None => return address.to_owned(),
    };
    format!("{id} · {}", tr(zh, name))
}

impl Control {
    fn title(&self, registry: &[Value], zh: bool) -> String {
        if !self.label.trim().is_empty() {
            return self.label.clone();
        }
        match &self.kind {
            Kind::Button { binding, .. } => {
                if let Some(a) = buttons::local_action(&binding.command) {
                    return tr(zh, a.name());
                }
                if binding.command.is_empty() {
                    return tr(zh, "Choose action");
                }
                registry
                    .iter()
                    .find(|a| a["id"] == binding.command)
                    .map(|a| buttons::descriptor_name(a, zh))
                    .unwrap_or_else(|| binding.command.clone())
            }
            Kind::Number(Number::Track(address))
            | Kind::Knob(Number::Track(address))
            | Kind::Fader(Number::Track(address))
            | Kind::Switch(Switch::Track(address)) => binding_label(address, zh),
            Kind::Number(p) | Kind::Knob(p) | Kind::Fader(p) => tr(zh, p.name()),
            Kind::Meter(track) => track.clone().unwrap_or_else(|| tr(zh, "Master")),
            Kind::Envelope(address) if address.is_empty() => tr(zh, "Envelope"),
            Kind::Envelope(address) => binding_label(address, zh),
            Kind::Switch(p) => tr(zh, p.name()),
            Kind::Status(key) => tr(zh, key),
            Kind::Plugin(b) => b
                .as_ref()
                .map(|b| b.label().to_owned())
                .unwrap_or_else(|| tr(zh, "Choose parameter")),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
