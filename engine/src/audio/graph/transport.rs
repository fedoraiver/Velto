//! Keep the arrangement immutable. Each non-overlapping voice can have at
//! most one occurrence crossing the playhead in the current loop pass.
use super::{Channel, Expression, Graph, LocalSource, ScheduledNote, Stereo, Voice};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Default)]
pub(super) struct Shift {
    pub(super) end: u64,
    pub(super) elapsed: u64,
    pub(super) pitch: f64,
    ratio: f64,
}

impl Shift {
    pub(super) fn advance(&mut self, frame: u64, frames: usize) {
        let left = self.end.saturating_sub(frame).saturating_sub(self.elapsed);
        let count = left.min(frames as u64);
        self.elapsed += count;
        self.pitch += count as f64 * self.ratio;
    }
}

#[derive(Clone, Copy)]
pub(super) struct NoteWindow<'a> {
    pub(super) start: u64,
    pub(super) paused: bool,
    pub(super) shifts: &'a [Shift],
}

pub(super) struct Span<'a> {
    pub(super) scheduled: &'a ScheduledNote,
    pub(super) first: usize,
    pub(super) last: usize,
    pub(super) shift: Shift,
}

impl<'a> NoteWindow<'a> {
    // Synth and hosted MIDI use the same half-open intervals. A pause can
    // shorten one occurrence but never bring forward the next attack.
    pub(super) fn spans(
        self,
        id: usize,
        voice: &'a Voice,
        frames: usize,
    ) -> impl Iterator<Item = Span<'a>> + 'a {
        let first = voice.notes.partition_point(|n| n.note.end <= self.start);
        let limit = self.start + if self.paused { 0 } else { frames as u64 };
        let shift = self.shifts.get(id).copied().unwrap_or_default();
        voice.notes[first..]
            .iter()
            .take_while(move |n| n.note.start < limit)
            .filter_map(move |scheduled| {
                let note = &scheduled.note;
                // Ends strictly increase within a voice, even across unisons.
                let shift = if note.end == shift.end {
                    shift
                } else {
                    Shift::default()
                };
                let first = note.start.saturating_sub(self.start) as usize;
                let left = (note.end - self.start).saturating_sub(shift.elapsed);
                let last = left.min(frames as u64) as usize;
                (first < last).then_some(Span {
                    scheduled,
                    first,
                    last,
                    shift,
                })
            })
    }
}

impl Voice {
    fn crossing(&self, frame: u64) -> Option<&ScheduledNote> {
        let i = self.notes.partition_point(|n| n.note.end <= frame);
        self.notes.get(i).filter(|n| n.note.start < frame)
    }
}

impl Channel {
    fn suppress(&mut self, frame: u64, channel: Option<u8>) {
        for (voice, shift) in self.instrument.voices.iter().zip(&mut self.shifts) {
            if let Some(n) = voice.crossing(frame)
                && channel.is_none_or(|ch| ch == n.channel)
            {
                *shift = Shift {
                    end: n.note.end,
                    elapsed: n.note.end - frame,
                    ..Default::default()
                };
            }
        }
    }

    fn pause(&mut self, frame: u64) -> u64 {
        if self
            .host_midi
            .as_ref()
            .is_some_and(|midi| midi.source == LocalSource::Silent)
        {
            return 0;
        }
        let mut longest = 0;
        self.controls.hold(&self.instrument.midi, frame, 1);
        let channel = self.controls.block(self.instrument.channel.unwrap_or(1));
        for (voice, shift) in self.instrument.voices.iter().zip(&mut self.shifts) {
            let Some(n) = voice.crossing(frame) else {
                continue;
            };
            if n.note.end != shift.end {
                *shift = Shift {
                    end: n.note.end,
                    ..Default::default()
                };
            }
            let mut expression = [channel.map_or(Expression::default(), |block| block[0])];
            if let Some(binding) = &n.expression {
                binding.prepare(frame, channel.map(|block| &block[..1]), &mut expression);
            }
            // Resume at the current phase even after several pauses under
            // different channel or note-local bend values.
            shift.ratio = expression[0].pitch_ratio();
            longest = longest.max((n.note.end - frame).saturating_sub(shift.elapsed));
        }
        longest
    }
}

impl Graph {
    pub(in super::super) fn pause(&mut self, input_frame: u64) -> usize {
        if self.nodes.next_input != Some(input_frame) {
            // There may have been a seek or a plan change before the first
            // source pass. No note was started by this plan in that case.
            self.skip_chase(input_frame);
        }
        self.nodes.paused = Some(input_frame);
        self.nodes
            .channels
            .iter_mut()
            .map(|node| node.pause(input_frame))
            .max()
            .unwrap_or(0)
            .try_into()
            .unwrap_or(usize::MAX)
    }

    pub(in super::super) fn resume(&mut self) {
        self.nodes.paused = None;
    }

    /// Apply before priming a replacement plan at a paused position.
    pub(in super::super) fn skip_chase(&mut self, input_frame: u64) {
        for node in &mut self.nodes.channels {
            node.suppress(input_frame, None);
        }
    }

    pub(in super::super) fn stop_sounds(
        &mut self,
        track: Option<usize>,
        input_frame: u64,
        rate: f64,
    ) {
        let selected = match track {
            None => None,
            Some(index) => {
                let Some(slot) = self.output_slot(index) else {
                    return;
                };
                Some(slot)
            }
        };
        let affected = |slot| selected.is_none_or(|s| s == slot);
        let part = selected
            .and_then(|slot| self.nodes.channels[slot].note_target)
            .filter(|target| target.is_part());
        let shared = part.filter(|target| {
            self.nodes.channels.iter().enumerate().any(|(i, node)| {
                !affected(i) && node.note_target.is_some_and(|t| t.slot == target.slot)
            })
        });
        for (slot, node) in self.nodes.channels.iter_mut().enumerate() {
            let keep_parts = shared.is_some_and(|target| target.slot == slot);
            if let Some(target) = shared.filter(|target| target.slot == slot) {
                // Part channels are unique on a shared instrument. Let the
                // MIDI scheduler release only this part's held IDs.
                node.suppress(input_frame, Some(target.channel(1)));
                if (affected(slot) || target.return_slot.is_some())
                    && let Some(midi) = &mut node.host_midi
                    && let Some(insert) = node.inserts.first()
                {
                    midi.stop_part(
                        target.channel(1),
                        target.return_slot,
                        insert.arrival + insert.latency.frames.len(),
                    );
                }
            }
            for output in &mut node.outputs {
                let from = affected(slot) && !(keep_parts && output.aux_return.is_some());
                let into = output.target.is_some_and(affected);
                if from || into {
                    output.delay.clear();
                    // Do not feed the smoothing ramp back into a reset effect.
                    if from && !into {
                        output.fade.stop(rate);
                    } else {
                        output.fade = Fade::default();
                    }
                }
            }
            if !affected(slot) {
                continue;
            }
            if !keep_parts {
                node.suppress(input_frame, None);
                if let Some(midi) = &mut node.host_midi {
                    midi.stop_sounds();
                }
            }
            node.source_delay.clear();
            node.fader_delay.clear();
            for insert in &mut node.inserts {
                insert.align.clear();
                insert.latency.clear();
                if let Some(worker) = &mut insert.worker
                    && !(keep_parts && worker.instrument)
                {
                    worker.stop_sounds();
                }
            }
            if let Some(delay) = self.level_delays.get_mut(slot) {
                delay.clear();
            }
        }
        if let Some((slot, renderer)) = &mut self.nodes.ara
            && affected(*slot)
        {
            renderer.stop_sounds();
        }
        if selected.is_none() {
            self.nodes.master.click_delay.clear();
        }
        self.outputs.stop_sounds(selected, rate);
    }
}

/// Smooth the discontinuity at each audible destination, after its delay.
/// No old signal enters a reset processor or delays a new note.
#[derive(Default)]
pub(in super::super) struct Fade {
    last: Stereo,
    difference: Stereo,
    remaining: usize,
    length: usize,
}

impl Fade {
    pub(in super::super) fn stop(&mut self, rate: f64) {
        self.length = (0.002 * rate).round().max(1.) as usize;
        self.remaining = self.length;
    }

    pub(super) fn active(&self) -> bool {
        self.remaining != 0
    }

    pub(in super::super) fn apply(&mut self, mut sample: Stereo) -> Stereo {
        if self.remaining != 0 {
            if self.remaining == self.length {
                self.difference = [self.last[0] - sample[0], self.last[1] - sample[1]];
            }
            self.remaining -= 1;
            let scale = self.remaining as f32 / self.length as f32;
            sample[0] += scale * self.difference[0];
            sample[1] += scale * self.difference[1];
        }
        self.last = sample;
        sample
    }
}
