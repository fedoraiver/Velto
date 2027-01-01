//! MIDI 1.0 has no note IDs. Reserve an exclusive lower-zone member for
//! each expressive attack. Plain notes and fixed parts retain their channel.
use super::{FRAMES, NOTES, Note};

const SLOTS: usize = 128;
// A reset releases every slot. One incoming attack can steal a member, then
// send its own attack. Each release or attack has up to three controls.
pub(in super::super) const MESSAGES: usize = (SLOTS + 2 * NOTES) * 4;

#[derive(Clone, Copy)]
struct Voice {
    id: i32,
    key: u8,
    source: u8,
    channel: u8,
    axes: u8,
}

pub(in super::super) struct Members {
    held: [Option<Voice>; SLOTS],
}

impl Default for Members {
    fn default() -> Self {
        Self {
            held: [None; SLOTS],
        }
    }
}

fn controls(channel: u8, event: Note, emit: &mut impl FnMut([u8; 3])) {
    if event.flags & Note::BEND != 0 {
        let bend = (event.bend + 8192) as u16;
        emit([0xe0 | channel, (bend & 127) as u8, (bend >> 7) as u8]);
    }
    if event.flags & Note::PRESSURE != 0 {
        emit([0xd0 | channel, event.pressure, 0]);
    }
    if event.flags & Note::SLIDE != 0 {
        emit([0xb0 | channel, 74, event.slide]);
    }
}

impl Members {
    fn release(&mut self, slot: usize, velocity: u8, emit: &mut impl FnMut([u8; 3])) {
        if let Some(v) = self.held[slot].take() {
            emit([0x80 | v.channel, v.key, velocity]);
            controls(
                v.channel,
                Note {
                    flags: v.axes,
                    slide: 64,
                    ..Default::default()
                },
                emit,
            );
        }
    }

    pub(in super::super) fn reset(&mut self, mut emit: impl FnMut([u8; 3])) {
        for slot in 0..SLOTS {
            self.release(slot, 0, &mut emit);
        }
    }

    fn member(&mut self, emit: &mut impl FnMut([u8; 3])) -> Option<u8> {
        let mut occupied = 1u16; // Channel 1 is the manager.
        let mut oldest = None;
        for (slot, v) in self.held.iter().enumerate() {
            let Some(v) = v else { continue };
            occupied |= 1 << v.channel;
            if v.axes != 0 && oldest.is_none_or(|(id, _, _)| v.id < id) {
                oldest = Some((v.id, slot, v.channel));
            }
        }
        if occupied != u16::MAX {
            return Some(occupied.trailing_ones() as u8);
        }
        let (_, slot, channel) = oldest?;
        self.release(slot, 0, emit);
        Some(channel)
    }

    pub(in super::super) fn send(
        &mut self,
        notes: &[Note],
        mut emit: impl FnMut(u16, [u8; 3]),
    ) -> bool {
        if notes.len() > NOTES
            || !notes.is_sorted_by_key(|n| n.offset)
            || !notes.iter().all(|n| n.valid(FRAMES as u32))
        {
            return false;
        }
        for frame in notes.chunk_by(|a, b| a.offset == b.offset) {
            // Finish releases, then reserve every plain and fixed channel
            // before borrowing any members, independent of slot order.
            let priority = |n: &Note| match n.kind {
                Note::OFF => 0,
                Note::ON if n.flags & Note::AXES == 0 || n.flags & Note::FIXED != 0 => 1,
                Note::ON => 2,
                _ => 3,
            };
            for pass in 0..4 {
                for &note in frame.iter().filter(|n| priority(n) == pass) {
                    if !self.event(note, |data| emit(note.offset, data)) {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn event(&mut self, event: Note, mut emit: impl FnMut([u8; 3])) -> bool {
        let slot = usize::from(event.slot);
        if event.kind != Note::ON {
            // A stolen voice's later updates and release are harmless, even
            // after its member has been reused for another copy of this key.
            let Some(v) = &mut self.held[slot] else {
                return true;
            };
            if (v.id, v.key, v.source) != (event.id, event.key, event.channel) {
                return true;
            }
            if event.kind == Note::OFF {
                self.release(slot, event.velocity, &mut emit);
            } else if v.axes != 0 {
                v.axes |= event.flags & Note::AXES;
                controls(v.channel, event, &mut emit);
            }
            return true;
        }
        if self.held[slot].is_some() {
            return false;
        }
        let axes = event.flags & Note::AXES;
        let member = if axes != 0 && event.flags & Note::FIXED == 0 {
            self.member(&mut emit)
        } else {
            None
        };
        let channel = member.unwrap_or(event.channel);
        if member.is_some() {
            controls(channel, event, &mut emit);
        } else if let Some(owner) = self
            .held
            .iter()
            .position(|v| v.is_some_and(|v| v.channel == channel && v.axes != 0))
        {
            // A live or explicitly routed attack takes priority. Never let it
            // inherit a member's pitch, pressure or slide.
            self.release(owner, 0, &mut emit);
        }
        self.held[slot] = Some(Voice {
            id: event.id,
            source: event.channel,
            key: event.key,
            channel,
            axes: if member.is_some() { axes } else { 0 },
        });
        emit([0x90 | channel, event.key, event.velocity.max(1)]);
        true
    }
}

#[cfg(test)]
mod tests;
