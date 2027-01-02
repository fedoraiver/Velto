//! In-memory graph fragments only. No device, file, or external processor.
use super::super::{BLOCK, Graph, Status, Stereo, StripClock};

const RATE: f64 = 48_000.;
const SOURCE: &str = r#"velto 1
title "Sounding notes"
tempo 120
meter 4/4
bars 1
pattern p 1
  note 1:1 A4 0.125
  note 1:1.125 C5 0.125
end
track keys "Keys"
  sound square
  clip a 1:1 p
end
finish"#;

fn graph(source: &str) -> Graph {
    let p = crate::format::parse(source).unwrap();
    Graph::compile(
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
    .unwrap()
}

fn render(graph: &mut Graph, mut at: Option<u64>, frames: usize) -> Vec<Stereo> {
    let mut out = vec![[0.; 2]; frames];
    for block in out.chunks_mut(BLOCK) {
        graph.begin_block(block.len(), RATE);
        graph.render(at, RATE, block, None);
        if let Some(frame) = &mut at {
            *frame += block.len() as u64;
        }
    }
    out
}

#[test]
fn repeated_pause_spends_real_frames_once_and_resume_preserves_phase_and_attacks() {
    let source = SOURCE.replace("sound square", "sound sine");
    let reference = render(&mut graph(&source), Some(0), 3_256);
    let mut g = graph(&source);
    assert_eq!(render(&mut g, Some(0), 377), reference[..377]);
    assert_eq!(g.pause(377), 2_623);
    assert_eq!(render(&mut g, None, 299), reference[377..676]);
    assert_eq!(g.nodes.clock.unwrap().at(0, 0), Some(377));
    g.resume();
    assert_eq!(render(&mut g, Some(377), 317), reference[676..993]);
    assert_eq!(g.pause(694), 2_007);
    let tail = render(&mut g, None, 2_300);
    assert_eq!(tail[..2_007], reference[993..3_000]);
    assert_eq!(tail[2_007..], [[0.; 2]; 293]);
    assert_eq!(g.pause(694), 0);
    g.resume();
    let resumed = render(&mut g, Some(694), 2_562);
    assert_eq!(resumed[..2_306], [[0.; 2]; 2_306]);
    assert_eq!(resumed[2_306..], reference[3_000..]);
    g.rewind();
    assert_eq!(render(&mut g, Some(0), 377), reference[..377]);
}

#[test]
fn replacement_plan_skips_crossing_notes_before_priming_and_keeps_boundary_attacks() {
    let mut g = graph(SOURCE);
    g.skip_chase(2_900);
    let out = render(&mut g, Some(2_900), 228);
    assert_eq!(out[..100], [[0.; 2]; 100]);
    assert!(out[101..].iter().all(|s| s[0].abs() > 0.));
    let mut boundary = graph(SOURCE);
    boundary.skip_chase(3_000);
    assert_eq!(render(&mut boundary, Some(3_000), 128), out[100..]);
    let mut before_first_pass = graph(SOURCE);
    assert_eq!(before_first_pass.pause(2_900), 0);
    assert_eq!(render(&mut before_first_pass, None, 128), [[0.; 2]; 128]);
    before_first_pass.resume();
    assert_eq!(render(&mut before_first_pass, Some(2_900), 228), out);
}

#[test]
fn paused_curves_and_delayed_transport_hold_while_the_voice_keeps_sounding() {
    let mut clock = StripClock::new(500, 1_000, Some(400));
    clock.advance(600);
    let held = clock.paused();
    for delay in [0, 80, 320, 768] {
        assert_eq!(held.at(127, delay), clock.at(0, delay));
        assert_eq!(
            held.span(64, delay, 128),
            (clock.span(0, delay, 1).0, false, 128)
        );
    }
    let source = SOURCE
        .replace(
            "sound square",
            "sound square\n  point gain a1 0 -20 linear\n  point gain a2 0.125 0 hold",
        )
        .replace(
            "finish",
            "curve_source rise 1
curve_point rise left 0 0 linear
curve_point rise right 1 1 hold
curve_instance v rise 0 0.125 midi:keys:1:cc:11 g 20 120
finish",
        );
    let mut g = graph(&source);
    render(&mut g, Some(0), 530);
    g.pause(530);
    let held = render(&mut g, None, 830);
    let amplitude = held[0][0].abs();
    assert!(amplitude > 0.);
    assert!(held.iter().all(|frame| frame[0].abs() == amplitude));
    g.resume();
    let moving = render(&mut g, Some(530), 128);
    assert_eq!(moving[0][0].abs(), amplitude);
    assert!(moving[127][0].abs() > amplitude);
}

#[test]
fn stop_sounds_clears_only_selected_delays_then_global_stop_leaves_new_notes_playable() {
    let source = SOURCE
        .replace("sound square", "sound square\n  pan -1")
        .replace(
            "finish",
            "track other \"Other\"
  sound square
  pan 1
  insert slow 223
  clip b 1:1 p
end
finish",
        );
    let mut g = graph(&source);
    let reference = render(&mut graph(&source), Some(0), 3_600);
    assert_eq!(render(&mut g, Some(0), 1_000), reference[..1_000]);
    g.stop_sounds(Some(0), 1_000, RATE);
    let one = render(&mut g, Some(1_000), 311);
    assert!(one[0][0].abs() > one[50][0].abs());
    assert!(one[95..].iter().all(|s| s[0] == 0.));
    for (s, original) in one.iter().zip(&reference[1_000..]) {
        assert_eq!(s[1], original[1]);
    }
    g.stop_sounds(None, 1_311, RATE);
    let both = render(&mut g, Some(1_311), 2_289);
    assert!(both[0][1].abs() > both[50][1].abs());
    assert!(both[95..1_912].iter().all(|s| *s == [0.; 2]));
    assert_eq!(both[1_912..], reference[3_223..]);
    assert!(both[1_913].iter().all(|v| v.abs() > 0.));
}

#[test]
fn stop_sounds_during_pause_never_revives_the_held_occurrence() {
    let mut g = graph(SOURCE);
    render(&mut g, Some(0), 400);
    assert_eq!(g.pause(400), 2_600);
    render(&mut g, None, 300);
    g.stop_sounds(None, 400, RATE);
    let out = render(&mut g, None, 256);
    assert!(out[0][0].abs() > 0.);
    assert!(out[95..].iter().all(|s| *s == [0.; 2]));
    assert_eq!(g.pause(400), 0);
    g.resume();
    let resumed = render(&mut g, Some(400), 2_728);
    assert!(resumed[..2_600].iter().all(|s| *s == [0.; 2]));
    assert!(resumed[2_601][0].abs() > 0.);
}

#[test]
fn paused_live_midi_can_be_silenced_and_retriggered_while_the_arrangement_note_finishes() {
    use crate::audio::live;
    use crate::model::Sound;

    let source = SOURCE
        .replace("sound square", "sound square\n  pan -1")
        .replace("finish", "track live \"Live\"\n  pan 1\nend\nfinish");
    let mut g = graph(&source);
    let reference = render(&mut graph(&source), Some(0), 3_000);
    render(&mut g, Some(0), 400);
    assert_eq!(g.pause(400), 2_600);
    let (_, monitor) = triple_buffer::TripleBuffer::default().split();
    let (mut input, mut voices) = live::queue(RATE, monitor);
    let key = serde_json::from_value(serde_json::json!({
        "action":"note_on", "source":"keys", "window":"main", "trigger_id":"same",
        "target":"live", "note":64, "velocity":100, "channel":1
    }))
    .unwrap();
    let targets = [("live".into(), Sound::Square)];
    let mut at = 400;
    let mut block = |g: &mut Graph, voices: &mut live::Voices| {
        voices.begin_block(g, false, RATE);
        g.begin_block(BLOCK, RATE);
        let mut out = [[0.; 2]; BLOCK];
        g.render(None, RATE, &mut out, Some(voices));
        assert_eq!(g.nodes.clock.unwrap().at(0, 0), Some(400));
        for frame in &out {
            assert_eq!(frame[0], reference[at][0], "arrangement frame {at}");
            at += 1;
        }
        out.map(|pair| pair[1])
    };

    input.press(1, &key, &targets).unwrap();
    let first = block(&mut g, &mut voices);
    assert!(first[1..].iter().all(|sample| sample.abs() > 0.));
    input.silence(Some("live"));
    g.stop_sounds(Some(1), 400, RATE);
    let cut = block(&mut g, &mut voices);
    assert!(cut[0].abs() > cut[50].abs());
    assert!(cut[95..].iter().all(|sample| *sample == 0.));
    assert!(!voices.active());
    assert_eq!(block(&mut g, &mut voices), [0.; BLOCK]);

    input.press(1, &key, &targets).unwrap();
    assert_eq!(block(&mut g, &mut voices), first);
    assert_eq!(input.lift(1, &key), 1);
    for _ in 0..5 {
        block(&mut g, &mut voices);
    }
    assert!(!voices.active());
    assert_eq!(block(&mut g, &mut voices), [0.; BLOCK]);
    let tail = render(&mut g, None, 3_000 - at + 1);
    assert_eq!(tail[..3_000 - at], reference[at..]);
    assert_eq!(tail.last(), Some(&[0.; 2]));
    assert_eq!(g.pause(400), 0);
}
