use super::{Compiler, Lane};
use crate::audio::graph::BLOCK;
use crate::model::curves::{CurveInstance, CurveSource, Interpolation};
use crate::model::midi_chain::{CONTROLLERS, Operation, Processor};
use std::{collections::BTreeMap, ops::Range};

mod notes;
pub(super) use notes::Bindings;
pub(in super::super) use notes::NoteExpression;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(in super::super) enum Control {
    Cc(u8),
    Bend,
    Pressure,
}

// The primitive of the pitch ratio gives the same oscillator time on a
// direct seek, a loop restart and a continuous traversal.
#[derive(Clone, Copy, Debug)]
struct Pitch {
    ratio: f64,
    offset: f64,
}

impl Default for Pitch {
    fn default() -> Self {
        Self {
            ratio: 1.,
            offset: 0.,
        }
    }
}

fn ratio(bend: i16) -> f64 {
    2f64.powf(f64::from(bend) / (8192. * 6.))
}

impl Pitch {
    fn time(self, frame: u64) -> f64 {
        frame as f64 * self.ratio + self.offset
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(in super::super) struct Expression {
    pitch: Pitch,
    pub(super) modulation: u8,
    pub(super) volume: Option<u8>,
    pub(super) expression: Option<u8>,
    pub(super) pressure: u8,
}

#[derive(Clone, Copy, Default)]
pub(in super::super) struct Overrides {
    pub modulation: Option<u8>,
    pub volume: Option<u8>,
    pub expression: Option<u8>,
    pub pressure: Option<u8>,
    bend_ratio: Option<f64>,
}

impl Overrides {
    pub(in super::super) fn set_bend(&mut self, value: i16) {
        self.bend_ratio = Some(ratio(value));
    }
}

impl Expression {
    pub(in super::super) fn pitch_time(self, frame: u64) -> f64 {
        self.pitch.time(frame)
    }

    pub(in super::super) fn pitch_ratio(self) -> f64 {
        self.pitch.ratio
    }

    pub(in super::super) fn overlay(mut self, live: Overrides) -> Self {
        self.volume = live.volume.or(self.volume);
        self.expression = live.expression.or(self.expression);
        self.modulation = live.modulation.unwrap_or(self.modulation);
        self.pressure = live.pressure.unwrap_or(self.pressure);
        if let Some(ratio) = live.bend_ratio {
            self.pitch.ratio = ratio;
        }
        self
    }

    pub(in super::super) fn gain(self, age: u64, rate: f64) -> f32 {
        let tremolo = if self.modulation == 0 {
            1.
        } else {
            let phase = age as f64 * (5. * std::f64::consts::TAU / rate);
            1. - (1. - phase.cos() as f32) * (self.modulation as f32 / 508.)
        };
        (self.volume.unwrap_or(127) as f32 / 127.)
            * (self.expression.unwrap_or(127) as f32 / 127.)
            * (1. + self.pressure as f32 / 127.)
            * tremolo
    }
}

#[derive(Clone, Copy, Default)]
pub(in super::super) struct Change {
    pub frame: u64,
    pub value: Option<i16>,
    pitch: Pitch,
}

struct Timeline {
    control: Control,
    events: Vec<Change>,
}

impl Timeline {
    fn write(&mut self, frame: u64, value: Option<i16>) {
        // Later source points and the next placement win frame collisions.
        while self.events.last().is_some_and(|e| e.frame >= frame) {
            self.events.pop();
        }
        let prev = self.events.last().copied().unwrap_or_default();
        if prev.value == value {
            return;
        }
        let mut pitch = Pitch::default();
        if self.control == Control::Bend {
            pitch.ratio = ratio(value.unwrap_or(0));
            pitch.offset = prev.pitch.time(frame) - frame as f64 * pitch.ratio;
        }
        self.events.push(Change {
            frame,
            value,
            pitch,
        });
    }

    fn compile<'a>(
        c: &mut Compiler,
        control: Control,
        placements: impl IntoIterator<Item = (&'a CurveInstance, &'a CurveSource)>,
    ) -> Result<Self, String> {
        let mut result = Self {
            control,
            events: Vec::new(),
        };
        let step = (c.rate / 250.).round().max(1.) as u64;
        for (i, s) in placements {
            c.reserve(s.points.len() + 2)?;
            let end = i.start + i.length;
            let last = c.frame(end);
            for (k, p) in s.points.iter().enumerate() {
                let beat = i.project_beat(s, p.beat);
                let frame = c.frame(beat);
                result.write(frame, i.at_effective(s, beat).map(|v| v as i16));
                let Some(next) = s.points.get(k + 1) else {
                    break;
                };
                if control == Control::Cc(64)
                    || p.curve == Interpolation::Hold
                    || (p.curve == Interpolation::Linear
                        && p.value == next.incoming.unwrap_or(next.value))
                {
                    continue;
                }
                let stop = c.frame(i.project_beat(s, next.beat));
                // Absolute project grid, independent of callback size and range start.
                let mut tick = (frame / step + 1) * step;
                while tick < stop {
                    c.reserve(1)?;
                    result.write(tick, i.at_effective(s, c.beat(tick)).map(|v| v as i16));
                    tick += step;
                }
            }
            result.write(last, i.at_effective(s, end).map(|v| v as i16));
            result.write(last + 1, None);
        }
        Ok(result)
    }

    fn at(&self, frame: u64) -> (Change, &[Change]) {
        let i = self.events.partition_point(|e| e.frame <= frame);
        (
            self.events[..i].last().copied().unwrap_or_default(),
            &self.events[i..],
        )
    }

    // Chase once, then visit only changes in this half-open block. No replay
    // from frame zero and no event queue to overflow on a short loop.
    fn visit(&self, start: Option<u64>, frames: usize, mut sink: impl FnMut(Range<usize>, Change)) {
        let Some(start) = start else {
            sink(0..frames, Change::default());
            return;
        };
        let (mut current, pending) = self.at(start);
        let mut offset = 0;
        for &next in pending
            .iter()
            .take_while(|e| e.frame < start + frames as u64)
        {
            let end = (next.frame - start) as usize;
            sink(offset..end, current);
            (offset, current) = (end, next);
        }
        sink(offset..frames, current);
    }
}

struct Channel {
    number: u8,
    lanes: Vec<Timeline>,
    pedal: Vec<Range<u64>>,
}

#[derive(Default)]
pub(in super::super) struct Midi {
    channels: Vec<Channel>,
}

impl Midi {
    /// Apply on the control thread after curve mapping and before dispatch.
    /// Keep occurrence lanes separate, including each lane's reset to None.
    pub(super) fn process_chain(&mut self, bindings: &mut Bindings, processors: &[Processor]) {
        if !processors
            .iter()
            .any(|p| !p.bypassed && matches!(p.operation, Operation::ScaleCc { .. }))
        {
            return;
        }
        let global = self.channels.iter_mut().flat_map(|ch| &mut ch.lanes);
        let local = bindings.values_mut().flat_map(|note| &mut note.lanes);
        for lane in global.chain(local) {
            if let Control::Cc(number) = lane.control
                && CONTROLLERS.contains(&number)
            {
                for event in &mut lane.events {
                    event.value =
                        crate::audio::midi_chain::controller(processors, number, event.value)
                            .map(i16::from);
                }
                lane.events.dedup_by_key(|event| event.value);
            }
        }
    }

    pub(super) fn compile<'a>(
        c: &mut Compiler,
        lanes: BTreeMap<(u8, Control), Lane<'a>>,
        channel: u8,
    ) -> Result<(Self, Bindings<'a>), String> {
        let mut plan = Self::default();
        for (&(number, control), lane) in &lanes {
            if lane.global().next().is_none() {
                continue;
            }
            if plan.channels.last().is_none_or(|ch| ch.number != number) {
                plan.channels.push(Channel {
                    number,
                    lanes: Vec::new(),
                    pedal: Vec::new(),
                });
            }
            let ch = plan.channels.last_mut().unwrap();
            let timeline = Timeline::compile(c, control, lane.global())?;
            if control == Control::Cc(64) {
                let mut down = None;
                for e in &timeline.events {
                    if e.value >= Some(64) {
                        down.get_or_insert(e.frame);
                    } else if let Some(first) = down.take() {
                        ch.pedal
                            .push(first..e.frame.min(c.frame(c.project.beats())));
                    }
                }
            }
            ch.lanes.push(timeline);
        }
        let bindings = NoteExpression::compile(c, &plan, channel, lanes)?;
        Ok((plan, bindings))
    }

    fn channel(&self, number: u8) -> Option<&Channel> {
        self.channels.iter().find(|ch| ch.number == number)
    }

    pub(super) fn release(&self, channel: u8, end: u64) -> u64 {
        let Some(ch) = self.channel(channel) else {
            return end;
        };
        let i = ch.pedal.partition_point(|r| r.end <= end);
        ch.pedal
            .get(i)
            .filter(|r| r.contains(&end))
            .map_or(end, |r| r.end)
    }

    pub(super) fn pitch_time(&self, channel: u8, frame: u64) -> f64 {
        self.channel(channel)
            .and_then(|ch| ch.lanes.iter().find(|l| l.control == Control::Bend))
            .map_or(frame as f64, |lane| lane.at(frame).0.pitch.time(frame))
    }

    pub(in super::super) fn receiver(&self) -> Receiver {
        let mut receiver = Receiver::default();
        for channel in &self.channels {
            receiver.blocks[channel.number as usize - 1] =
                Some(Box::new([Expression::default(); BLOCK]));
        }
        receiver
    }

    // The built-in instrument consumes a subset of the channel events. The
    // typed sink can receive every routable CC without touching a MIDI port.
    pub(in super::super) fn dispatch(
        &self,
        start: Option<u64>,
        frames: usize,
        mut sink: impl FnMut(u8, Control, Range<usize>, Change),
    ) {
        for ch in &self.channels {
            for lane in &ch.lanes {
                lane.visit(start, frames, |range, event| {
                    sink(ch.number, lane.control, range, event);
                });
            }
        }
    }
}

/// Prepared on the control thread for the active channels. Only the built-in
/// instrument's mappings belong here. Pedal intervals were applied to note
/// releases before voice admission.
#[derive(Default)]
pub(in super::super) struct Receiver {
    blocks: [Option<Box<[Expression; BLOCK]>>; 16],
}

impl Receiver {
    pub(in super::super) fn hold(&mut self, midi: &Midi, frame: u64, frames: usize) {
        self.prepare(midi, Some(frame), 1);
        for block in self.blocks.iter_mut().flatten() {
            let value = block[0];
            block[..frames].fill(value);
        }
    }

    pub(in super::super) fn block(&self, channel: u8) -> Option<&[Expression; BLOCK]> {
        self.blocks[channel as usize - 1].as_deref()
    }

    pub(in super::super) fn prepare(&mut self, midi: &Midi, start: Option<u64>, frames: usize) {
        midi.dispatch(start, frames, |channel, control, span, event| {
            let Some(block) = &mut self.blocks[channel as usize - 1] else {
                return;
            };
            control.apply(&mut block[span], event);
        });
    }
}

impl Control {
    fn apply(self, range: &mut [Expression], event: Change) {
        let v = event.value.map(|v| v as u8);
        match self {
            Self::Cc(1) => range.iter_mut().for_each(|x| x.modulation = v.unwrap_or(0)),
            Self::Cc(7) => range.iter_mut().for_each(|x| x.volume = v),
            Self::Cc(11) => range.iter_mut().for_each(|x| x.expression = v),
            Self::Pressure => range.iter_mut().for_each(|x| x.pressure = v.unwrap_or(0)),
            Self::Bend => range.iter_mut().for_each(|x| x.pitch = event.pitch),
            Self::Cc(_) => {}
        }
    }
}
