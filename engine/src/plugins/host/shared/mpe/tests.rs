//! Pure packet and MIDI bytes. No host, device or processing callback.
use super::*;

fn attack(slot: u8) -> Note {
    Note {
        id: 1000 + i32::from(slot),
        slot,
        key: 60,
        kind: Note::ON,
        velocity: 92,
        flags: Note::AXES,
        bend: -8192,
        pressure: 127,
        slide: 22,
        ..Default::default()
    }
}

fn release(note: Note) -> Note {
    Note {
        kind: Note::OFF,
        flags: 0,
        velocity: 0,
        ..note
    }
}

fn messages(members: &mut Members, note: Note) -> Vec<[u8; 3]> {
    let mut out = Vec::new();
    assert!(members.send(note, |data| out.push(data)));
    out
}

#[test]
fn mpe_members_isolate_unisons_and_reset_every_used_axis() {
    let mut members = Members::default();
    let a = attack(0);
    let b = attack(1);
    assert_eq!(
        messages(&mut members, a),
        [[0xe1, 0, 0], [0xd1, 127, 0], [0xb1, 74, 22], [0x91, 60, 92]]
    );
    assert_eq!(messages(&mut members, b)[3], [0x92, 60, 92]);
    let update = Note {
        kind: Note::EXPRESSION,
        flags: Note::BEND,
        bend: 8191,
        ..b
    };
    assert_eq!(messages(&mut members, update), [[0xe2, 127, 127]]);
    assert_eq!(
        messages(&mut members, release(a)),
        [[0x81, 60, 0], [0xe1, 0, 64], [0xd1, 0, 0], [0xb1, 74, 64]]
    );
    let replacement = Note {
        id: 7000,
        flags: Note::SLIDE,
        ..a
    };
    assert_eq!(
        messages(&mut members, replacement),
        [[0xb1, 74, 22], [0x91, 60, 92]]
    );
    assert!(messages(&mut members, release(a)).is_empty());
    assert!(messages(&mut members, Note { key: 61, ..update }).is_empty());
    let wrong_channel = Note {
        channel: 1,
        ..update
    };
    assert!(messages(&mut members, wrong_channel).is_empty());
    let mut reset = Vec::new();
    members.reset(|data| reset.push(data));
    assert_eq!(reset.len(), 6);
    assert_eq!(&reset[..2], &[[0x81, 60, 0], [0xb1, 74, 64]]);
    assert_eq!(reset[2], [0x82, 60, 0]);
    members.reset(|_| panic!("duplicate reset"));
    assert!(messages(&mut members, update).is_empty());
}

#[test]
fn mpe_steals_only_a_member_and_discards_its_late_messages() {
    let mut members = Members::default();
    let plain = Note {
        flags: 0,
        channel: 1,
        ..attack(0)
    };
    assert_eq!(messages(&mut members, plain), [[0x91, 60, 92]]);
    for slot in 1..=14 {
        assert_eq!(messages(&mut members, attack(slot))[3][0], 0x91 + slot);
    }
    let stolen = attack(1);
    let next = attack(15);
    let batch = messages(&mut members, next);
    assert_eq!(&batch[..2], &[[0x82, 60, 0], [0xe2, 0, 64]]);
    assert_eq!(batch.last(), Some(&[0x92, 60, 92]));
    let change = |n| Note {
        kind: Note::EXPRESSION,
        ..n
    };
    assert!(messages(&mut members, change(stolen)).is_empty());
    assert!(messages(&mut members, release(stolen)).is_empty());
    assert_eq!(messages(&mut members, change(next))[0], [0xe2, 0, 0]);
    let live = Note {
        channel: 2,
        flags: 0,
        ..attack(80)
    };
    let batch = messages(&mut members, live);
    assert_eq!(batch[0], [0x82, 60, 0]);
    assert_eq!(batch[4], [0x92, 60, 92]);
    assert!(messages(&mut members, change(next)).is_empty());
    assert_eq!(messages(&mut members, release(plain)), [[0x81, 60, 0]]);
}

#[test]
fn mpe_fixed_parts_never_broadcast_or_borrow_another_channel() {
    let mut members = Members::default();
    for slot in 0..2 {
        let note = Note {
            flags: Note::FIXED | Note::AXES,
            channel: 13,
            ..attack(slot)
        };
        assert_eq!(messages(&mut members, note), [[0x9d, 60, 92]]);
        let update = Note {
            kind: Note::EXPRESSION,
            ..note
        };
        assert!(messages(&mut members, update).is_empty());
    }
}

#[test]
fn mpe_packet_rejects_invalid_values_before_delivery() {
    let mut packet = super::super::Packet::allocate();
    packet.block.frames = 8;
    packet.block.count = 1;
    let n = attack(1);
    packet.block.notes[0] = n;
    assert!(packet.valid(0));
    for event in [
        Note { kind: 3, ..n },
        Note { slot: 128, ..n },
        Note { id: -1, ..n },
        Note { flags: 16, ..n },
        Note { offset: 8, ..n },
        Note { bend: 8192, ..n },
        Note { bend: -8193, ..n },
        Note { pressure: 128, ..n },
        Note { slide: 128, ..n },
        Note {
            kind: Note::OFF,
            ..n
        },
        Note {
            kind: Note::EXPRESSION,
            flags: 0,
            ..n
        },
    ] {
        packet.block.notes[0] = event;
        assert!(!packet.valid(0));
    }
}
