//! The mixer and panel library edit the same base values. Only a completed
//! gesture or an explicit confirmation produces a public command.
mod display;
mod edit;
mod paint;

use crate::{panels::write_parameter, theme::Theme, tr};
pub use display::{envelope, meter};
use egui::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::ops::RangeInclusive;
use velto_protocol::{Document, Status, parameters::Parameter};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Knob {
    #[default]
    Arc,
    Ring,
    Minimal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    knob: Knob,
    horizontal_drag: bool,
    slim: bool,
    relative: bool,
    pub hold: Hold,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    Off,
    #[default]
    Short,
    Long,
}

impl Options {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn knob_editor(&mut self, ui: &mut Ui, zh: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(zh, "Knob"));
            for (kind, label) in [
                (Knob::Arc, "Arc"),
                (Knob::Ring, "Ring"),
                (Knob::Minimal, "Minimal"),
            ] {
                ui.selectable_value(&mut self.knob, kind, tr(zh, label));
            }
            ui.checkbox(&mut self.horizontal_drag, tr(zh, "Drag horizontally"));
        });
    }

    pub fn fader_editor(&mut self, ui: &mut Ui, zh: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(zh, "Fader"));
            ui.selectable_value(&mut self.slim, false, tr(zh, "Cap"));
            ui.selectable_value(&mut self.slim, true, tr(zh, "Slim"));
            ui.checkbox(&mut self.relative, tr(zh, "Relative drag"));
        });
    }

    pub fn meter_editor(&mut self, ui: &mut Ui, zh: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(zh, "Peak hold"));
            for (hold, label) in [
                (Hold::Off, "Off"),
                (Hold::Short, "1 s"),
                (Hold::Long, "3 s"),
            ] {
                ui.selectable_value(&mut self.hold, hold, tr(zh, label));
            }
        });
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Number {
    Tempo,
    MasterGain,
    Track(String),
}

pub struct Reading {
    pub value: f64,
    pub range: RangeInclusive<f64>,
    pub speed: f64,
    default: f64,
    scale: Scale,
    automation: Option<f64>,
}

#[derive(Clone, Copy, PartialEq)]
enum Scale {
    Tempo,
    Gain,
    Pan,
}

impl Scale {
    fn unit(self) -> &'static str {
        match self {
            Self::Tempo => "BPM",
            Self::Gain => Parameter::Gain.unit(),
            Self::Pan => "",
        }
    }
}

impl Number {
    pub fn name(&self) -> &str {
        match self {
            Self::Tempo => "BPM",
            Self::MasterGain => "Master gain (dB)",
            Self::Track(address) => address,
        }
    }

    pub fn read(&self, doc: &Document, state: &Status) -> Option<Reading> {
        let mut automation = None;
        let (value, range, speed, default, scale) = match self {
            Self::Tempo => (
                doc.project.as_ref()?.tempo,
                20.0..=400.0,
                0.25,
                120.,
                Scale::Tempo,
            ),
            Self::MasterGain => (
                f64::from(state.master_gain),
                -90.0..=12.0,
                0.25,
                0.,
                Scale::Gain,
            ),
            Self::Track(address) if address.starts_with("send:") => {
                let (_, send) =
                    velto_protocol::routing::SendRoute::resolve(doc.project.as_ref()?, address)?;
                (
                    f64::from(send.gain_db),
                    Parameter::Gain.range()?,
                    0.2,
                    0.,
                    Scale::Gain,
                )
            }
            Self::Track(address) => {
                let project = doc.project.as_ref()?;
                let (track, key) = Parameter::resolve(project, address)?;
                let range = key.range()?;
                if !key.points(track).is_empty()
                    || project
                        .curves
                        .instances
                        .iter()
                        .any(|i| i.target == *address)
                {
                    automation = key.at_project(project, track, state.beat).as_f64();
                }
                let (speed, scale) = if key == Parameter::Pan {
                    (0.01, Scale::Pan)
                } else {
                    (0.2, Scale::Gain)
                };
                (key.value(track).as_f64()?, range, speed, 0., scale)
            }
        };
        Some(Reading {
            value,
            range,
            speed,
            default,
            scale,
            automation,
        })
    }

    pub fn write(&self, doc: &Document, value: f64) -> Value {
        match self {
            Self::Tempo => json!({"op":"set_tempo","tempo":value,"revision":doc.revision}),
            Self::MasterGain => json!({"op":"set_transport","master_gain":value}),
            Self::Track(address) => write_parameter(doc, address, json!(value)),
        }
    }
}

#[derive(Clone, Copy)]
pub enum ShapeKind {
    Knob,
    Horizontal,
    Vertical([f32; 2]),
}

pub struct Controls<'a> {
    pub theme: &'a Theme,
    pub options: Options,
    pub sensitivity: f32,
    pub zh: bool,
}
