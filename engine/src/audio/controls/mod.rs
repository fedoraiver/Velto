//! Pure control data shared by the device and file plans. Resolve addresses,
//! transforms, interpolation and the time map before publishing a graph.
use super::Project;
use crate::model::{
    Routing, Track,
    curves::{PreparedLane as Lane, Target},
    midi_chain::{self, Processor},
    parameters::Parameter,
    plugins::InstrumentPart,
};
use std::collections::{BTreeMap, HashMap};

mod fader;
mod midi;
#[cfg(test)]
mod tests;
pub(super) use fader::{Fader, StripClock};
use midi::{Bindings, Control};
pub(super) use midi::{Expression, Midi, NoteExpression, Overrides, Receiver};

// A source can have thousands of placements. Bound expansion independently
// of the input file limit and fail the whole plan before publication.
const LIMIT: usize = 2_000_000;
const TOO_DENSE: &str = "Automation exceeds the plan limit of 2,000,000 control points. Shorten or simplify the curves.";

pub(super) struct Compiler<'a> {
    project: &'a Project,
    rate: f64,
    remaining: usize,
    tracks: HashMap<&'a str, Lanes<'a>>,
}

#[derive(Default)]
struct Lanes<'a> {
    part: Option<&'a InstrumentPart>,
    gain: Lane<'a>,
    pan: Lane<'a>,
    velocity: Lane<'a>,
    midi: BTreeMap<(u8, Control), Lane<'a>>,
}

impl<'a> Compiler<'a> {
    pub(super) fn new(project: &'a Project, rate: f64) -> Result<Self, String> {
        let mut tracks = HashMap::<_, Lanes>::new();
        for part in &project.instrument_parts {
            tracks.entry(part.track.as_str()).or_default().part = Some(part);
        }
        for (address, prepared) in project.curves.prepare_lanes()? {
            let Some(target) = Target::parse(address) else {
                continue;
            };
            // Instance addressing and execution grants belong to the host plan.
            if matches!(target, Target::Plugin { .. }) {
                continue;
            }
            let t = tracks.entry(target.track()).or_default();
            let lane = match target {
                Target::Parameter {
                    parameter: Parameter::Gain,
                    ..
                } => &mut t.gain,
                Target::Parameter {
                    parameter: Parameter::Pan,
                    ..
                } => &mut t.pan,
                Target::Velocity { .. } => &mut t.velocity,
                Target::Cc {
                    channel,
                    controller: cc @ 0..=119,
                    ..
                } => t.midi.entry((channel, Control::Cc(cc))).or_default(),
                Target::ChannelPressure { channel, .. } => {
                    t.midi.entry((channel, Control::Pressure)).or_default()
                }
                Target::PitchBend { channel, .. } => {
                    t.midi.entry((channel, Control::Bend)).or_default()
                }
                // No mock parameter host, channel-mode commands or boolean automation.
                _ => continue,
            };
            *lane = prepared;
        }
        Ok(Self {
            project,
            rate,
            remaining: LIMIT,
            tracks,
        })
    }

    fn reserve(&mut self, count: usize) -> Result<(), String> {
        self.remaining = self.remaining.checked_sub(count).ok_or(TOO_DENSE)?;
        Ok(())
    }

    fn frame(&self, beat: f64) -> u64 {
        self.project.frame_at(beat, self.rate)
    }

    fn beat(&self, frame: u64) -> f64 {
        self.project.beat_at_frame(frame, self.rate)
    }

    pub(super) fn track(
        &mut self,
        index: usize,
        routing: &Routing,
    ) -> Result<Controls<'a>, String> {
        let track = &self.project.tracks[index];
        let lanes = self.tracks.remove(track.id.as_str()).unwrap_or_default();
        let channel = lanes
            .part
            .map(|p| p.midi_channel)
            .or(track.midi_channel)
            .unwrap_or(1);
        let fader = Fader::compile(self, track, &lanes)?;
        let (mut midi, mut bindings) = if routing.sources[index] {
            Midi::compile(self, lanes.midi, channel)?
        } else {
            Default::default()
        };
        midi.process_chain(&mut bindings, &track.midi_chain);
        Ok(Controls {
            part: lanes.part,
            processors: &track.midi_chain,
            channel,
            fader,
            midi,
            bindings,
            velocity: lanes.velocity,
        })
    }
}

pub(super) struct Controls<'a> {
    pub part: Option<&'a InstrumentPart>,
    processors: &'a [Processor],
    pub channel: u8,
    pub fader: Fader,
    pub midi: Midi,
    bindings: Bindings<'a>,
    velocity: Lane<'a>,
}

pub(super) struct Onset<'a> {
    pub id: &'a str,
    pub midi: u8,
    pub start: u64,
    pub end: u64,
    pub velocity: u8,
    pub pitch_origin: f64,
    pub expression: Option<Box<NoteExpression>>,
}

impl Controls<'_> {
    /// Transfer the occurrence's timelines to its voice before admission.
    pub(super) fn take_onset<'a>(
        &mut self,
        p: &Project,
        rate: f64,
        clip: &crate::model::Clip,
        note: &'a crate::model::Note,
    ) -> Onset<'a> {
        let beat = clip.start + note.start;
        let start = p.frame_at(beat, rate);
        let end = p.frame_at(beat + note.length, rate);
        let expression = self.bindings.remove(note.id.as_str());
        let velocity = self
            .velocity
            .at_for_note(beat, &note.id)
            .map_or(note.velocity, |v| v as u8);
        let (midi, velocity) = midi_chain::note(self.processors, note.midi, velocity);
        Onset {
            id: &note.id,
            midi,
            start,
            end: if end > start {
                expression
                    .as_ref()
                    .and_then(|e| e.release)
                    .unwrap_or_else(|| self.midi.release(self.channel, end))
            } else {
                end
            },
            velocity,
            pitch_origin: expression
                .as_ref()
                .and_then(|e| e.pitch_origin)
                .unwrap_or_else(|| self.midi.pitch_time(self.channel, start)),
            expression,
        }
    }
}
