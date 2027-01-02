//! Exercise hosted MIDI scheduling in memory without a worker or device.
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

const SECOND: usize = RATE as usize;
const RELEASE: usize = 2 * SECOND;
const ECHO: usize = SECOND / 50;

// A struck pair of slightly detuned strings and a faster-decaying partial.
// Four cross-coupled delay lines spread the reflections over time.
struct Piano {
    attack: usize,
    frequency: f64,
    level: f64,
    lines: [Vec<f32>; 4],
}

impl Piano {
    fn new() -> Self {
        Self {
            attack: 0,
            frequency: 0.,
            level: 0.,
            lines: [1493, 1601, 1747, 1867].map(|n| vec![0.; n]),
        }
    }

    fn strike(&mut self, frame: usize, e: &Event) {
        self.attack = frame;
        self.frequency = 440. * 2_f64.powf((f64::from(e.key) - 69.) / 12.);
        self.level = f64::from(e.velocity) / 127.;
    }

    fn sample(&mut self, frame: usize, envelope: f32) -> Stereo {
        let t = (frame - self.attack) as f64 / RATE;
        let phase = std::f64::consts::TAU * self.frequency * t;
        let strings = (phase.sin() + 0.45 * (phase * 1.001).sin()) * (-0.75 * t).exp();
        let partial = 0.35 * (phase * 2.003).sin() * (-3. * t).exp();
        let hammer = self.level * (1. - (-700. * t).exp());
        let dry = (hammer * (strings + partial)) as f32 * envelope;
        let [a, b, c, d] = self.lines.each_ref().map(|line| line[frame % line.len()]);
        // Normalized Hadamard mixing with a loop gain of 0.78.
        let mixed = [a + b + c + d, a - b + c - d, a + b - c - d, a - b - c + d];
        for (line, feedback) in self.lines.iter_mut().zip(mixed) {
            let index = frame % line.len();
            line[index] = dry + 0.39 * feedback;
        }
        [dry, 0.25 * mixed[0]]
    }
}

struct SimulatedInstrument {
    graph: Graph,
    slot: usize,
    audio_frame: usize,
    events: Vec<(usize, u8, i32)>,
    held: Option<i32>,
    release: usize,
    delay: [f32; ECHO],
    piano: Option<Piano>,
}

impl SimulatedInstrument {
    fn new() -> Self {
        use crate::audio::graph::NoteTarget;
        use crate::model::plugins::InstrumentPart;
        use std::collections::HashMap;

        let p = crate::format::parse(
            r#"velto 1
title "Release and feedback"
tempo 60
meter 4/4
bars 2
pattern p 2
  note 1:1 C4 3
  note 2:3 D4 1
end
track keys "Keys"
  clip a 1:1 p
  insert synth 0
end
track peer "Peer"
end
finish"#,
        )
        .unwrap();
        let mut graph = Graph::compile(
            &p,
            &Status {
                playing: true,
                ..Default::default()
            },
            RATE,
            0,
            0,
            p.frame_at(p.beats(), RATE),
            p.routing().unwrap(),
            vec![],
            None,
            false,
        )
        .unwrap();
        // Stand in for attachment of a shared instrument. The production
        // return gate can silence one part while its processor keeps running.
        let slot = graph.output_slot(0).unwrap();
        let owners = HashMap::from([("shared", slot)]);
        for (i, track) in p.tracks.iter().enumerate() {
            let strip = graph.output_slot(i).unwrap();
            let part = InstrumentPart {
                id: format!("part_{i}"),
                instance: "shared".into(),
                track: track.id.clone(),
                name: track.id.clone(),
                midi_channel: i as u8 + 1,
                output: i as u32 + 1,
                mixer_insert: None,
            };
            graph.nodes.channels[strip].note_target =
                NoteTarget::resolve(strip, Some(&part), &owners);
        }
        let mut midi = Midi::new();
        midi.attach(true, 0);
        let owner = &mut graph.nodes.channels[slot];
        owner.host_midi = Some(Box::new(midi));
        owner.buffered = true;
        Self {
            graph,
            slot,
            audio_frame: 0,
            events: vec![],
            held: None,
            release: 0,
            delay: [0.; ECHO],
            piano: None,
        }
    }

    fn piano() -> Self {
        Self {
            piano: Some(Piano::new()),
            ..Self::new()
        }
    }

    // Capture the dry signal on the left and the effect output on the
    // right. Only the graph's outgoing events can start or release a voice.
    fn render(&mut self, mut start: Option<u64>, frames: usize) -> Vec<Stereo> {
        let mut out = vec![[0.; 2]; frames];
        // Keep the three-second release boundary inside a fragment.
        for block in out.chunks_mut(127) {
            let n = block.len();
            self.graph.begin_block(n, RATE);
            self.graph.render(start, RATE, block, None);
            let midi = self.graph.nodes.channels[self.slot]
                .host_midi
                .as_mut()
                .unwrap();
            let mut events = midi.notes(true, n).unwrap().iter().peekable();
            for (offset, sample) in block.iter_mut().enumerate() {
                let at = self.audio_frame + offset;
                while let Some(e) = events.next_if(|e| usize::from(e.offset) == offset) {
                    self.events.push((at, e.kind, e.id));
                    match e.kind {
                        Event::ON => {
                            assert_eq!(self.held.replace(e.id), None, "stacked attack at {at}");
                            if let Some(piano) = &mut self.piano {
                                piano.strike(at, e);
                            }
                        }
                        Event::OFF => {
                            assert_eq!(self.held.take(), Some(e.id));
                            self.release = RELEASE;
                        }
                        _ => panic!("Unexpected expression at {at}"),
                    }
                }
                let envelope = if self.held.is_some() {
                    1.
                } else {
                    let level = self.release as f32 / (RELEASE + 1) as f32;
                    self.release = self.release.saturating_sub(1);
                    level
                };
                *sample = if let Some(piano) = &mut self.piano {
                    piano.sample(at, envelope)
                } else {
                    let tap = &mut self.delay[at % ECHO];
                    let wet = envelope + 0.5 * *tap;
                    *tap = if wet < 1e-6 { 0. } else { wet };
                    [envelope, *tap]
                };
            }
            assert!(events.next().is_none());
            midi.silence_parts(block, &mut []);
            self.audio_frame += n;
            start = start.map(|frame| frame + n as u64);
        }
        out
    }

    fn pause_after_one_second(&mut self) {
        self.render(Some(0), SECOND);
        assert_eq!(self.graph.pause(SECOND as u64), 2 * SECOND);
    }

    fn resume_until_next_attack(&mut self) {
        self.graph.resume();
        let at = self.audio_frame + 5 * SECOND;
        let out = self.render(Some(SECOND as u64), 5 * SECOND + 64);
        assert!(out[..5 * SECOND].iter().all(|s| *s == [0.; 2]));
        assert_eq!(out[5 * SECOND], [1.; 2]);
        assert_eq!(self.events.len(), 3);
        let (frame, kind, id) = self.events[2];
        assert_eq!((frame, kind), (at, Event::ON));
        assert_ne!(id, self.events[0].2);
    }
}

#[test]
fn hosted_three_second_note_keeps_real_release_and_feedback_across_pause_resume_and_stop() {
    let end = 5 * SECOND + SECOND / 2;
    let mut continuous = SimulatedInstrument::new();
    let reference = continuous.render(Some(0), end);
    let compare = |start: usize, actual: &[Stereo]| {
        assert_eq!(start + actual.len(), end);
        for (i, sample) in actual.iter().enumerate() {
            assert_eq!(sample, &reference[start + i], "audio frame {}", start + i);
        }
    };

    let mut paused = SimulatedInstrument::new();
    paused.pause_after_one_second();
    let tail = paused.render(None, end - SECOND);
    let id = paused.events[0].2;
    assert_eq!(
        paused.events,
        [(0, Event::ON, id), (3 * SECOND, Event::OFF, id)]
    );
    compare(SECOND, &tail);
    assert_eq!(tail[2 * SECOND - 1][0], 1.);
    assert!(tail[2 * SECOND][0] < 1.);
    assert!(tail[4 * SECOND - 1][0] > 0.);
    assert_eq!(tail[4 * SECOND][0], 0.);
    let echo = tail[4 * SECOND][1];
    assert!(echo > 0.);
    assert_eq!(tail[4 * SECOND + ECHO][1], echo * 0.5);
    assert_eq!(tail.last(), Some(&[0.; 2]));
    paused.resume_until_next_attack();

    let mut early = SimulatedInstrument::new();
    early.pause_after_one_second();
    early.render(None, SECOND / 2);
    early.graph.resume();
    let resumed = early.render(Some(SECOND as u64), 4 * SECOND);
    assert_eq!(early.events, continuous.events);
    compare(SECOND + SECOND / 2, &resumed);

    // Stop during sustain, release and feedback alone. Leave the simulated
    // processor untouched so only the production path can mute its return.
    for wait in [SECOND / 2, 2 * SECOND + SECOND / 2, 4 * SECOND] {
        let mut stopped = SimulatedInstrument::new();
        stopped.pause_after_one_second();
        stopped.render(None, wait);
        stopped.graph.stop_sounds(Some(0), SECOND as u64, RATE);
        let muted = stopped.render(None, 2 * ECHO);
        assert_eq!(stopped.release > 0, wait < 4 * SECOND);
        assert!(stopped.delay[0] > 0.);
        assert!(muted.iter().all(|s| *s == [0.; 2]));
        let off = (SECOND + wait).min(3 * SECOND);
        assert_eq!(stopped.events[1], (off, Event::OFF, stopped.events[0].2));
        stopped.resume_until_next_attack();
    }
}

#[test]
fn paused_piano_and_reverb_match_continuous_samples_when_resuming_during_release() {
    let resume = 3 * SECOND + SECOND / 2;
    let end = 5 * SECOND + SECOND / 2;
    let mut continuous = SimulatedInstrument::piano();
    let reference = continuous.render(Some(0), end);
    let mut paused = SimulatedInstrument::piano();
    let mut actual = paused.render(Some(0), SECOND);
    assert_eq!(paused.graph.pause(SECOND as u64), 2 * SECOND);
    actual.extend(paused.render(None, resume - SECOND));
    let id = paused.events[0].2;
    assert_eq!(
        paused.events,
        [(0, Event::ON, id), (3 * SECOND, Event::OFF, id)]
    );
    assert_eq!(paused.release, RELEASE - SECOND / 2);
    assert_eq!(
        paused.graph.nodes.clock.unwrap().at(0, 0),
        Some(SECOND as u64)
    );
    paused.graph.resume();
    actual.extend(paused.render(Some(SECOND as u64), end - resume));
    assert_eq!(
        paused.graph.nodes.clock.unwrap().at(0, 0),
        Some((3 * SECOND) as u64)
    );
    assert_eq!(paused.events.len(), 2, "resume must not attack again");
    assert_eq!(paused.events, continuous.events);
    assert_eq!(actual.len(), reference.len());
    for (frame, (out, expected)) in actual.iter().zip(&reference).enumerate() {
        assert_eq!(
            out, expected,
            "dry piano or reverb changed at audio frame {frame}"
        );
    }

    // Verify that this comparison covered a decaying strike, the release,
    // and a reverberant tail after the strings have fallen silent.
    let energy = |start: usize, channel: usize| {
        actual[start..start + SECOND / 4]
            .iter()
            .map(|s| s[channel].powi(2))
            .sum::<f32>()
    };
    assert!(energy(0, 0) > energy(2 * SECOND, 0));
    assert!(energy(2 * SECOND, 0) > energy(resume, 0));
    assert!(energy(resume, 0) > 0.);
    assert_eq!(energy(5 * SECOND, 0), 0.);
    assert!(energy(5 * SECOND, 1) > energy(5 * SECOND + SECOND / 4, 1));
    assert!(energy(5 * SECOND + SECOND / 4, 1) > 0.);
}
