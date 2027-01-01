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

#[test]
fn transient_static_direction_flags_only_the_targeted_reverse_lane() {
    let project = crate::format::parse(PROJECT).unwrap();
    assert!(!has_reverse_automation(&project, "t:b"));
    let text = PROJECT.replace(
        "finish",
        "curve_source shape 1\ncurve_point shape p 0 1 hold\n\
        curve_instance direction shape 2 1 clip:t:a:reverse scale 0 1\nfinish",
    );
    let project = crate::format::parse(&text).unwrap();
    assert!(has_reverse_automation(&project, "t:a"));
    assert!(!has_reverse_automation(&project, "t:b"));
    let gain = crate::format::parse(&text.replace(":reverse", ":gain_db")).unwrap();
    assert!(!has_reverse_automation(&gain, "t:a"));
}

#[test]
fn transient_command_rejects_stale_guards_before_unprepared_source_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::empty(
        dir.path().join("absent.velto"),
        crate::settings::SettingsStore::passive(dir.path().join("unused.json")),
        crate::reload::Watcher::passive(),
    );
    session.doc.project = Some(crate::format::parse(PROJECT).unwrap());
    session.doc.source = PROJECT.into();
    let revision = session.doc.revision;
    let request = |revision: u64, generation: u64| {
        serde_json::from_value(json!({"op":"read_media_transients", "revision":revision,
            "media_generation":generation, "clip_uid":"t:a", "threshold_dbfs":-24,
            "offset_frames":65536}))
        .unwrap()
    };
    for cmd in [request(revision - 1, 0), request(revision, 1)] {
        assert_eq!(session.execute(cmd).unwrap_err().0, "conflict");
    }
    let error = session.execute(request(revision, 0)).unwrap_err();
    assert_eq!(error.0, "invalid");
    assert!(error.1.contains("Prepare the media source"));
    assert_eq!(session.media.generation(), 0);
    assert_eq!(session.doc.revision, revision);
    assert_eq!(session.doc.source, PROJECT);
    assert!(session.undo.is_empty() && session.redo.is_empty());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
