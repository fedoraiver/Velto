//! SMF import and take commits share one conversion to ordinary editable hold curves.
use crate::model::{
    BeatRange,
    curves::*,
    live::{MidiAction, MidiInput},
};
use midly::{MidiMessage, PitchBend};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::session) enum Kind {
    Cc(u8),
    Bend,
    Pressure,
}

#[derive(Clone, Copy)]
pub(in crate::session) struct Control {
    pub channel: u8,
    pub kind: Kind,
    pub value: i16,
}

impl Control {
    pub fn input(input: &MidiInput) -> Option<Self> {
        let (kind, value) = match input.action {
            MidiAction::Cc => (Kind::Cc(input.controller?), input.value?),
            MidiAction::PitchBend => (Kind::Bend, input.value?),
            MidiAction::Aftertouch => (Kind::Pressure, input.value?),
            MidiAction::Sustain => (Kind::Cc(64), 127),
            _ => return None,
        };
        Some(Self {
            channel: input.channel?,
            kind,
            value,
        })
    }

    pub fn release(self, input: &MidiInput) -> Option<Self> {
        let value = match self.kind {
            Kind::Cc(_) if input.action == MidiAction::Cc => input.release_value?.into(),
            _ => 0,
        };
        Some(Self { value, ..self })
    }

    pub(super) fn decode(channel: u8, message: MidiMessage) -> Option<Self> {
        let (kind, value) = match message {
            MidiMessage::Controller { controller, value } => {
                (Kind::Cc(controller.as_int()), value.as_int().into())
            }
            MidiMessage::PitchBend { bend } => (Kind::Bend, bend.as_int()),
            MidiMessage::ChannelAftertouch { vel } => (Kind::Pressure, vel.as_int().into()),
            _ => return None,
        };
        Some(Self {
            channel,
            kind,
            value,
        })
    }

    fn address(self, track: &str) -> String {
        let prefix = format!("midi:{track}:{}", self.channel);
        match self.kind {
            Kind::Cc(cc) => format!("{prefix}:cc:{cc}"),
            Kind::Bend => format!("{prefix}:pitch_bend"),
            Kind::Pressure => format!("{prefix}:channel_pressure"),
        }
    }
}

impl Kind {
    pub(super) fn message(self, value: f64) -> MidiMessage {
        match self {
            Kind::Cc(cc) => MidiMessage::Controller {
                controller: cc.into(),
                value: (value as u8).into(),
            },
            Kind::Bend => MidiMessage::PitchBend {
                bend: PitchBend::from_int(value as i16),
            },
            Kind::Pressure => MidiMessage::ChannelAftertouch {
                vel: (value as u8).into(),
            },
        }
    }
}

struct Lane {
    end: f64,
    events: Vec<(f64, u32, i16)>,
}

#[derive(Default)]
pub(in crate::session) struct Controls {
    lanes: BTreeMap<String, Lane>,
}

impl Controls {
    pub fn push(&mut self, track: &str, control: Control, beat: f64, end: f64, order: u32) {
        let lane = self
            .lanes
            .entry(control.address(track))
            .or_insert_with(|| Lane {
                end,
                events: Vec::new(),
            });
        lane.end = lane.end.max(end);
        lane.events.push((beat, order, control.value));
    }

    pub fn curves(self, existing: &Curves, reserved: &HashSet<String>) -> Result<Curves, String> {
        let mut curves = Curves::default();
        let used: HashSet<_> = existing
            .sources
            .iter()
            .map(|s| s.id.as_str())
            .chain(
                existing
                    .instances
                    .iter()
                    .flat_map(|i| [i.id.as_str(), i.transform.id.as_str()]),
            )
            .collect();
        let mut serial = 0;
        for (target, mut lane) in self.lanes {
            lane.events
                .sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let start = lane.events[0].0;
            let mut length = lane.end - start;
            if length <= 0. || BeatRange::same_beat(start, lane.end) {
                return Err(format!(
                    "No room for a MIDI curve at the end of '{target}'."
                ));
            }
            // Avoid rounding the right boundary beyond the placement.
            if start + length > lane.end {
                length = length.next_down();
            }
            let (source, id, transform_id) = loop {
                serial += 1;
                let source = format!("midi{serial}");
                let id = format!("lane{serial}");
                let transform = format!("map{serial}");
                if [&source, &id, &transform]
                    .iter()
                    .all(|key| !used.contains(key.as_str()) && !reserved.contains(key.as_str()))
                {
                    break (source, id, transform);
                }
            };
            let domain = Target::parse(&target)
                .ok_or("Invalid MIDI target.")?
                .domain();
            let transform = CurveTransform {
                id: transform_id,
                from: domain.min,
                to: domain.max,
            };
            let mut points: Vec<CurvePoint> = Vec::new();
            for (beat, order, native) in lane.events {
                let value = transform
                    .normalized(f64::from(native))
                    .ok_or("Invalid MIDI control value.")?;
                let beat = (beat - start).min(length);
                if let Some(last) = points.last_mut()
                    && BeatRange::same_beat(last.beat, beat)
                {
                    let seq = last.midi.as_mut().unwrap();
                    seq.before.push((seq.order, last.value));
                    seq.order = order;
                    last.value = value;
                    continue;
                }
                points.push(CurvePoint {
                    id: format!("p{}", points.len() + 1),
                    beat,
                    value,
                    curve: Interpolation::Hold,
                    handles: None,
                    incoming: None,
                    step_value: None,
                    midi: Some(MidiSequence {
                        order,
                        before: vec![],
                    }),
                });
            }
            curves.sources.push(CurveSource {
                id: source.clone(),
                length,
                points,
            });
            curves.instances.push(CurveInstance {
                chain: Vec::new(),
                link: None,
                note_id: None,
                id,
                source,
                start,
                length,
                target,
                transform,
            });
        }
        Ok(curves)
    }

    pub fn edits(
        self,
        existing: &Curves,
        reserved: &HashSet<String>,
    ) -> Result<(Vec<Value>, usize), String> {
        let curves = self.curves(existing, reserved)?;
        let count = curves.sources.iter().map(CurveSource::event_count).sum();
        let mut edits = Vec::new();
        let mut changes = Vec::new();
        for (source, instance) in curves.sources.into_iter().zip(curves.instances) {
            changes.push(CurveChange::AddSource { source });
            changes.push(CurveChange::AddInstance { instance });
            if changes.len() == 128 {
                edits.push(json!({"op":"edit_curves","changes":changes}));
                changes.clear();
            }
        }
        if !changes.is_empty() {
            edits.push(json!({"op":"edit_curves","changes":changes}));
        }
        Ok((edits, count))
    }
}
