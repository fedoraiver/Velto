//! No playback, mixer, audio samples, device, timer or file writer.
use super::*;
use crate::audio::wav;

mod notes;

const RATE: f64 = 48_000.;
const SOURCE: &str = r#"velto 1 id control_test
title "Events"
tempo 120
meter 4/4
bars 4
pattern p 1
  note 1:1 C4 1 40 id one
  note 1:1 E4 2 75 id two
  note 1:3 G4 1 88 id three
end
track keys "Keys"
  gain -8
  point gain old 0.5 -6 linear
  point gain high 4 0 hold
  point pan pan1 1 -1 hold
  point pan pan2 3 0.25 hold
  clip a 1:1 p repeat 2
  insert fx 11
  output bus
end
track bus "Bus"
  insert after 7
  point gain group 1 -2 hold
end
curve_source rise 2
curve_point rise lo 0 0 linear
curve_point rise hi 2 1 hold
curve_source pedal 3
curve_point pedal on 0 1 linear
curve_point pedal up 2.5 0 hold
curve_instance gain rise 1 2 track:keys:gain g -24 -12
curve_instance pan rise 3 2 track:keys:pan p 1 -1
curve_instance velocity rise 0 2 track:keys:velocity v 50 112
curve_instance wheel rise 0 2 midi:keys:1:cc:1 w 0 120
curve_instance expression rise 0 2 midi:keys:1:cc:11 e 120 40
curve_instance other rise 0 2 midi:keys:16:cc:11 m 50 70
curve_instance arbitrary rise 0 2 midi:keys:16:cc:74 a 10 90
curve_instance pressure rise 0 2 midi:keys:1:channel_pressure press 10 90
curve_instance bend rise 0 2 midi:keys:1:pitch_bend b -8192 8190
curve_instance sustain pedal 0 3 midi:keys:1:cc:64 s 0 127
curve_instance mode rise 0 2 midi:keys:1:cc:123 panic 0 127
curve_instance mock rise 0 2 mock:keys:wet wet 0 100
finish"#;

fn project(extra: &str) -> Project {
    crate::format::parse(&SOURCE.replace("finish", &format!("{extra}\nfinish"))).unwrap()
}

fn keys(p: &Project) -> Controls<'_> {
    let i = p.tracks.iter().position(|t| t.id == "keys").unwrap();
    Compiler::new(p, RATE)
        .unwrap()
        .track(i, &p.routing().unwrap())
        .unwrap()
}

fn frame(p: &Project, beat: f64) -> u64 {
    p.frame_at(beat, RATE)
}

#[test]
fn mixer_chases_native_values_across_meter_tempo_and_shared_boundaries() {
    let p = project(
        "meter_point six 2 6/8\ntempo_point fast 2:3 199 linear\n\
        curve_source arc 2\ncurve_point arc left 0 0 bezier 0.1 1 1.8 0\ncurve_point arc right 2 1 hold\n\
        curve_instance high arc 3 5 track:keys:gain tail 0 -40",
    );
    let controls = keys(&p);
    let t = &p.tracks[0];
    assert_eq!(controls.fader.at(None), [-8., 0.]);
    for beat in [
        0., 0.5, 0.75, 1., 2., 3., 3.5, 4., 5., 5.5, 6., 7.9, 8., 8.1,
    ] {
        let at = frame(&p, beat);
        let actual = controls.fader.at(Some(at));
        for (i, parameter) in [Parameter::Gain, Parameter::Pan].iter().enumerate() {
            let expected = parameter.at_project(&p, t, beat).as_f64().unwrap();
            assert!(
                (f64::from(actual[i]) - expected).abs() < 0.004,
                "{beat} {actual:?} {expected}"
            );
        }
    }
    assert_eq!(controls.fader.at(Some(frame(&p, 5.) + 1))[1], 0.25);
    assert_eq!(controls.fader.at(Some(frame(&p, 8.) + 1))[0], 0.);
}

#[test]
fn onset_velocity_and_sustain_are_scoped_to_occurrences_and_channel() {
    let p = project("curve_instance pedal2 pedal 1 6 midi:keys:2:cc:64 hold2 0 127");
    let mut c = keys(&p);
    let clip = &p.tracks[0].clips[0];
    let onsets: Vec<_> = clip
        .notes
        .iter()
        .map(|n| c.take_onset(&p, RATE, clip, n))
        .collect();
    assert_ne!(onsets[0].id, onsets[1].id);
    assert_ne!(onsets[0].id, onsets[3].id);
    assert_eq!(clip.notes[0].source_id, clip.notes[3].source_id);
    assert_eq!(
        onsets.iter().map(|n| n.velocity).collect::<Vec<_>>(),
        [50, 50, 112, 40, 75, 88]
    );
    assert_eq!(onsets[0].end, frame(&p, 2.5));
    assert_eq!(onsets[1].end, frame(&p, 2.5));
    assert_eq!(onsets[2].end, frame(&p, 3.));
    assert_eq!(c.midi.release(2, frame(&p, 2.)), frame(&p, 6.));
    assert_eq!(c.midi.release(3, frame(&p, 2.)), frame(&p, 2.));
    assert_eq!(clip.notes[0].velocity, 40);
}

#[test]
fn typed_sink_chases_channels_and_clears_on_stop_without_channel_modes() {
    let p = project("");
    let plan = keys(&p);
    let mut events = Vec::new();
    plan.midi
        .dispatch(Some(frame(&p, 1.)), 32, |ch, ctl, span, event| {
            assert_eq!(span, 0..32);
            events.push((ch, ctl, event.value));
        });
    use Control::*;
    assert_eq!(
        events,
        [
            (1, Cc(1), Some(60)),
            (1, Cc(11), Some(80)),
            (1, Cc(64), Some(127)),
            (1, Bend, Some(-1)),
            (1, Pressure, Some(50)),
            (16, Cc(11), Some(60)),
            (16, Cc(74), Some(50)),
        ]
    );
    plan.midi.dispatch(None, 12, |_, _, span, event| {
        assert_eq!(span, 0..12);
        assert_eq!(event.value, None);
    });
    let mut input = plan.midi.receiver();
    input.prepare(&plan.midi, Some(frame(&p, 1.)), 12);
    assert_eq!(input.block(1).unwrap()[0].expression, Some(80));
    assert_eq!(input.block(16).unwrap()[0].expression, Some(60));
    input.prepare(&plan.midi, None, 12);
    assert_eq!(input.block(1).unwrap()[0].expression, None);
    assert_eq!(input.block(16).unwrap()[0].expression, None);
}

#[test]
fn mock_cc_sink_follows_linked_chain_seams_without_broadcasting_note_overrides() {
    let base = project("");
    let id = &base.tracks[0].clips[0].notes[3].id;
    let p = project(&format!(
        "meter_point six 2 6/8\ntempo_point slow 2:3 60 step\n\
         curve_source local 2\ncurve_point local a 0 0.25 linear\ncurve_point local b 1 0.75 hold\n\
         curve_instance linked local 4 4 midi:keys:1:cc:11 map 20 100 link value wheel stage cycles on loop 2 stage flip on invert\n\
         curve_instance touch rise note {id} midi:keys:1:cc:11 touch_map 10 90"
    ));
    let address = "midi:keys:1:cc:11";
    assert_eq!(p.curves.at_for_note(address, 4., Some(id)), Some(10.));

    // Only build the CC11 event list. No mixer, receiver, voices or graph.
    let mut compiler = Compiler::new(&p, RATE).unwrap();
    let mut lanes = compiler.tracks.remove("keys").unwrap().midi;
    assert!(!lanes.contains_key(&(1, Control::Cc(123))));
    lanes.retain(|key, _| *key == (1, Control::Cc(11)));
    let (events, bindings) = Midi::compile(&mut compiler, lanes, 1).unwrap();
    assert!(bindings.contains_key(id.as_str()));
    let mut received = Vec::new();
    for (beat, offset) in [(4., 0), (5., 0), (6., 0), (7., 0), (8., 0), (8., 1)] {
        let at = frame(&p, beat) + offset;
        events.dispatch(Some(at), 1, |channel, control, span, change| {
            assert_eq!((channel, control, span), (1, Control::Cc(11), 0..1));
            received.push((at, change.value));
        });
    }
    assert_eq!(
        received,
        [
            (96_000, Some(100)),
            (108_000, Some(20)),
            (120_000, Some(100)),
            (144_000, Some(20)),
            (168_000, Some(20)),
            (168_001, None),
        ]
    );
}

#[test]
fn touching_instances_win_and_controller_resets_one_frame_after_end() {
    let p = project("curve_instance next rise 2 2 midi:keys:1:cc:11 x 20 30");
    let plan = keys(&p);
    let mut changes = Vec::new();
    for beat in [2., 4.] {
        plan.midi
            .dispatch(Some(frame(&p, beat) - 1), 3, |ch, ctl, span, event| {
                if ch == 1 && ctl == Control::Cc(11) {
                    changes.push((span, event.value));
                }
            });
    }
    assert_eq!(
        changes,
        [
            (0..1, Some(40)),
            (1..3, Some(20)),
            (0..2, Some(30)),
            (2..3, None)
        ]
    );
}

#[test]
fn exact_switch_frames_survive_meter_changes_and_non_grid_range_starts() {
    let p = project(
        "meter_point six 2 6/8\ntempo_point fast 2:5 193 linear\n\
        curve_instance foot pedal 3.123 4.5 midi:keys:3:cc:64 pedal3 0 127",
    );
    let route = p.routing().unwrap();
    for rate in [44100., 48000., 96000.] {
        let plan = Compiler::new(&p, rate).unwrap().track(0, &route).unwrap();
        let first = p.frame_at(3.123, rate);
        let up = p.frame_at(3.123 + 2.5 * 1.5, rate);
        assert_eq!(plan.midi.release(3, first - 1), first - 1);
        assert_eq!(plan.midi.release(3, first), up);
        assert_eq!(plan.midi.release(3, up), up);
        let mut events = Vec::new();
        plan.midi
            .dispatch(Some(up - 7), 11, |ch, ctl, span, event| {
                if ch == 3 && ctl == Control::Cc(64) {
                    events.push((span, event.value));
                }
            });
        assert_eq!(events, [(0..7, Some(127)), (7..11, Some(0))]);
    }
}

#[test]
fn controller_grid_and_bend_origin_do_not_depend_on_block_size_or_seek_history() {
    let p = project("meter_point six 2 6/8\ntempo_point fast 2:3 199 linear");
    let c = keys(&p);
    let mut input = c.midi.receiver();
    let mut integrated = 0.;
    let mut cursor = 0;
    let end = frame(&p, 2.5);
    while cursor < end {
        let count = (end - cursor).min(117) as usize;
        input.prepare(&c.midi, Some(cursor), count);
        for (i, event) in input.block(1).unwrap()[..count].iter().enumerate() {
            let at = cursor + i as u64;
            assert!((event.pitch_time(at) - integrated).abs() < 0.000001);
            integrated += event.pitch_ratio();
            if at % 192 == 0 && at < frame(&p, 2.) {
                assert_eq!(
                    event.expression,
                    p.curves
                        .at("midi:keys:1:cc:11", p.beat_at_frame(at, RATE))
                        .map(|v| v as u8)
                );
            }
        }
        cursor += count as u64;
    }
    for at in [end, 300, 0, 300, end] {
        input.prepare(&c.midi, Some(at), 1);
        let state = input.block(1).unwrap()[0];
        assert_eq!(state.pitch_time(at), c.midi.pitch_time(1, at));
        if at == end {
            assert!((state.pitch_time(at) - integrated).abs() < 0.000001);
        }
    }
}

#[test]
fn live_override_masks_only_supplied_controls_and_restores_the_current_value() {
    let p = project("");
    let plan = keys(&p);
    let mut input = plan.midi.receiver();
    let mut held = Overrides::default();
    held.set_bend(0);
    held.modulation = Some(0);
    held.expression = Some(127);
    for (beat, expr) in [(0., 120), (1., 80)] {
        input.prepare(&plan.midi, Some(frame(&p, beat)), 1);
        let written = input.block(1).unwrap()[0];
        let override_value = written.overlay(held);
        assert_eq!(override_value.pitch_ratio(), 1.);
        assert_eq!(override_value.modulation, 0);
        assert_eq!(override_value.expression, Some(127));
        assert_eq!(override_value.pressure, written.pressure);
        let restored = written.overlay(Overrides::default());
        assert_eq!(restored.expression, Some(expr));
        assert_eq!(restored.pitch_ratio(), written.pitch_ratio());
        assert_ne!(written.pitch_ratio(), 1.);
    }
}

#[test]
fn strip_clock_tracks_priming_repeated_short_loops_and_final_drain() {
    let p = project("");
    let route = p.routing().unwrap();
    assert_eq!(route.latency_frames, 18);
    let first = frame(&p, 1.);
    let mut clock = StripClock::new(first, first + 3, Some(first));
    assert_eq!(clock.at(0, 0), Some(first));
    assert_eq!(clock.at(0, 11), None);
    clock.advance(route.latency_frames);
    for offset in 0..9 {
        assert_eq!(
            clock.at(offset, route.timing[1].output_latency),
            Some(first + offset as u64 % 3)
        );
        assert_eq!(
            clock.at(offset, route.timing[0].output_latency),
            Some(first + (7 + offset) as u64 % 3)
        );
    }
    let mut tail = StripClock::new(first, first + 4, None);
    tail.advance(18);
    assert_eq!(tail.at(0, 0), None);
    assert_eq!(tail.at(3, 18), Some(first + 3));
    assert_eq!(tail.at(4, 18), None);
}

#[test]
fn stems_reorder_and_plan_replacement_resolve_by_track_id() {
    let mut p = project("");
    let original = keys(&p);
    let seek = frame(&p, 1.5);
    let original_value = original.fader.at(Some(seek));
    drop(original);
    p.tracks.reverse();
    let mut isolated = p.clone();
    let route = wav::isolate(&mut isolated, "keys", false).unwrap();
    assert!(!route.required[0]);
    assert_eq!(route.latency_frames, 11);
    let strip = Compiler::new(&isolated, RATE)
        .unwrap()
        .track(1, &route)
        .unwrap();
    assert_eq!(strip.fader.at(Some(seek)), original_value);
    let route = wav::isolate(&mut p, "keys", true).unwrap();
    assert!(route.required[0] && !route.sources[0]);
    let bus = Compiler::new(&p, RATE).unwrap().track(0, &route).unwrap();
    assert_eq!(bus.fader.at(Some(seek))[0], -2.);
    p.curves.instances.retain(|i| i.id != "gain");
    assert_ne!(keys(&p).fader.at(Some(seek)), original_value);
}

#[test]
fn dense_expansion_fails_before_a_plan_can_be_published() {
    let p = project("");
    let mut compiler = Compiler::new(&p, RATE).unwrap();
    compiler.remaining = 1;
    assert_eq!(
        compiler.track(0, &p.routing().unwrap()).err().unwrap(),
        TOO_DENSE
    );
}
