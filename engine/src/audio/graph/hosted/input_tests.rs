//! Event metadata only. No audio buffers, endpoints or device threads.
use super::*;

#[test]
fn vst2_input_instrument_replaces_only_the_synth_and_failure_stays_silent() {
    let mut midi = Midi::new();
    midi.attach(false, 10);
    assert_eq!(midi.source, LocalSource::SynthAndMedia);
    midi.attach(true, 0);
    midi.attach(false, 1024);
    assert_eq!(midi.source, LocalSource::MediaOnly);
    assert!(midi.delay.is_none());
    let mut failed = Midi::new();
    failed.source = LocalSource::Silent;
    failed.attach(false, 1024);
    assert_eq!(failed.source, LocalSource::Silent);
}

#[test]
fn vst2_input_arrival_delays_arrangement_and_live_notes_across_fragments() {
    let mut midi = Midi::new();
    midi.attach(true, 17);
    midi.attach(false, 1041);
    let attack = Event {
        kind: Event::ON,
        key: 60,
        offset: 3,
        ..Default::default()
    };
    let live = Event {
        id: MAX_VOICES as i32,
        key: 44,
        offset: 0,
        ..attack
    };
    midi.push(live);
    midi.push(attack);
    assert!(midi.notes(true, 16).unwrap().is_empty());
    // Independent effects on the strip retain their own input events.
    assert_eq!(midi.notes(false, 16).unwrap()[1].offset, 3);
    midi.count = 0;
    midi.push(Event {
        offset: 0,
        kind: Event::OFF,
        ..live
    });
    midi.push(Event {
        offset: 0,
        kind: Event::OFF,
        ..attack
    });
    let due = midi.notes(true, 4).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!((due[0].id, due[0].offset), (live.id, 1));
    midi.count = 0;
    let due = midi.notes(true, 13).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!((due[0].key, due[0].offset), (60, 0));
    let releases = midi.notes(true, 17).unwrap();
    assert_eq!(releases.len(), 2);
    assert!(
        releases
            .iter()
            .all(|e| e.kind == Event::OFF && e.offset == 0)
    );
    assert!(midi.notes(true, 128).unwrap().is_empty());
}

#[test]
fn vst2_input_event_time_uses_the_delayed_loop_pass() {
    let p = crate::format::parse(
        "velto 1\ntitle \"Clock\"\ntempo 120\nmeter 4/4\nbars 1\ntrack keys \"Keys\"\nend\nfinish",
    )
    .unwrap();
    let host = Clock::new(p, &Status::default(), 48000.);
    let mut clock = StripClock::new(23998, 24000, Some(12000));
    clock.advance(17);
    let mut ons = NoteOns::default();
    let at = |offset, ons: &mut NoteOns| {
        host.event(
            Some(clock),
            offset,
            17,
            Event {
                offset: offset as u16,
                kind: Event::ON,
                ..Default::default()
            },
            ons,
        )
    };
    assert!((at(1, &mut ons).quarter - 23999. / 24000.).abs() < 1e-10);
    let wrapped = at(2, &mut ons);
    assert_eq!(
        (wrapped.quarter, wrapped.offset, ons.arrangement),
        (0.5, 0, 2)
    );
}

#[test]
fn vst2_input_event_overflow_never_grows_or_publishes_a_partial_batch() {
    let mut delay = NoteDelay::new(3);
    let capacity = delay.pending.capacity();
    let events = [Event::default(); NOTES];
    assert!(delay.advance(&events, 1).unwrap().is_empty());
    assert!(delay.advance(&events, 1).unwrap().is_empty());
    assert!(delay.advance(&[], 4).is_none());
    assert_eq!(delay.pending.capacity(), capacity);
}
