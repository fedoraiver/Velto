//! Inspect only the compiled timelines, the event list and delay metadata.
use super::*;
use crate::audio::controls::Compiler;

const RATE: f64 = 48_000.;
const END: u64 = 24_000;

fn key(start: u64, end: u64) -> Note {
    Note {
        start,
        end,
        midi: 60,
        velocity: 90,
        pitch_origin: 0.,
        cycles_per_frame: 0.,
        gain: 0.,
        sound: crate::model::Sound::Sine,
    }
}

fn source() -> Instrument {
    let text = r#"velto 1
title "Expression"
tempo 120
meter 4/4
bars 2
pattern p 1
  note 1:1 C4 1 90 id first
end
track keys "Keys"
  clip a 1:1 p repeat 2
end
curve_source shape 1
curve_point shape left 0 0 linear
curve_point shape right 1 1 hold
finish"#;
    let p = crate::format::parse(text).unwrap();
    let id = &p.tracks[0].clips[0].notes[0].id;
    let curves = format!(
        "curve_instance bend shape note {id} midi:keys:1:pitch_bend b -8192 8190
         curve_instance pressure shape note {id} midi:keys:1:channel_pressure v 0 100
         curve_instance slide shape note {id} midi:keys:1:cc:74 s 10 110
         curve_instance other shape note {id} midi:keys:1:cc:11 x 1 127
         curve_instance global shape 0 1 midi:keys:1:cc:74 g 90 100
         finish"
    );
    let p = crate::format::parse(&text.replace("finish", &curves)).unwrap();
    let clip = &p.tracks[0].clips[0];
    let mut compiler = Compiler::new(&p, RATE).unwrap();
    let mut plan = compiler.track(0, &p.routing().unwrap()).unwrap();
    let mut source = Instrument::default();
    let first = plan.take_onset(&p, RATE, clip, &clip.notes[0]);
    assert_eq!(first.end, END);
    source.push(key(0, END), 0, first.expression);
    source.push(key(0, END), 0, None);
    source.push(key(END, END + 60), 0, None);
    let repeat = plan.take_onset(&p, RATE, clip, &clip.notes[1]);
    assert!(repeat.expression.is_none());
    source.push(key(repeat.start, repeat.end), 0, repeat.expression);
    source
}

fn events(midi: &mut Midi, source: &Instrument, at: Option<u64>, frames: usize) -> Vec<Event> {
    midi.begin(at, frames, source);
    midi.finish();
    midi.notes(true, frames).unwrap().to_vec()
}

#[test]
fn paused_mpe_holds_ids_and_axes_until_real_release_then_allows_later_attacks() {
    let source = source();
    let mut midi = Midi::new();
    let attacks = events(&mut midi, &source, Some(END - 200), 120);
    let ids: Vec<_> = attacks
        .iter()
        .filter(|e| e.kind == Event::ON)
        .map(|e| e.id)
        .collect();
    assert_eq!(ids.len(), 2);
    let frame = END - 80;
    let mut shifts = [super::super::Shift::default(); 2];
    for shift in &mut shifts {
        shift.end = END;
    }
    let mut schedule = |paused, elapsed, frames| {
        for shift in &mut shifts {
            shift.elapsed = elapsed;
        }
        midi.schedule(
            Some(NoteWindow {
                start: frame,
                paused,
                shifts: &shifts,
            }),
            frames,
            &source,
        );
        midi.finish();
        midi.events.clone()
    };
    assert!(schedule(true, 0, 40).is_empty());
    let released = schedule(true, 40, 60);
    assert_eq!(released.len(), 2);
    for (event, id) in released.iter().zip(ids) {
        assert_eq!((event.kind, event.offset, event.id), (Event::OFF, 40, id));
    }
    let resumed = schedule(false, 80, 100);
    assert!(!resumed.is_empty());
    assert!(resumed.iter().all(|e| e.offset >= 80));
    assert!(
        resumed
            .iter()
            .any(|e| e.kind == Event::ON && e.offset == 80)
    );
}

#[test]
fn stop_sounds_discards_pending_host_attacks_and_old_live_ids() {
    let source = source();
    let mut midi = Midi::new();
    midi.attach(true, 64);
    midi.begin(Some(0), 16, &source);
    midi.live_note(0, 2, key(0, u64::MAX), true);
    midi.finish();
    assert!(midi.notes(true, 16).unwrap().is_empty());
    midi.stop_sounds();
    assert!(midi.held.iter().all(Option::is_none));
    assert!(events(&mut midi, &source, None, 128).is_empty());
    let next = events(&mut midi, &source, Some(END), 96);
    assert!(next.iter().any(|e| e.kind == Event::ON && e.offset == 64));
}

#[test]
fn shared_instrument_stop_isolates_one_return_until_its_next_delayed_attack() {
    let mut midi = Midi::new();
    midi.stop_part(3, Some(1), 8);
    let mut main = [[0.5; 2]; 8];
    let mut returns = [[[1.; 2]; super::super::BLOCK]; 2];
    midi.hold(0, 9, &key(0, 100), 0);
    midi.silence_parts(&mut main, &mut returns);
    assert_eq!(main, [[0.5; 2]; 8]);
    assert_eq!(returns[0][..8], [[1.; 2]; 8]);
    assert_eq!(returns[1][..8], [[0.; 2]; 8]);
    midi.hold(1, 3, &key(0, 100), 3);
    returns[1].fill([1.; 2]);
    midi.silence_parts(&mut main, &mut returns);
    assert_eq!(returns[1][..8], [[0.; 2]; 8]);
    returns[1].fill([1.; 2]);
    midi.silence_parts(&mut main, &mut returns);
    assert_eq!(returns[1][..3], [[0.; 2]; 3]);
    assert_eq!(returns[1][3..8], [[1.; 2]; 5]);
    midi.stop_part(9, None, 0);
    midi.silence_parts(&mut main, &mut returns);
    assert_eq!(main, [[0.; 2]; 8]);
    assert_eq!(returns[0][..8], [[1.; 2]; 8]);
    assert_eq!(returns[1][3..8], [[1.; 2]; 5]);
}

#[test]
fn mpe_graph_chases_the_bound_unison_and_keeps_release_before_reuse() {
    let source = source();
    let mut midi = Midi::new();
    let attack = events(&mut midi, &source, Some(0), 128);
    assert_eq!(attack.len(), 2);
    let a = attack[0];
    assert_eq!((a.kind, a.flags), (Event::ON, Event::AXES));
    assert_eq!((a.bend, a.pressure, a.slide), (-8192, 0, 10));
    assert_eq!(attack[1].flags, 0);
    assert_ne!(a.id, attack[1].id);
    assert!(events(&mut midi, &source, Some(128), 64).is_empty());
    let update = events(&mut midi, &source, Some(192), 64);
    assert_eq!(update.len(), 1);
    let e = update[0];
    assert_eq!((e.kind, e.offset, e.id), (Event::EXPRESSION, 0, a.id));
    assert_eq!((e.flags, e.pressure, e.slide), (Event::AXES, 1, 11));

    midi.rewind = true;
    let seek = events(&mut midi, &source, Some(250), 1);
    assert_eq!(seek.len(), 4);
    assert_eq!((seek[0].kind, seek[0].id), (Event::OFF, a.id));
    let resumed = seek[2];
    assert_eq!(resumed.kind, Event::ON);
    assert_ne!(resumed.id, a.id);
    assert_eq!(resumed.bend, e.bend);
    assert_eq!(resumed.flags, Event::AXES);
    assert_eq!(seek[3].flags, 0);

    let jump = events(&mut midi, &source, Some(END - 2), 1);
    assert_eq!((jump[0].kind, jump[0].id), (Event::OFF, resumed.id));
    assert_eq!((jump[2].kind, jump[2].flags), (Event::ON, Event::AXES));
    let edge = events(&mut midi, &source, Some(END - 1), 3);
    assert_eq!(edge.len(), 3);
    assert!(edge.iter().all(|e| e.offset == 1 && e.flags == 0));
    assert_eq!((edge[0].kind, edge[0].id), (Event::OFF, jump[2].id));
    assert_eq!((edge[2].kind, edge[2].slot), (Event::ON, resumed.slot));
    assert_ne!(edge[2].id, resumed.id);
    let stop = events(&mut midi, &source, None, 1);
    assert_eq!(stop.len(), 1);
    assert_eq!((stop[0].kind, stop[0].id), (Event::OFF, edge[2].id));
    let repeat = events(&mut midi, &source, Some(4 * END), 1);
    assert_eq!(repeat.len(), 1);
    assert_eq!(repeat[0].flags, 0);
}

#[test]
fn mpe_graph_fragmentation_preserves_changed_samples_without_replaying_values() {
    let source = source();
    let capture = |sizes: &[usize]| {
        let mut midi = Midi::new();
        let mut timeline = Vec::new();
        let mut at = 0;
        for &frames in sizes {
            for event in events(&mut midi, &source, Some(at), frames) {
                timeline.push((
                    at + u64::from(event.offset),
                    event.id,
                    event.kind,
                    event.flags,
                    event.bend,
                    event.pressure,
                    event.slide,
                ));
            }
            at += frames as u64;
        }
        timeline
    };
    let expected = capture(&[128; 4]);
    assert_eq!(expected.len(), 4);
    assert_eq!((expected[2].0, expected[3].0), (192, 384));
    assert_eq!(capture(&[1; 512]), expected);
    assert_eq!(capture(&[101, 91, 1, 128, 63, 1, 127]), expected);
}

#[test]
fn mpe_graph_delays_expression_with_the_attack_and_counts_only_attacks() {
    let source = source();
    let mut midi = Midi::new();
    midi.attach(true, 13);
    assert!(events(&mut midi, &source, Some(190), 10).is_empty());
    let due = events(&mut midi, &source, Some(200), 8);
    assert_eq!(due.len(), 3);
    assert_eq!((due[0].offset, due[1].offset, due[2].offset), (3, 3, 5));
    assert_eq!(due[2].kind, Event::EXPRESSION);
    assert_eq!(due[2].id, due[0].id);
    let p = crate::format::parse(
        "velto 1\ntitle \"Clock\"\ntempo 120\nmeter 4/4\nbars 1\ntrack keys \"Keys\"\nend\nfinish",
    )
    .unwrap();
    let clock = Clock::new(p, &Status::default(), RATE);
    let mut ons = NoteOns::default();
    for event in due {
        clock.event(None, 3, 13, event, &mut ons);
    }
    assert_eq!((ons.arrangement, ons.live), (2, 0));
}

#[test]
fn mpe_graph_pedal_tail_resets_once_and_live_notes_stay_plain() {
    let mut source = source();
    source.voices[0].notes.truncate(1);
    source.voices[0].notes[0].note.end = END + 100;
    let mut midi = Midi::new();
    midi.begin(Some(END), 5, &source);
    midi.live_note(0, 0, key(0, u64::MAX), true);
    midi.finish();
    let batch = midi.notes(true, 5).unwrap();
    assert_eq!(batch.len(), 3);
    assert_eq!(batch[0].flags, Event::AXES);
    assert_eq!(batch[1].flags, 0);
    let reset = batch[2];
    assert_eq!((reset.offset, reset.id), (1, batch[0].id));
    assert_eq!((reset.bend, reset.pressure, reset.slide), (0, 0, 64));
    let later = events(&mut midi, &source, Some(END + 5), 2);
    assert_eq!(later.len(), 1);
    assert_eq!(later[0].slot as usize, MAX_VOICES);
    assert_eq!(later[0].kind, Event::OFF);
}
