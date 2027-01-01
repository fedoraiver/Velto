//! Synthetic control samples only. No device, media or worker is involved.
use super::*;
use crate::model::modulation::Modulation;

fn runtime() -> Runtime {
    let mut p = crate::format::parse(
        "velto 1\ntitle \"Test\"\ntempo 120\nmeter 4/4\nbars 1\ntrack kick \"Kick\"\nend\nfinish",
    )
    .unwrap();
    p.modulation = serde_json::from_str::<Modulation>(r#"{
        "nodes":[
          {"id":"osc","source":{"kind":"lfo","waveform":"square","rate_hz":2,"phase":0,"amplitude":0.5}},
          {"id":"env","source":{"kind":"envelope","track":"kick","tap":"pre","attack_ms":0,"release_ms":0,"sensitivity":1}}
        ],
        "connections":[
          {"id":"speed","source":"env","target":"modulator:osc:rate_hz","depth":4,"inverted":false,"bypass":false},
          {"id":"amp","source":"env","target":"modulator:osc:amplitude","depth":0.5,"inverted":true,"bypass":false}
        ]
    }"#).unwrap();
    Runtime::compile(&p, &p.routing().unwrap(), &[0], 48_000., 0).unwrap()
}

#[test]
fn modulation_fully_bypassed_strip_retains_native_automation() {
    let p = crate::format::parse(r#"velto 1
title "Bypass"
tempo 120
meter 4/4
bars 1
track keys "Keys"
  pan -0.75
  point pan a 0 0.25 linear
end
modulation {"nodes":[{"id":"osc","source":{"kind":"lfo","waveform":"sine","rate_hz":1,"phase":0,"amplitude":1}}],"connections":[{"id":"wire","source":"osc","target":"track:keys:pan","depth":1,"inverted":false,"bypass":true}]}
finish"#).unwrap();
    let plan = Runtime::compile(&p, &p.routing().unwrap(), &[0], 48_000., 0).unwrap();
    assert!(!plan.controls(0));
    let mut status = crate::model::Status {
        modulation: plan.readings,
        ..Default::default()
    };
    refresh(&p, &mut status, &plan.passive);
    assert_eq!(status.modulation[1], 0.25);
    assert_eq!(p.tracks[0].pan, -0.75);
}

#[test]
fn modulation_silent_detector_and_split_fragments_keep_control_state() {
    let mut plan = runtime();
    if let Generator::Envelope { channel, .. } = &mut plan.states[1].generator {
        *channel = None;
    }
    plan.finish(0, &mut [], 13, None);
    assert_eq!(plan.readings, [0.5, 0., 2., 0.5]);
    plan.finish(0, &mut [], 19, None);
    let Generator::Lfo { phase, .. } = &plan.states[0].generator else {
        panic!()
    };
    assert!((*phase - 32. * 2. / 48_000.).abs() < 1e-12);
}

#[test]
fn modulation_intermodulation_applies_depth_polarity_and_bypass_before_clamping() {
    let mut plan = runtime();
    plan.signals[1][0] = 0.5;
    let node = &mut plan.states[0];
    let value = node.advance(
        &[],
        &plan.signals,
        0,
        plan.seconds,
        Some(&mut plan.readings),
    );
    assert_eq!(value, 0.25);
    assert_eq!(&plan.readings[2..], &[4., 0.25]);
    node.inputs[1].0[0].amount = 0.;
    assert_eq!(node.advance(&[], &plan.signals, 0, plan.seconds, None), 0.5);
    node.inputs[0].0[0].amount = -10.;
    node.advance(
        &[],
        &plan.signals,
        0,
        plan.seconds,
        Some(&mut plan.readings),
    );
    assert_eq!(plan.readings[2], 0.01);
}

#[test]
fn modulation_square_polarity_matches_parallel_strips_after_1440_frames() {
    let p = crate::format::parse(r#"velto 1
title "Aligned controls"
tempo 120
meter 4/4
bars 1
track fast "Fast"
  gain -12
  clip c 1:1 wave
end
track slow "Slow"
  gain -12
  insert delay 1440
  clip c 1:1 wave
end
pattern wave 1
  note 1:1 A4 1 48
end
modulation {"nodes":[{"id":"osc","source":{"kind":"lfo","waveform":"square","rate_hz":20,"phase":0,"amplitude":1}}],"connections":[{"id":"a","source":"osc","target":"track:fast:gain","depth":6,"inverted":false,"bypass":false},{"id":"b","source":"osc","target":"track:slow:gain","depth":6,"inverted":false,"bypass":false}]}
finish"#).unwrap();
    let rate = 48000.;
    for offline in [false, true] {
        let mut graph = crate::audio::graph::Graph::compile(
            &p,
            &crate::model::Status {
                playing: true,
                ..Default::default()
            },
            rate,
            0,
            0,
            p.frame_at(p.beats(), rate),
            p.routing().unwrap(),
            vec![],
            None,
            offline,
        )
        .unwrap();
        let mut start = 0;
        for n in 0..120 {
            let frames = [17, 128, 91][n % 3];
            graph.render(Some(start), rate, &mut [[0.; 2]; BLOCK][..frames], None);
            let readings = graph.modulation();
            start += frames as u64;
            if start > 1440 {
                let expected = |at: u64| if at % 2400 < 1200 { -6. } else { -18. };
                assert_eq!(readings[1], expected(start - 1));
                assert_eq!(readings[2], expected(start - 1 - 1440));
            }
        }
    }
}
