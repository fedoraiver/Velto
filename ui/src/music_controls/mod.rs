//! The mixer and panel library edit the same base values. Only a completed
//! gesture or an explicit confirmation produces a public command.
mod display;
mod edit;
mod paint;

use crate::{
    panels::write_parameter,
    preview::{self, Until},
    theme::Theme,
    tr,
};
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

#[derive(Clone, Debug, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Number {
    Tempo,
    MasterGain,
    Track(String),
}

pub struct Reading<'a> {
    pub(crate) binding: Id,
    pub(crate) automation_address: Option<&'a str>,
    pub value: f64,
    pub range: RangeInclusive<f64>,
    pub speed: f64,
    default: f64,
    scale: Scale,
    automation: Option<f64>,
}

#[derive(Clone, Copy)]
struct Pending {
    revision: Option<u64>,
    value: f64,
}

fn project_key(doc: &Document) -> Id {
    Id::new((
        "music_controls",
        &doc.file,
        doc.project.as_ref().map(|p| &p.id),
    ))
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

    fn key(&self, doc: &Document) -> Id {
        project_key(doc).with(self)
    }

    fn revision(&self, doc: &Document) -> Option<u64> {
        (*self != Self::MasterGain).then_some(doc.revision)
    }

    // The caller already has the authoritative value for this address. In
    // particular, painting a track header need not resolve its track again.
    pub fn display(&self, ctx: &Context, doc: &Document, base: f64) -> f64 {
        let base = match self {
            Self::Track(address) if doc.error.is_none() => {
                crate::devices::console::preview(ctx, address).unwrap_or(base)
            }
            _ => base,
        };
        let key = self.key(doc);
        let Some(pending) = preview::get::<Pending>(ctx, key) else {
            return base;
        };
        if pending.revision.is_some_and(|revision| {
            doc.error.is_some() || doc.project.is_none() || revision != doc.revision
        }) {
            preview::clear(ctx, key);
            return base;
        }
        pending.value
    }

    pub fn read(&self, ctx: &Context, doc: &Document, state: &Status) -> Option<Reading<'_>> {
        self.reading(ctx, doc, Some(state))
    }

    fn reading(
        &self,
        ctx: &Context,
        doc: &Document,
        state: Option<&Status>,
    ) -> Option<Reading<'_>> {
        let Some(mut reading) = self.snapshot(doc, state) else {
            preview::clear(ctx, self.key(doc));
            return None;
        };
        reading.value = self.display(ctx, doc, reading.value);
        Some(reading)
    }

    fn snapshot(&self, doc: &Document, state: Option<&Status>) -> Option<Reading<'_>> {
        let mut automation = None;
        let mut automation_address = None;
        let (value, range, speed, default, scale) = match self {
            Self::Tempo => (
                doc.project.as_ref()?.tempo,
                20.0..=400.0,
                0.25,
                120.,
                Scale::Tempo,
            ),
            Self::MasterGain => (
                f64::from(state?.master_gain),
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
                if doc.error.is_none() {
                    automation_address = Some(address.as_str());
                }
                if let Some(state) = state
                    && (!key.points(track).is_empty()
                        || project
                            .curves
                            .instances
                            .iter()
                            .any(|i| i.target == *address))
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
            binding: self.key(doc).with(self.revision(doc)),
            automation_address,
            value,
            range,
            speed,
            default,
            scale,
            automation,
        })
    }

    /// Document number fields in Transport and the send editors.
    pub fn number(
        &self,
        ui: &mut Ui,
        doc: &Document,
        sensitivity: f64,
        suffix: &str,
    ) -> Option<Value> {
        let reading = self.reading(ui.ctx(), doc, None)?;
        let next = ui
            .push_id(reading.binding, |ui| {
                if doc.error.is_some() {
                    ui.disable();
                }
                reading.number(ui, sensitivity, suffix)
            })
            .inner?;
        Some(self.write(ui.ctx(), doc, next))
    }

    pub fn write(&self, ctx: &Context, doc: &Document, value: f64) -> Value {
        let request = match self {
            Self::Tempo => json!({"op":"set_tempo","tempo":value,"revision":doc.revision}),
            Self::MasterGain => json!({"op":"set_transport","master_gain":value}),
            Self::Track(address) => write_parameter(doc, address, json!(value)),
        };
        let revision = self.revision(doc);
        // Keep the user's exact request. Preview the precision the engine stores.
        let value = if *self == Self::Tempo {
            value
        } else {
            f64::from(value as f32)
        };
        preview::stage(
            ctx,
            self.key(doc),
            &request,
            revision.map_or(Until::Status, Until::Document),
            Pending { revision, value },
        );
        request
    }
}

/// Absolute beats. Zero in the end field follows the project length.
pub(crate) fn loop_range(ctx: &Context, doc: &Document, state: &Status) -> (f64, f64) {
    let key = project_key(doc);
    let start = preview::get(ctx, key.with("loop_start")).unwrap_or(state.loop_start);
    let end = preview::get(ctx, key.with("loop_end")).unwrap_or(state.loop_end);
    (start, end)
}

pub(crate) fn stage_loop(ctx: &Context, doc: &Document, request: &Value) {
    // The popup can edit just one boundary while an earlier edit to the
    // other boundary is still awaiting the next status.
    let key = project_key(doc);
    for field in ["loop_start", "loop_end"] {
        if let Some(value) = request[field].as_f64() {
            preview::stage(ctx, key.with(field), request, Until::Status, value);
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
