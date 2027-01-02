//! Pack the worker's validated notes into bounded VST2 event storage.
use super::{
    abi::*,
    shared::{Note, mpe::Members},
};

pub(super) struct MidiBuffer {
    list: Events,
    messages: [Midi; MAX_EVENTS],
    members: Members,
    silence: bool,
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
            members: Members::default(),
            silence: false,
        })
    }

    pub(super) fn stop_sounds(&mut self) {
        // Deliver these with the first replacing call after reactivation.
        // effProcessEvents alone need not consume the borrowed messages.
        self.silence = true;
    }

    pub(super) fn send(
        &mut self,
        handle: Handle,
        notes: &[Note],
        first: usize,
        reset: bool,
    ) -> bool {
        self.list.count = 0;
        let mut push = |delta: usize, [status, a, b]: [u8; 3]| {
            self.messages[self.list.count as usize] = Midi {
                kind: 1,
                size: size_of::<Midi>() as i32,
                delta: delta as i32,
                data: [status, a, b, 0],
                ..Default::default()
            };
            self.list.count += 1;
        };
        if reset || self.silence {
            self.members.reset(|data| push(0, data));
        }
        if std::mem::take(&mut self.silence) {
            for channel in 0..16 {
                for controller in STOP_CONTROLLERS {
                    push(0, [0xb0 | channel, controller, 0]);
                }
            }
        }
        if notes.first().is_some_and(|n| usize::from(n.offset) < first)
            || !self.members.send(notes, |offset, data| {
                push(usize::from(offset) - first, data)
            })
        {
            return false;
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

    fn accepting_handle() -> Handle {
        unsafe extern "C" fn accept(
            _: *mut Effect,
            _: i32,
            _: i32,
            _: isize,
            _: *mut c_void,
            _: f32,
        ) -> isize {
            1
        }
        Handle {
            raw: std::ptr::null_mut(),
            dispatch: accept,
        }
    }

    #[test]
    fn stop_sounds_vst2_clears_pedals_and_members_before_the_same_key_restarts() {
        let handle = accepting_handle();
        let mut events = MidiBuffer::new();
        let attack = Note {
            kind: Note::ON,
            flags: Note::BEND,
            bend: 4096,
            key: 64,
            velocity: 100,
            id: 1,
            ..Default::default()
        };
        assert!(events.send(handle, &[attack], 0, false));
        events.stop_sounds();
        events.stop_sounds();
        let fresh = Note { id: 2, ..attack };
        assert!(events.send(handle, &[fresh], 0, false));
        let messages = &events.messages[..events.list.count as usize];
        assert_eq!(messages.len(), 2 + 16 * 5 + 2);
        assert!(messages.iter().all(|m| m.delta == 0));
        assert_eq!(messages[0].data, [0x81, 64, 0, 0]);
        assert_eq!(messages[1].data, [0xe1, 0, 64, 0]);
        for (channel, control) in messages[2..82].chunks_exact(5).enumerate() {
            for (event, cc) in control.iter().zip([64, 66, 69, 123, 120]) {
                assert_eq!(event.data, [0xb0 | channel as u8, cc, 0, 0]);
            }
        }
        assert_eq!(messages[82].data, [0xe1, 0, 96, 0]);
        assert_eq!(messages[83].data, [0x91, 64, 100, 0]);
        let off = Note {
            kind: Note::OFF,
            flags: 0,
            velocity: 0,
            ..attack
        };
        assert!(events.send(handle, &[off], 0, false));
        assert_eq!(events.list.count, 0);
        assert!(events.send(handle, &[Note { id: 2, ..off }], 0, false));
        assert_eq!(events.list.count, 2);
        assert_eq!(events.messages[0].data, [0x81, 64, 0, 0]);
    }

    #[test]
    fn mpe_vst2_split_rebases_every_message_and_reset_keeps_the_attack_identity() {
        let handle = accepting_handle();
        let mut events = MidiBuffer::new();
        let attack = Note {
            id: 50_000,
            slot: 8,
            offset: 21,
            kind: Note::ON,
            key: 62,
            velocity: 100,
            flags: Note::BEND,
            bend: -1,
            ..Default::default()
        };
        assert!(events.send(handle, &[attack], 12, false));
        assert_eq!(events.list.count, 2);
        assert_eq!(events.messages[0].data, [0xe1, 127, 63, 0]);
        assert_eq!(events.messages[1].data, [0x91, 62, 100, 0]);
        assert!(events.messages[..2].iter().all(|m| m.delta == 9));
        let change = Note {
            kind: Note::EXPRESSION,
            offset: 28,
            flags: Note::PRESSURE,
            pressure: 70,
            ..attack
        };
        assert!(events.send(handle, &[change], 28, false));
        assert_eq!(events.list.count, 1);
        assert_eq!(events.messages[0].delta, 0);
        assert_eq!(events.messages[0].data, [0xd1, 70, 0, 0]);
        assert!(events.send(handle, &[], 0, true));
        assert_eq!(events.list.count, 3);
        assert_eq!(events.messages[0].data, [0x81, 62, 0, 0]);
        assert_eq!(events.messages[1].data, [0xe1, 0, 64, 0]);
        assert_eq!(events.messages[2].data, [0xd1, 0, 0, 0]);
    }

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
            kind: Note::ON,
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
