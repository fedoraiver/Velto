//! Resolve occurrence IDs on the control thread. Only the admitted arrangement
//! note owns these timelines. Channel receivers and live voices never see them.
use super::{BTreeMap, Change, Compiler, Control, Expression, Lane, Midi, Range, Timeline};
use crate::model::curves::NoteAxis;
use std::collections::HashMap;

pub(in super::super) type Bindings<'a> = HashMap<&'a str, Box<NoteExpression>>;

#[derive(Default)]
pub(in super::super::super) struct NoteExpression {
    pub(super) lanes: Vec<Timeline>,
    pub(in super::super) pitch_origin: Option<f64>,
    pub(in super::super) release: Option<u64>,
}

impl NoteExpression {
    /// Chase only on attack or re-entry. A span that starts on the block
    /// boundary still belongs here when its change is exactly at that frame.
    /// During a pedal tail the first unbound frame restores the neutral value.
    pub(in super::super::super) fn mpe(
        &self,
        start: u64,
        frames: usize,
        attack: bool,
        mut sink: impl FnMut(usize, NoteAxis, i16),
    ) {
        for lane in &self.lanes {
            let axis = match lane.control {
                Control::Bend => NoteAxis::Bend,
                Control::Pressure => NoteAxis::Pressure,
                Control::Cc(74) => NoteAxis::Slide,
                _ => continue,
            };
            lane.visit(Some(start), frames, |span, event| {
                if (attack && event.value.is_some()) || event.frame >= start {
                    sink(span.start, axis, event.value.unwrap_or(axis.neutral()));
                }
            });
        }
    }

    pub(super) fn compile<'a>(
        c: &mut Compiler,
        midi: &Midi,
        channel: u8,
        lanes: BTreeMap<(u8, Control), Lane<'a>>,
    ) -> Result<Bindings<'a>, String> {
        let mut notes = Bindings::new();
        for ((number, control), lane) in lanes {
            if number != channel {
                continue;
            }
            for (id, instance, source) in lane.bindings() {
                let mut timeline = Timeline::compile(c, control, [(instance, source)])?;
                let note = notes.entry(id).or_default();
                let end = c.frame(instance.start + instance.length);
                match control {
                    Control::Bend => {
                        // Align the two pitch integrals where the channel takes over.
                        // Subtracting the shifted origin keeps a sustained tail continuous
                        // without copying the channel's future changes into every note.
                        let resume = end + 1;
                        let shift = midi.pitch_time(channel, resume)
                            - timeline.at(resume).0.pitch.time(resume);
                        for event in &mut timeline.events {
                            event.pitch.offset += shift;
                        }
                        let start = c.frame(instance.start);
                        note.pitch_origin = Some(timeline.at(start).0.pitch.time(start));
                    }
                    Control::Cc(64) => {
                        // The binding still owns the release frame. A held note
                        // follows the channel pedal again on the next frame.
                        note.release = Some(if timeline.at(end).0.value >= Some(64) {
                            midi.release(channel, (end + 1).min(c.frame(c.project.beats())))
                        } else {
                            end
                        });
                    }
                    _ => {}
                }
                note.lanes.push(timeline);
            }
        }
        Ok(notes)
    }

    pub(in super::super::super) fn dispatch(
        &self,
        start: u64,
        frames: usize,
        mut sink: impl FnMut(Control, Range<usize>, Change),
    ) {
        for lane in &self.lanes {
            lane.visit(Some(start), frames, |span, event| {
                if event.value.is_some() {
                    sink(lane.control, span, event);
                }
            });
        }
    }

    /// Overlay just the active part of this note on a private channel copy.
    pub(in super::super::super) fn prepare(
        &self,
        start: u64,
        channel: Option<&[Expression]>,
        block: &mut [Expression],
    ) {
        if let Some(channel) = channel {
            block.copy_from_slice(channel);
        } else {
            block.fill(Expression::default());
        }
        self.dispatch(start, block.len(), |control, span, event| {
            control.apply(&mut block[span], event);
        });
    }
}
