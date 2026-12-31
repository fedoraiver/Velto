//! Project text and frame coordinates only. No source or device is opened.
use super::*;

const PROJECT: &str = r#"velto 1
title "Positions"
tempo 120
meter 4/4
bars 8
tempo_point slow 2:1 60
media take "missing.mock"
track t "Track"
  media_clip a 1:3 take 1 3
  media_clip b 3:1 take 1 2 reverse true stretch_ratio 2 warp middle:1:0.75
end
finish"#;

#[test]
fn transient_markers_round_trip_through_tempo_reverse_and_warp() {
    let project = crate::format::parse(PROJECT).unwrap();
    let mut native = project.media[0].clone();
    native.frames = Some(480_000);
    native.sample_rate = Some(48_000);
    for (uid, frame, seconds, beat) in [
        ("t:a", 48_000, 0., 2.),
        ("t:a", 72_000, 0.5, 3.),
        ("t:a", 144_000, 2., 5.),
        ("t:b", 144_000, 0., 8.),
        ("t:b", 108_000, 1., 9.),
        ("t:b", 88_000, 2., 10.),
    ] {
        let placement = Placement::find(&project, uid).unwrap();
        let attack = Attack {
            source_frame: frame,
            peak_dbfs: -6.,
        };
        let point = marker(&project, &placement, &native, attack).unwrap();
        assert_eq!(point.source_frame, frame);
        assert!(BeatRange::same_beat(point.local_seconds, seconds));
        assert!(BeatRange::same_beat(point.beat, beat));
        assert_eq!(point.slice_candidate, seconds > 0.);
        let local = placement.local(&project, point.beat).unwrap();
        let source = placement.region.source_at(local);
        assert_eq!((source * 48_000.).round() as u64, frame);
    }
}

#[test]
fn transient_marker_rejects_the_exclusive_end_and_frames_outside_a_cut() {
    let project = crate::format::parse(PROJECT).unwrap();
    let mut native = project.media[0].clone();
    native.frames = Some(480_000);
    native.sample_rate = Some(48_000);
    for (uid, frame) in [("t:a", 47_999), ("t:a", 192_000), ("t:b", 48_000)] {
        let placement = Placement::find(&project, uid).unwrap();
        let attack = Attack {
            source_frame: frame,
            peak_dbfs: -6.,
        };
        assert!(marker(&project, &placement, &native, attack).is_err());
    }
}

#[test]
fn transient_query_requires_the_media_generation_and_defaults_to_the_first_page() {
    let mut value = json!({
        "revision": 2, "clip_uid": "t:a", "threshold_dbfs": -24.
    });
    assert!(serde_json::from_value::<TransientQuery>(value.clone()).is_err());
    value["media_generation"] = json!(9);
    let query: TransientQuery = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(query.offset_frames, 0);
    assert_eq!(query.page_end(48_000, 96_000), Some(65_536));
    assert_eq!(query.page_end(1, 96_000), Some(1024));
    assert_eq!(query.page_end(0, 96_000), None);
    value["path"] = json!("absent.mock");
    assert!(serde_json::from_value::<TransientQuery>(value).is_err());
}
