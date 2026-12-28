use super::*;
use serde_json::json;

fn source() -> CurveSource {
    serde_json::from_value(json!({"id":"rise","length":8,
        "points":[{"id":"a","beat":0,"value":0.2,"curve":"bezier","handles":[[0,1],[2,0]]},
                  {"id":"b","beat":8,"value":1}]}))
    .unwrap()
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-10, "{a} vs {b}");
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
        let d = Target::parse(&address).unwrap().domain();
        assert_eq!(d.stepped, cc == 64);
        assert!(d.contains(127.) && !d.contains(128.) && !d.contains(1.5));
    }
    let mut instance = CurveInstance {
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
