//! Inspect the live queue and ownership masks only. No stream or audio frames.
use super::*;
use crate::audio::live::{Voices, queue};
use ringbuf::traits::Consumer;
use serde_json::json;

fn fixture() -> (Project, Input, Voices) {
    let p = crate::format::parse(
        r#"velto 1 id chain
title "Input"
meter 4/4
tempo 120
bars 2
track keys "Keys"
  midi_processor octave transpose 12
  midi_processor soft velocity 50 2
  midi_processor wheel scale_cc 11 50
end
track dry "Dry"
end
finish"#,
    )
    .unwrap();
    let (_, monitor) = triple_buffer::TripleBuffer::default().split();
    let (mut input, voices) = queue(48000., monitor);
    input.reconcile(&p);
    (p, input, voices)
}

fn key(trigger: &str) -> MidiInput {
    serde_json::from_value(json!({
        "action":"note_on","source":"keys","window":"main","trigger_id":trigger,
        "target":"keys","note":60,"velocity":96,"channel":2
    }))
    .unwrap()
}

fn targets() -> [(String, Sound); 1] {
    [("keys".into(), Sound::Sine)]
}

fn next(voices: &mut Voices) -> Event {
    voices.events.try_pop().unwrap()
}

#[test]
fn midi_chain_fanout_and_repeats_keep_original_identity_and_one_mapping_per_route() {
    let (mut p, mut input, mut voices) = fixture();
    let mut message = key("chord");
    message.action = MidiAction::Chord;
    message.target = None;
    message.targets = Some(vec!["keys".into(), "dry".into()]);
    message.notes = Some(vec![60, 120, 127]);
    message.note = None;
    message.validate().unwrap();
    let tracks = [("keys".into(), Sound::Sine), ("dry".into(), Sound::Sine)];
    input.press(1, &message, &tracks).unwrap();
    let wet = [(72, 50), (127, 50), (127, 50)];
    let dry = [(60, 96), (120, 96), (127, 96)];
    for (slot, expected) in wet.into_iter().chain(dry).enumerate() {
        let Event::Start(index, voice) = next(&mut voices) else {
            panic!("Missing attack");
        };
        assert_eq!((index, voice.channel), (slot, 2));
        assert_eq!((voice.note.midi, voice.note.velocity), expected);
    }
    let repeated = input.repeated(1, &message).unwrap();
    assert_eq!(repeated.notes, message.notes);
    assert_eq!(repeated.velocity, Some(96));
    assert_eq!(repeated.targets, message.targets);
    p.tracks.reverse();
    input.reconcile(&p);
    assert_eq!(input.len(), 6);
    p.tracks[1].midi_chain[0].bypassed = true;
    input.reconcile(&p);
    assert!(matches!(
        next(&mut voices),
        Event::Stop {
            slots: 7,
            cancel: true
        }
    ));
    assert_eq!(input.len(), 3);
    assert_eq!(input.lift(1, &message), 3);
    assert!(matches!(
        next(&mut voices),
        Event::Stop {
            slots: 56,
            cancel: false
        }
    ));
    assert!(voices.events.try_pop().is_none());
}

#[test]
fn midi_chain_cc_stack_and_release_are_always_mapped_from_the_raw_message() {
    let (p, mut input, mut voices) = fixture();
    let mut cc = key("wheel");
    cc.action = MidiAction::Cc;
    cc.controller = Some(11);
    cc.value = Some(101);
    cc.release_value = Some(41);
    cc.note = None;
    cc.velocity = None;
    let mut pending = Input::default();
    pending.reconcile(&p);
    pending.press(1, &cc, &targets()).unwrap();
    input.attach(&mut pending);
    input.press(1, &key("key"), &targets()).unwrap();
    let Event::Start(_, voice) = next(&mut voices) else {
        panic!("Missing attack");
    };
    assert_eq!(voice.controls.expression, Some(51));
    assert_eq!(input.repeated(1, &cc).unwrap().value, Some(101));
    let mut second = cc.clone();
    second.trigger_id = Some("other".into());
    second.value = Some(60);
    input.press(1, &second, &targets()).unwrap();
    let mut read = || {
        let Event::Adjust { slots, controls } = next(&mut voices) else {
            panic!("Missing controller update");
        };
        assert_eq!(slots, 1);
        controls.expression
    };
    assert_eq!(read(), Some(30));
    assert_eq!(input.lift(1, &second), 1);
    assert_eq!(read(), Some(51));
    assert_eq!(input.lift(1, &cc), 1);
    assert_eq!(read(), Some(21));
    assert_eq!(input.controls().next().unwrap().value, Some(41));
    let mut bypassed = p;
    bypassed.tracks[0].midi_chain[2].bypassed = true;
    input.reconcile(&bypassed);
    assert!(matches!(next(&mut voices), Event::Stop { .. }));
    input.press(1, &key("next"), &targets()).unwrap();
    let Event::Start(_, voice) = next(&mut voices) else {
        panic!("Missing attack under bypass");
    };
    assert_eq!(voice.controls.expression, Some(41));
    bypassed.id = "next_project".into();
    input.reconcile(&bypassed);
    assert_eq!(input.controls().count(), 0);
    assert!(!input.has_notes());
}

#[test]
fn midi_chain_removal_cancels_deferred_unisons_even_at_the_voice_limit() {
    let (mut p, mut input, mut voices) = fixture();
    let pedal = serde_json::from_value(json!({
        "action":"sustain","source":"keys","window":"main","trigger_id":"pedal",
        "target":"keys","channel":2
    }))
    .unwrap();
    input.press(1, &pedal, &targets()).unwrap();
    for i in 0..POLYPHONY {
        let note = key(&format!("key{i}"));
        input.press(1, &note, &targets()).unwrap();
        assert_eq!(input.lift(1, &note), 1);
    }
    assert!(input.press(2, &key("extra"), &targets()).is_err());
    assert_eq!(input.len(), POLYPHONY);
    p.tracks[0].midi_chain.clear();
    input.reconcile(&p);
    input.reconcile(&p);
    assert!(!input.has_notes());
    assert_eq!(input.lift(1, &pedal), 0);
    assert!(matches!(next(&mut voices), Event::Adjust { slots: 0, .. }));
    for _ in 0..POLYPHONY {
        assert!(matches!(next(&mut voices), Event::Start(_, _)));
    }
    assert!(matches!(
        next(&mut voices),
        Event::Stop {
            slots: u64::MAX,
            cancel: true
        }
    ));
    input.press(2, &key("new"), &targets()).unwrap();
    let Event::Start(0, voice) = next(&mut voices) else {
        panic!("Slot was not freed");
    };
    assert_eq!((voice.note.midi, voice.note.velocity), (60, 96));
    assert_eq!(input.release(|h| h.connection == 1), 0);
    assert_eq!(input.release(|h| h.connection == 2), 1);
    assert!(!input.has_notes());
}

#[test]
fn midi_chain_reorder_and_project_switch_invalidate_only_the_old_attacks() {
    let (mut p, mut input, mut voices) = fixture();
    p.tracks[0].midi_chain[1].bypassed = true;
    input.reconcile(&p);
    input.press(1, &key("first"), &targets()).unwrap();
    p.tracks[0].midi_chain.remove(1);
    input.reconcile(&p);
    assert_eq!(input.len(), 1);
    p.tracks[0].midi_chain.swap(0, 1);
    input.reconcile(&p);
    assert_eq!(input.len(), 0);
    input.press(2, &key("second"), &targets()).unwrap();
    p.id = "replacement".into();
    input.reconcile(&p);
    // Only the corresponding attack may be cancelled. The queue owns
    // slot reuse until the consumer has processed the preceding events.
    for _ in 0..2 {
        let Event::Start(slot, _) = next(&mut voices) else {
            panic!("Missing queued attack");
        };
        assert!(matches!(
            next(&mut voices),
            Event::Stop { slots, cancel: true } if slots == 1 << slot
        ));
    }
    assert!(voices.events.try_pop().is_none());
    assert!(!input.has_notes());
}

#[test]
fn midi_chain_first_plan_keeps_the_pedal_in_both_attach_orders() {
    let (p, _, _) = fixture();
    let pedal: MidiInput = serde_json::from_value(json!({
        "action":"cc","controller":64,"value":127,"release_value":0,
        "source":"keys","window":"main","trigger_id":"pedal","target":"keys","channel":2
    }))
    .unwrap();
    for attach_first in [false, true] {
        let mut pending = Input::default();
        pending.reconcile(&p);
        pending.press(1, &pedal, &targets()).unwrap();
        let (_, monitor) = triple_buffer::TripleBuffer::default().split();
        let (mut input, mut voices) = queue(48000., monitor);
        if attach_first {
            input.attach(&mut pending);
            input.reconcile(&p);
        } else {
            input.reconcile(&p);
            input.attach(&mut pending);
        }
        let note = key("held");
        input.press(1, &note, &targets()).unwrap();
        let Event::Start(_, voice) = next(&mut voices) else {
            panic!("Missing transposed attack");
        };
        assert_eq!(voice.note.midi, 72);
        assert_eq!(input.lift(1, &note), 1);
        assert_eq!(input.len(), 1);
        assert_eq!(input.lift(1, &pedal), 1);
        assert_eq!(input.len(), 0);
    }
}

#[test]
fn midi_chain_incomplete_note_cannot_reserve_a_queue_slot() {
    let (_, mut input, mut voices) = fixture();
    let mut message = key("missing");
    message.velocity = None;
    assert!(input.press(1, &message, &targets()).is_err());
    message.velocity = Some(64);
    message.channel = None;
    assert!(input.press(1, &message, &targets()).is_err());
    assert!(!input.has_notes());
    assert!(voices.events.try_pop().is_none());
}
