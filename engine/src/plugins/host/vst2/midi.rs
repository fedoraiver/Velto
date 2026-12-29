//! Pack the worker's validated notes into bounded VST2 event storage.
use super::{
    abi::*,
    shared::{NOTES, Note},
};

pub(super) struct MidiBuffer {
    list: Events,
    messages: [Midi; MAX_EVENTS],
    held: [Option<Note>; NOTES],
}

impl MidiBuffer {
    pub(super) fn new() -> Box<Self> {
        Box::new(Self {
            list: Events {
                count: 0,
                reserved: 0,
                items: [std::ptr::null_mut(); MAX_EVENTS],
            },
            messages: [Midi::default(); MAX_EVENTS],
            held: [None; NOTES],
        })
    }

    fn push(&mut self, note: Note, delta: u32) {
        // Packet validation bounds the channel, key and velocity. Each fragment
        // can add at most NOTES releases and NOTES incoming messages.
        self.messages[self.list.count as usize] = Midi {
            kind: 1,
            size: size_of::<Midi>() as i32,
            delta: delta as i32,
            data: [
                (if note.on == 1 { 0x90 } else { 0x80 }) | note.channel,
                note.key,
                note.velocity,
                0,
            ],
            ..Default::default()
        };
        self.list.count += 1;
    }

    pub(super) fn send(
        &mut self,
        handle: Handle,
        notes: &[Note],
        first: usize,
        reset: bool,
    ) -> bool {
        self.list.count = 0;
        if reset {
            for i in 0..NOTES {
                if let Some(note) = self.held[i].take() {
                    self.push(
                        Note {
                            on: 0,
                            velocity: 0,
                            ..note
                        },
                        0,
                    );
                }
            }
        }
        for &note in notes {
            let Some(slot) = self.held.get_mut(note.id as usize) else {
                return false;
            };
            *slot = (note.on == 1).then_some(note);
            self.push(note, note.offset - first as u32);
        }
        let count = self.list.count as usize;
        if count == 0 {
            return true;
        }
        for (p, message) in self.list.items[..count].iter_mut().zip(&mut self.messages) {
            *p = message;
        }
        // SAFETY: messages and pointer table live through the following
        // replacing call. The effect may not retain them after that call.
        // Several dispatchers consume the events and return zero. This
        // opcode has no portable acknowledgement to treat as a host fault.
        unsafe {
            handle.send(Op::Events, 0, 0, (&raw mut self.list).cast(), 0.);
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn vst2_zero_return_after_event_delivery_keeps_the_group_alive() {
        static PACKETS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn dispatcher(
            _: *mut Effect,
            op: i32,
            _: i32,
            _: isize,
            ptr: *mut c_void,
            _: f32,
        ) -> isize {
            if op == Op::Events as i32 && !ptr.is_null() {
                // SAFETY: send lends a live table through this synchronous call.
                let table = unsafe { &*ptr.cast::<Events>() };
                if table.count == 1 {
                    PACKETS.fetch_add(1, Ordering::Relaxed);
                }
            }
            0
        }
        let handle = Handle {
            raw: std::ptr::null_mut(),
            dispatch: dispatcher,
        };
        let mut events = MidiBuffer::new();
        let note = Note {
            on: 1,
            offset: 12,
            key: 60,
            velocity: 98,
            channel: 15,
            ..Default::default()
        };
        assert!(events.send(handle, &[note], 7, false));
        assert_eq!(events.messages[0].data, [0x9f, 60, 98, 0]);
        assert_eq!(events.messages[0].delta, 5);
        assert!(events.send(handle, &[], 0, true));
        assert_eq!(events.messages[0].data, [0x8f, 60, 0, 0]);
        assert!(events.send(handle, &[], 0, true));
        assert!(!events.send(handle, &[Note { id: -1, ..note }], 0, false));
        assert_eq!(PACKETS.load(Ordering::Relaxed), 2);
    }
}
