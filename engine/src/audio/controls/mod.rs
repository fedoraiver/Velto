//! Pure control data shared by the device and file plans. Resolve addresses,
//! transforms, interpolation and the time map before publishing a graph.
use super::Project;
use crate::model::{
    BeatRange, Routing, Track,
    curves::{CurveInstance, CurveSource, Target},
    parameters::Parameter,
};
use std::collections::{BTreeMap, HashMap};

mod fader;
mod midi;
#[cfg(test)]
mod tests;
pub(super) use fader::{Fader, StripClock};
use midi::Control;
pub(super) use midi::{Expression, Midi, Overrides, Receiver};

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
    gain: Lane<'a>,
    pan: Lane<'a>,
    velocity: Lane<'a>,
    midi: BTreeMap<(u8, Control), Lane<'a>>,
}

type Placement<'a> = (&'a CurveInstance, &'a CurveSource);

#[derive(Default)]
struct Lane<'a>(Vec<Placement<'a>>);

impl Lane<'_> {
    fn at(&self, beat: f64) -> Option<f64> {
        let i = self
            .0
            .partition_point(|(p, _)| p.start <= beat || BeatRange::same_beat(p.start, beat));
        let &(p, s) = self.0[..i].last()?;
        p.at(s, beat)
    }
}

impl<'a> Compiler<'a> {
    pub(super) fn new(project: &'a Project, rate: f64) -> Self {
        let sources: HashMap<_, _> = project.curves.sources.iter().map(|s| (&s.id, s)).collect();
        let mut tracks = HashMap::<_, Lanes>::new();
        let mut instances: Vec<_> = project.curves.instances.iter().collect();
        instances.sort_by(|a, b| a.start.total_cmp(&b.start));
        for i in instances {
            let Some(target) = Target::parse(&i.target) else {
                continue;
            };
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
            lane.0.push((i, sources[&i.source]));
        }
        Self {
            project,
            rate,
            remaining: LIMIT,
            tracks,
        }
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
        Ok(Controls {
            fader: Fader::compile(self, track, &lanes)?,
            midi: if routing.sources[index] {
                Midi::compile(self, lanes.midi)?
            } else {
                Midi::default()
            },
            velocity: lanes.velocity,
        })
    }
}

pub(super) struct Controls<'a> {
    pub fader: Fader,
    pub midi: Midi,
    velocity: Lane<'a>,
}

// Notes currently carry occurrence IDs, but no MIDI channel in project text.
// Keep channel selection at the occurrence boundary, independent of track order.
pub(super) const NOTE_CHANNEL: u8 = 1;

pub(super) struct Onset<'a> {
    pub id: &'a str,
    pub start: u64,
    pub end: u64,
    pub velocity: u8,
    pub pitch_origin: f64,
}

impl Controls<'_> {
    pub(super) fn onset<'a>(
        &self,
        p: &Project,
        rate: f64,
        clip: &crate::model::Clip,
        note: &'a crate::model::Note,
    ) -> Onset<'a> {
        let beat = clip.start + note.start;
        let start = p.frame_at(beat, rate);
        let end = p.frame_at(beat + note.length, rate);
        Onset {
            id: &note.id,
            start,
            end: if end > start {
                self.midi.release(NOTE_CHANNEL, end)
            } else {
                end
            },
            velocity: self.velocity.at(beat).map_or(note.velocity, |v| v as u8),
            pitch_origin: self.midi.pitch_time(NOTE_CHANNEL, start),
        }
    }
}
