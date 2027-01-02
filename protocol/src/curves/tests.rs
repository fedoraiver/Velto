use super::*;
use serde_json::json;

#[test]
fn mpe_axes_use_native_domains_and_the_default_or_explicit_channel() {
    let mut project: Project = serde_json::from_value(json!({
        "id":"p","id_persisted":true,"title":"Notes","tempo":120,"meter":[4,4],
        "bars":1,"sections":[],"tracks":[{"id":"keys","line":1,"name":"Keys",
            "color":[0,0,0],"sound":"sine","gain_db":0,"pan":0,"solo":false,"mute":false,"clips":[]}]
    })).unwrap();
    for channel in [None, Some(16)] {
        project.tracks[0].midi_channel = channel;
        for (axis, key, neutral, range) in [
            (NoteAxis::Bend, "pitch_bend", 0, (-8192., 8191.)),
            (NoteAxis::Pressure, "channel_pressure", 0, (0., 127.)),
            (NoteAxis::Slide, "cc:74", 64, (0., 127.)),
        ] {
            let address = axis.address(&project, &project.tracks[0]);
            assert_eq!(address, format!("midi:keys:{}:{key}", channel.unwrap_or(1)));
            let target = project.curve_target(&address).unwrap();
            assert!(target.supports_note_binding());
            let domain = target.domain();
            assert_eq!((domain.min, domain.max), range);
            assert_eq!(axis.neutral(), neutral);
            assert!(domain.contains(f64::from(neutral)));
        }
    }
}

#[test]
fn vst2_curve_keys_use_canonical_zero_based_decimal_indices() {
    use crate::plugins::PluginFormat;

    for index in [0, 1, 42, i32::MAX as u32 - 1] {
        let address = format!("plugin:rack:vst2_{index}");
        let target = Target::parse(&address).unwrap();
        assert!(matches!(target, Target::Plugin {
            instance: "rack", format: PluginFormat::Vst2, param_id, ..
        } if param_id == index));
        let domain = target.domain();
        assert_eq!(
            (domain.unit, domain.min, domain.max),
            ("normalized", 0., 1.)
        );
    }
    for id in ["", "01", "+1", "-1", "a", "1:2", "2147483647", "4294967295"] {
        assert!(Target::parse(&format!("plugin:rack:vst2_{id}")).is_none());
    }
    for prefix in ["vst3", "clap", "auv2", "auv3"] {
        assert!(Target::parse(&format!("plugin:rack:{prefix}_4294967294")).is_some());
        for id in ["+1", "01", "4294967295", "4294967296"] {
            assert!(Target::parse(&format!("plugin:rack:{prefix}_{id}")).is_none());
        }
    }
}

fn source() -> CurveSource {
    serde_json::from_value(json!({"id":"rise","length":8,
        "points":[{"id":"a","beat":0,"value":0.2,"curve":"bezier","handles":[[0,1],[2,0]]},
                  {"id":"b","beat":8,"value":1}]}))
    .unwrap()
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-10, "{a} vs {b}");
}

fn instance(chain: Vec<CurveEffect>) -> CurveInstance {
    CurveInstance {
        note_id: None,
        link: None,
        id: "i".into(),
        source: "rise".into(),
        target: "mock:t:wet".into(),
        start: 4.,
        length: 12.,
        transform: CurveTransform {
            id: "m".into(),
            from: 0.,
            to: 100.,
        },
        chain: chain
            .into_iter()
            .enumerate()
            .map(|(n, effect)| CurveStage {
                id: format!("stage{n}"),
                enabled: true,
                effect,
            })
            .collect(),
    }
}

#[test]
fn repeated_cubics_preserve_switches_seams_and_final_endpoint() {
    let mut shape = source();
    shape.points[0].step_value = Some(0.8);
    shape.points[1].incoming = Some(0.7);
    shape.points[1].id = "repeat1".into();
    let i = instance(vec![CurveEffect::Loop { cycles: 3 }, CurveEffect::Invert]);
    let compiled = i.effective_source(&shape).unwrap();
    assert_eq!(compiled.points.len(), 4);
    assert_eq!(compiled.points.last().unwrap().id, "repeat1");
    for step in 0..=600 {
        let x = step as f64 / 50.;
        let local = if step == 600 {
            8.
        } else {
            (step % 200) as f64 / 25.
        };
        for held in [false, true] {
            near(
                compiled.at(8. * x / 12., held).unwrap(),
                1. - shape.at(local, held).unwrap(),
            );
        }
        near(
            i.at(&shape, 4. + x).unwrap(),
            (1. - shape.at(local, false).unwrap()) * 100.,
        );
    }
    let mut short = shape.clone();
    short.points[1].beat = 5.;
    let repeated = i.effective_source(&short).unwrap();
    near(repeated.at(2.5, false).unwrap(), 0.);
    near(repeated.at(8., false).unwrap(), 0.);
}

#[test]
fn independent_grids_follow_instance_duration_and_smoothing_uses_original_neighbors() {
    use CurveEffect::*;
    let shape: CurveSource = serde_json::from_value(json!({"id":"rise","length":8,"points":[
        {"id":"a","beat":0,"value":0.1,"curve":"bezier","handles":[[0,0.25],[1.5,0.5]]},
        {"id":"b","beat":3,"value":0.8},{"id":"c","beat":5,"value":0.4},
        {"id":"d","beat":8,"value":1}
    ]}))
    .unwrap();
    let x = instance(vec![QuantizeTime { beats: 2. }]);
    let snapped = x.effective_source(&shape).unwrap();
    near(x.project_beat(&snapped, snapped.points[1].beat), 8.);
    near(snapped.points[0].handles.unwrap()[1][0], 4. / 3.);
    assert_eq!(snapped.points[1].value, 0.8);
    let y = instance(vec![Smooth { amount: 1. }, QuantizeValue { step: 0.25 }]);
    let result = y.effective_source(&shape).unwrap();
    assert_eq!(result.points[1].beat, 3.);
    assert_eq!(result.points[1].value, 0.25);
    assert_eq!(result.points[2].value, 1.);
    let mut tiny = x.clone();
    tiny.start = 100000.;
    tiny.length = 1e-10;
    tiny.chain[0].effect = Invert;
    assert!(tiny.effective_source(&shape).is_err());
}

#[test]
fn midi_sequence_counts_all_messages_and_rejects_ambiguous_order() {
    let mut shape = source();
    shape.points[0].midi = Some(MidiSequence {
        order: 5,
        before: vec![(1, 0.7), (3, 0.1)],
    });
    shape.validate().unwrap();
    assert_eq!(shape.event_count(), 4);
    assert_eq!(shape.at(0., false), Some(0.2));
    for invalid in [vec![(5, 0.1)], vec![(1, 0.1), (1, 0.5)], vec![(2, 1.1)]] {
        shape.points[0].midi.as_mut().unwrap().before = invalid;
        assert!(shape.validate().is_err());
    }
    shape.points[0].midi = Some(MidiSequence {
        order: MAX_POINTS as u32,
        before: (0..MAX_POINTS as u32).map(|n| (n, 0.2)).collect(),
    });
    assert!(shape.validate().is_err());
}

#[test]
fn bezier_inverts_time_and_keeps_both_sides_of_a_stroke() {
    let shape = source();
    shape.validate().unwrap();
    // At t=.5 the cubic's x is 1.75, not the midpoint of the beat range.
    near(shape.at(1.75, false).unwrap(), 0.525);
    let replacement = serde_json::from_value(json!([
        {"id":"c","beat":2,"value":1,"curve":"hold"},
        {"id":"d","beat":4,"value":0.1,"curve":"hold"}
    ]))
    .unwrap();
    let updated = shape
        .replace_range(BeatRange { start: 2., end: 5. }, replacement)
        .unwrap();
    assert_eq!(updated.at(2., false), Some(1.));
    assert_eq!(updated.at(4.9, false), Some(0.1));
    for i in 0..=800 {
        let beat = i as f64 / 100.;
        if !(2.0..5.0).contains(&beat) {
            for stepped in [false, true] {
                near(
                    shape.at(beat, stepped).unwrap(),
                    updated.at(beat, stepped).unwrap(),
                );
            }
        }
    }
    assert_eq!(updated.points.first().unwrap().id, "a");
    assert_eq!(updated.points.last().unwrap().id, "b");
    assert_eq!(updated.at(8.01, false), None);
}

#[test]
fn guard_ids_never_steal_points_and_right_endpoint_is_protected() {
    let mut shape = source();
    shape.points[0].curve = Interpolation::Linear;
    shape.points[0].handles = None;
    shape.points[1].beat = 6.;
    let point =
        |id, beat| serde_json::from_value(json!({"id":id,"beat":beat,"value":0.4})).unwrap();
    let range = BeatRange { start: 1., end: 6. };
    let next = shape.replace_range(range, vec![point("q", 1.)]).unwrap();
    near(next.at(0.5, false).unwrap(), shape.at(0.5, false).unwrap());
    assert_eq!(next.points.last().unwrap(), shape.points.last().unwrap());
    assert!(shape.replace_range(range, vec![point("b", 1.)]).is_err());
    assert!(
        shape
            .replace_range(range, vec![point("q", 1.), point("r", 6.)])
            .is_err()
    );
    assert!(shape.replace_range(range, vec![point("q", 2.)]).is_err());
    let next = shape
        .replace_range(
            BeatRange { start: 0., end: 8. },
            vec![point("q", 0.), point("r", 8.)],
        )
        .unwrap();
    assert_eq!(next.points.len(), 2);
    assert_eq!(next.at(8., false), Some(0.4));
}

#[test]
fn target_domains_and_native_projection_are_explicit() {
    for invalid in [
        "midi:t:0:cc:11",
        "midi:t:17:pitch_bend",
        "midi:t:01:cc:64",
        "midi:t:1:cc:128",
        "track:t:solo",
        "mock:t:../fx",
        "midi:t:1:channel_pressure:note",
    ] {
        assert!(Target::parse(invalid).is_none(), "{invalid}");
    }
    for cc in 0..=127 {
        let address = format!("midi:t:16:cc:{cc}");
        let target = Target::parse(&address).unwrap();
        assert!(target.supports_note_binding());
        let d = target.domain();
        assert_eq!(d.stepped, cc == 64);
        assert!(d.contains(127.) && !d.contains(128.) && !d.contains(1.5));
    }
    for (address, expected) in [
        ("track:t:velocity", true),
        ("midi:t:1:pitch_bend", true),
        ("midi:t:1:channel_pressure", true),
        ("mock:t:reverb", true),
        ("track:t:gain", false),
        ("clip:t:take:pitch_semitones", false),
    ] {
        let target = Target::parse(address).unwrap();
        assert_eq!(target.supports_note_binding(), expected, "{address}");
    }
    let mut instance = CurveInstance {
        note_id: None,
        link: None,
        chain: Vec::new(),
        id: "i".into(),
        source: "rise".into(),
        target: "midi:t:1:cc:64".into(),
        start: 3.,
        length: 4.,
        transform: CurveTransform {
            id: "m".into(),
            from: 0.,
            to: 127.,
        },
    };
    let shape = source();
    assert_eq!(instance.at(&shape, 2.99), None);
    assert_eq!(instance.at(&shape, 6.99), Some(25.));
    assert_eq!(instance.at(&shape, 7.), Some(127.));
    assert_eq!(
        instance.native_points(&shape).collect::<Vec<_>>(),
        vec![("a", 3., 25.), ("b", 7., 127.)]
    );
    near(
        instance.local_beat(&shape, instance.project_beat(&shape, 2.5)),
        2.5,
    );
    instance.transform.from = 30.;
    instance.transform.to = 10.;
    assert_eq!(instance.transform.normalized(15.), Some(0.75));
    assert_eq!(instance.transform.normalized(31.), None);
    instance.start = 100_000.;
    instance.length = 0.1;
    assert_eq!(instance.local_beat(&shape, 100_000.1), shape.length);
}

#[test]
fn malformed_knots_and_handles_are_rejected() {
    let mut s = source();
    s.points[0].handles = Some([[5., 1.], [4., 0.]]);
    assert!(s.validate().is_err());
    s.points[0].handles = None;
    assert!(s.validate().is_err());
    s.points[0].curve = Interpolation::Hold;
    s.points[1].beat = f64::EPSILON;
    assert!(s.validate().is_err());
    s.points[1].beat = 2.;
    s.points[1].value = f64::NAN;
    assert!(s.validate().is_err());
    s.points[1].value = 0.;
    s.points[1].id = "a".into();
    assert!(s.validate().is_err());
}

#[test]
fn prepared_lanes_apply_each_stage_once_and_isolate_note_overrides() {
    let address = "midi:t:1:cc:11";
    let mut s = source();
    s.points[0].midi = Some(MidiSequence {
        order: 2,
        before: vec![(1, 0.1)],
    });
    let mut main = instance(vec![CurveEffect::Invert]);
    main.target = address.into();
    let mut bound = main.clone();
    bound.id = "local".into();
    bound.transform.id = "local_map".into();
    bound.chain.clear();
    bound.note_id = Some("note1".into());
    let curves = Curves {
        sources: vec![s],
        instances: vec![bound, main],
        ..Default::default()
    };
    let lanes = curves.prepare_lanes().unwrap();
    let lane = &lanes[address];
    assert_eq!(lane.global().count(), 1);
    let mut bindings = lane.bindings();
    let (id, placement, effective) = bindings.next().unwrap();
    assert_eq!((id, placement.id.as_str()), ("note1", "local"));
    assert_eq!(placement.at_effective(effective, 4.), Some(20.));
    assert!(bindings.next().is_none());
    assert_eq!(lane.at(4.), Some(80.));
    assert_eq!(lane.at_for_note(4., "note1"), Some(20.));
    assert_eq!(lane.at_for_note(4., "note2"), Some(80.));
    for beat in [3., 4., 4.5, 12., 16., 17.] {
        assert_eq!(lane.at(beat), curves.at(address, beat));
        for id in ["note1", "note2"] {
            assert_eq!(
                lane.at_for_note(beat, id),
                curves.at_for_note(address, beat, Some(id))
            );
        }
    }
    let (_, shape) = lane.global().next().unwrap();
    near(shape.points[0].midi.as_ref().unwrap().before[0].1, 0.9);
    near(
        curves.sources[0].points[0].midi.as_ref().unwrap().before[0].1,
        0.1,
    );
}
