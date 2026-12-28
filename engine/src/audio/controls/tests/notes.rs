//! Inspect only prepared control metadata and typed events.
use super::*;

fn bound(extra: &str) -> Project {
    let base = project("");
    let notes = &base.tracks[0].clips[0].notes;
    project(
        &extra
            .replace("$first", &notes[0].id)
            .replace("$second", &notes[1].id)
            .replace("$repeat", &notes[3].id),
    )
}

#[test]
fn bindings_follow_one_occurrence_without_changing_channel_events() {
    let p = bound(
        "curve_source flat 2
         curve_point flat left 0 0 linear
         curve_point flat right 2 0 hold
         curve_instance local flat note $first midi:keys:1:cc:11 lm 20 100 link value wheel stage rev on invert
         curve_instance depth rise note $first midi:keys:1:cc:1 dm 0 100
         curve_instance volume rise note $first midi:keys:1:cc:7 vm 40 120
         curve_instance touch rise note $first midi:keys:1:channel_pressure tm 70 110
         curve_instance extra rise note $first midi:keys:1:cc:74 xm 1 101
         curve_instance skip rise note $first midi:keys:1:cc:120 sm 0 127
         curve_instance wrong rise note $first midi:keys:16:cc:7 wm 1 9",
    );
    let clip = &p.tracks[0].clips[0];
    let mut plan = keys(&p);
    let take = |plan: &mut Controls, n: usize| plan.take_onset(&p, RATE, clip, &clip.notes[n]);
    assert!(take(&mut plan, 1).expression.is_none());
    assert!(take(&mut plan, 3).expression.is_none());
    let note = take(&mut plan, 0);
    let binding = note.expression.unwrap();
    let at = frame(&p, 0.5);
    let mut events = Vec::new();
    binding.dispatch(at, 3, |ctl, span, event| {
        assert_eq!(span, 0..3);
        events.push((ctl, event.value.unwrap()));
    });
    use Control::*;
    assert_eq!(
        events,
        [
            (Cc(1), 50),
            (Cc(7), 80),
            (Cc(11), 60),
            (Cc(74), 51),
            (Pressure, 90)
        ]
    );
    let channel_events = |midi: &Midi| {
        let mut events = Vec::new();
        midi.dispatch(Some(at), 3, |ch, ctl, span, e| {
            events.push((ch, ctl, span, e.value));
        });
        events
    };
    assert_eq!(
        channel_events(&plan.midi),
        channel_events(&keys(&project("")).midi)
    );
    let mut receiver = plan.midi.receiver();
    receiver.prepare(&plan.midi, Some(at), 3);
    let shared = &receiver.block(1).unwrap()[..3];
    let mut private = [Expression::default(); 3];
    binding.prepare(at, Some(shared), &mut private);
    for x in private {
        assert_eq!(
            (x.modulation, x.volume, x.expression, x.pressure),
            (50, Some(80), Some(60), 90)
        );
        assert_eq!(x.pitch_ratio(), shared[0].pitch_ratio());
    }
    let live = shared[0].overlay(Overrides::default());
    assert_eq!(
        (live.modulation, live.volume, live.expression, live.pressure),
        (30, None, Some(100), 30)
    );
}

#[test]
fn private_controls_work_without_a_channel_lane_and_reset_between_voices() {
    let mut p = bound(
        "curve_instance first rise note $first midi:keys:6:cc:7 a1 40 80
         curve_instance second rise note $second midi:keys:6:channel_pressure a2 30 90
         curve_instance wrong rise note $second midi:keys:1:cc:7 a3 0 127",
    );
    p.tracks[0].midi_channel = Some(6);
    let clip = &p.tracks[0].clips[0];
    let mut plan = keys(&p);
    assert!(plan.midi.receiver().block(6).is_none());
    let mut scratch = [Expression::default(); 2];
    for (n, volume, pressure) in [(0, Some(40), 0), (1, None, 30)] {
        let note = plan.take_onset(&p, RATE, clip, &clip.notes[n]);
        note.expression
            .unwrap()
            .prepare(note.start, None, &mut scratch);
        for x in scratch {
            assert_eq!((x.volume, x.pressure), (volume, pressure));
        }
    }
}

#[test]
fn bound_pedal_owns_only_the_release_frame_before_channel_sustain_resumes() {
    let p = bound(
        "curve_instance up rise note $first midi:keys:1:cc:64 up1 127 0
         curve_instance down rise note $second midi:keys:1:cc:64 down1 0 127
         curve_instance lone rise note $repeat midi:keys:1:cc:64 down2 0 64",
    );
    let mut plan = keys(&p);
    let clip = &p.tracks[0].clips[0];
    for (index, end) in [
        (0, frame(&p, 1.)),
        (1, frame(&p, 2.5)),
        (3, frame(&p, 5.) + 1),
    ] {
        let note = plan.take_onset(&p, RATE, clip, &clip.notes[index]);
        assert_eq!(note.end, end);
    }
    assert_eq!(plan.midi.release(1, frame(&p, 1.)), frame(&p, 2.5));
}

#[test]
fn bend_and_pressure_chase_seeks_and_loops_across_a_sustained_tail() {
    let p = bound(
        "tempo_point fast 2:1 193 linear
         curve_instance tail pedal 4 3 midi:keys:1:cc:64 sp 0 127
         curve_instance global rise 3 4 midi:keys:1:pitch_bend gb -7000 7000
         curve_instance local rise note $repeat midi:keys:1:pitch_bend lb 8191 -8192
         curve_instance touch rise note $repeat midi:keys:1:channel_pressure tp 10 90",
    );
    let clip = &p.tracks[0].clips[0];
    let mut plan = keys(&p);
    let note = plan.take_onset(&p, RATE, clip, &clip.notes[3]);
    let binding = note.expression.unwrap();
    let end = frame(&p, 5.);
    assert!(note.end > end + 1);
    let mut receiver = plan.midi.receiver();
    let mut scratch = [Expression::default(); 117];
    let mut cursor = note.start;
    let mut elapsed = 0.;
    let mut checkpoints = Vec::new();
    while cursor < note.end {
        let count = (note.end - cursor).min(117) as usize;
        receiver.prepare(&plan.midi, Some(cursor), count);
        let channel = &receiver.block(1).unwrap()[..count];
        binding.prepare(cursor, Some(channel), &mut scratch[..count]);
        for (i, event) in scratch[..count].iter().enumerate() {
            let at = cursor + i as u64;
            assert!((event.pitch_time(at) - note.pitch_origin - elapsed).abs() < 1e-6);
            if at == note.start {
                assert!(event.pitch_ratio() > 1.);
                assert_eq!(event.pressure, 10);
            } else if at == end {
                assert!(event.pitch_ratio() < 1.);
                assert_eq!(event.pressure, 90);
            } else if at > end {
                assert_eq!(event.pitch_ratio(), channel[i].pitch_ratio());
                assert_eq!(event.pressure, 0);
            }
            if [
                note.start,
                note.start + 235,
                end - 1,
                end,
                end + 1,
                note.end - 1,
            ]
            .contains(&at)
            {
                checkpoints.push((at, event.pitch_time(at), event.pressure));
            }
            elapsed += event.pitch_ratio();
        }
        cursor += count as u64;
    }
    for &(at, pitch, pressure) in checkpoints.iter().rev().chain(&checkpoints) {
        receiver.prepare(&plan.midi, Some(at), 1);
        binding.prepare(
            at,
            Some(&receiver.block(1).unwrap()[..1]),
            &mut scratch[..1],
        );
        assert_eq!(
            (scratch[0].pitch_time(at), scratch[0].pressure),
            (pitch, pressure)
        );
    }
}

#[test]
fn private_timelines_share_the_control_point_budget() {
    let mut p = bound("curve_instance local rise note $first midi:keys:1:cc:7 lm 100 10");
    p.curves.instances.retain(|i| i.id == "local");
    p.tracks[0].automation.clear();
    let mut compiler = Compiler::new(&p, RATE).unwrap();
    compiler.remaining = 4;
    assert_eq!(
        compiler.track(0, &p.routing().unwrap()).err().unwrap(),
        TOO_DENSE
    );
}
