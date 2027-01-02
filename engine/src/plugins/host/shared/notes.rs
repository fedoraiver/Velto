//! Local event staging. The wire still carries at most NOTES per packet.
use super::{FRAMES, NOTES, Note};
use std::collections::VecDeque;

// One full packet per dense automation fragment, reserved before publication.
pub(crate) const BATCH_NOTES: usize = NOTES * (FRAMES / super::super::Schedule::SAFE_FRAMES);
const _: () = assert!(BATCH_NOTES >= NOTES && BATCH_NOTES < u16::MAX as usize);

pub(crate) struct NotePackets<'a>(&'a [Note]);

impl<'a> NotePackets<'a> {
    // Validate the complete, already delayed slice before sending any prefix.
    // Equal offsets are indivisible, including releases and replacement attacks.
    pub(crate) fn new(notes: &'a [Note], frames: usize) -> Option<Self> {
        if notes.len() > BATCH_NOTES
            || frames > FRAMES
            || !notes.is_sorted_by_key(|e| e.offset)
            || notes
                .last()
                .is_some_and(|e| usize::from(e.offset) >= frames)
            || notes
                .windows(NOTES + 1)
                .any(|w| w[0].offset == w[NOTES].offset)
        {
            return None;
        }
        Some(Self(notes))
    }

    // The first record that would not fit sets an exclusive frame boundary.
    // A clock or automation cut can still shorten the fragment.
    pub(crate) fn limit(&self, offset: usize, remaining: usize) -> usize {
        self.0
            .get(NOTES)
            .map_or(remaining, |e| remaining.min(usize::from(e.offset) - offset))
    }

    pub(crate) fn take_before(&mut self, end: usize) -> &'a [Note] {
        let count = self.0.partition_point(|e| usize::from(e.offset) < end);
        let (part, rest) = self.0.split_at(count);
        self.0 = rest;
        part
    }
}

// Count unwrapped frames so loops, stopped live taps and the final drain
// preserve release order. Only an instrument uses the delayed copy.
pub(crate) struct NoteDelay {
    position: u64,
    delay: u64,
    pending: VecDeque<(u64, Note)>,
    due: Vec<Note>,
}

impl NoteDelay {
    pub(crate) fn new(delay: usize) -> Self {
        Self {
            position: 0,
            delay: delay as u64,
            pending: VecDeque::with_capacity(delay.div_ceil(FRAMES) * NOTES + BATCH_NOTES),
            due: Vec::with_capacity(BATCH_NOTES),
        }
    }

    pub(crate) fn clear(&mut self) {
        self.pending.clear();
        self.due.clear();
    }

    pub(crate) fn advance(&mut self, events: &[Note], frames: usize) -> Option<&[Note]> {
        NotePackets::new(events, frames)?;
        let start = self.position;
        let end = start + frames as u64;
        let at = |e: &Note| start + self.delay + u64::from(e.offset);
        let old = self.pending.partition_point(|&(time, _)| time < end);
        let incoming = events.partition_point(|e| at(e) < end);
        // Count the exact spans we will consume. A rejection leaves both the
        // queue and its cursor untouched, even after many short fragments.
        if old + incoming > BATCH_NOTES
            || self.pending.len() - old + events.len() - incoming > self.pending.capacity()
        {
            return None;
        }
        self.due.clear();
        for _ in 0..old {
            let (time, mut event) = self.pending.pop_front()?;
            event.offset = (time - start) as u16;
            self.due.push(event);
        }
        for &event in &events[..incoming] {
            self.due.push(Note {
                offset: (at(&event) - start) as u16,
                ..event
            });
        }
        for &event in &events[incoming..] {
            self.pending.push_back((at(&event), event));
        }
        self.position = end;
        Some(&self.due)
    }
}

#[cfg(test)]
mod tests;
