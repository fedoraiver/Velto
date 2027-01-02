//! Ordered note metadata only. No graph, clocks, buffers or endpoints.
use super::*;

fn notes(count: usize, offset: u16) -> Vec<Note> {
    (0..count)
        .map(|i| Note {
            offset,
            slot: (i % 128) as u8,
            id: i as i32,
            kind: if i < 128 { Note::OFF } else { Note::ON },
            ..Default::default()
        })
        .collect()
}

#[test]
fn stop_sounds_discards_delayed_events_and_keeps_the_next_attack_on_time() {
    let mut delay = NoteDelay::new(5);
    let capacities = (delay.pending.capacity(), delay.due.capacity());
    let mut old = notes(NOTES, 0);
    old.extend(notes(NOTES, 7));
    assert_eq!(delay.advance(&old, 8).unwrap().len(), NOTES);
    assert_eq!(delay.pending.len(), NOTES);
    delay.clear();
    delay.clear();
    assert!(delay.due.is_empty());
    assert_eq!(delay.position, 8);

    let attack = Note {
        kind: Note::ON,
        id: 700,
        offset: 1,
        ..Default::default()
    };
    assert!(delay.advance(&[attack], 5).unwrap().is_empty());
    let due = delay.advance(&[], 2).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!((due[0].id, due[0].offset), (700, 1));
    assert_eq!(capacities, (delay.pending.capacity(), delay.due.capacity()));
}

#[test]
fn mpe_packets_keep_whole_frames_at_256_and_257_events() {
    let mut events = notes(NOTES, 0);
    let mut packets = NotePackets::new(&events, FRAMES).unwrap();
    assert_eq!(packets.limit(0, FRAMES), FRAMES);
    assert_eq!(packets.take_before(FRAMES).len(), NOTES);
    events.insert(0, Note::default());
    for n in &mut events[1..] {
        n.offset = 3;
    }
    let mut packets = NotePackets::new(&events, FRAMES).unwrap();
    assert_eq!(packets.limit(0, FRAMES), 3);
    assert_eq!(packets.take_before(1).len(), 1);
    assert_eq!(packets.limit(1, FRAMES - 1), FRAMES - 1);
    let full = packets.take_before(FRAMES);
    assert_eq!(full.len(), NOTES);
    assert!(full[..128].iter().all(|n| n.kind == Note::OFF));
    assert!(full[128..].iter().all(|n| n.kind == Note::ON));
}

#[test]
fn mpe_packets_reject_an_oversized_later_frame_before_any_prefix() {
    let mut events = notes(NOTES, 0);
    events.extend(notes(NOTES + 1, 127));
    assert!(NotePackets::new(&events, FRAMES).is_none());
    let mut delay = NoteDelay::new(1);
    assert!(delay.advance(&events, FRAMES).is_none());
    assert!(delay.pending.is_empty());
    assert_eq!(delay.position, 0);
    assert!(
        NotePackets::new(
            &[Note {
                offset: 128,
                ..Default::default()
            }],
            FRAMES
        )
        .is_none()
    );
    events.truncate(NOTES + 1);
    events.reverse();
    assert!(NotePackets::new(&events, FRAMES).is_none());
    let excess: Vec<_> = (0..=BATCH_NOTES)
        .map(|i| Note {
            offset: (i / NOTES) as u16,
            ..Default::default()
        })
        .collect();
    assert!(NotePackets::new(&excess, FRAMES).is_none());
}

#[test]
fn mpe_packets_split_dense_delayed_updates_without_reordering() {
    let mut delay = NoteDelay::new(5);
    let capacities = (delay.pending.capacity(), delay.due.capacity());
    let mut updates = notes(64, 0);
    for n in &mut updates {
        n.kind = Note::EXPRESSION;
        n.flags = Note::PRESSURE;
    }
    for value in 0..5 {
        for n in &mut updates {
            n.pressure = value;
        }
        assert!(delay.advance(&updates, 1).unwrap().is_empty());
    }
    let events = delay.advance(&notes(1, 2), 8).unwrap();
    assert_eq!(events.len(), 321);
    let mut packets = NotePackets::new(events, 8).unwrap();
    assert_eq!(packets.limit(0, 8), 4);
    let first = packets.take_before(4);
    assert_eq!(first.len(), NOTES);
    assert_eq!(packets.limit(4, 4), 4);
    let second = packets.take_before(8);
    assert_eq!(second.len(), 65);
    for (index, n) in first.iter().chain(&second[..64]).enumerate() {
        assert_eq!(usize::from(n.offset), index / 64);
        assert_eq!(usize::from(n.pressure), index / 64);
        assert_eq!(usize::from(n.slot), index % 64);
    }
    assert_eq!(second[64].offset, 7);
    assert_eq!(capacities, (delay.pending.capacity(), delay.due.capacity()));
    assert!(delay.advance(&[], 8).unwrap().is_empty());
}

#[test]
fn vst2_input_event_overflow_never_grows_or_publishes_a_partial_batch() {
    let mut delay = NoteDelay::new(32);
    let capacity = delay.pending.capacity();
    let full = notes(NOTES, 0);
    for _ in 0..capacity / NOTES {
        assert!(delay.advance(&full, 1).unwrap().is_empty());
    }
    let saved = (delay.position, delay.pending.len());
    assert!(delay.advance(&full, 1).is_none());
    assert!(delay.advance(&[], 64).is_none());
    assert_eq!((delay.position, delay.pending.len()), saved);
    assert_eq!(delay.pending.capacity(), capacity);
    assert!(delay.due.is_empty());
}
