//! Synthetic coefficients and in-memory graph buffers. No files or devices.
use super::*;
use crate::{
    audio::graph::{BLOCK, Graph},
    format,
    model::Status,
};

const RATE: f64 = 48_000.;
const SOURCE: &str = r#"velto 1
title "VCA"
tempo 120
meter 4/4
bars 4
vca drums "Drums" -6 active live
  member left
  member right
end
track right "Right"
  gain -8
end
track dry "Dry"
  gain 0
end
track left "Left"
  gain -4
end
finish"#;

#[test]
fn vca_balance_ceiling_pause_and_mute_follow_ids_after_reorder() {
    let mut p = format::parse(SOURCE).unwrap();
    p.tracks.swap(0, 1);
    p.vcas[0].gain_db = 12.;
    let plan = Plan::compile(&p, RATE).unwrap();
    assert_eq!(plan.for_track(0).apply([1., 0.], None), [1., 0.]);
    let right = plan.for_track(1).apply([linear(8.), 0.], None);
    let left = plan.for_track(2).apply([linear(12.), 0.], Some(7));
    assert!((left[0] - linear(24.)).abs() < 0.00001);
    assert!((left[0] / right[0] - linear(4.)).abs() < 0.00001);
    assert_eq!(left[1], 0.);
    p.vcas[0].gain_db = crate::model::vca::MIN_DB;
    let gain = Plan::compile(&p, RATE).unwrap().for_track(1);
    assert!(gain.apply([1.; 2], None)[0] > 0.);
    p.vcas[0].mute = true;
    let gain = Plan::compile(&p, RATE).unwrap().for_track(1);
    assert_eq!(gain.apply([1.; 2], None), [0.; 2]);
    p.vcas[0].paused = true;
    let gain = Plan::compile(&p, RATE).unwrap().for_track(1);
    assert_eq!(gain.apply([0.3, 0.7], Some(9)), [0.3, 0.7]);
    // A previously published plan still owns the old offset.
    assert_eq!(plan.for_track(1).apply([1.; 2], None), [linear(12.); 2]);
}

#[test]
fn vca_shared_lane_resolves_tempo_meter_hold_seek_and_stopped_base() {
    let source = SOURCE
        .replace("member right", "member right\n  point gain a 1 6 linear\n  point gain b 7 -9 hold\n  point gain c 8 0 linear")
        .replace("finish", "meter_point m 2 6/8\ntempo_point t 3:1 240 linear\nfinish");
    let p = format::parse(&source).unwrap();
    let plan = Plan::compile(&p, RATE).unwrap();
    let a = plan.for_track(0);
    let b = plan.for_track(2);
    assert!(Arc::ptr_eq(
        a.lane.as_ref().unwrap(),
        b.lane.as_ref().unwrap()
    ));
    assert_eq!(a.scale(None), linear(-6.));
    assert_eq!(a.scale(Some(p.frame_at(1., RATE) - 1)), linear(-6.));
    assert_eq!(a.scale(Some(p.frame_at(8., RATE) - 1)), linear(-9.));
    assert_eq!(a.scale(Some(p.frame_at(8., RATE))), 1.);
    for beat in [8.5, 1., 2.5, 4., 5.1, 7., 1.75, 0.] {
        let frame = p.frame_at(beat, RATE);
        let expected = linear(p.vcas[0].offset_db(Some(beat)).unwrap());
        assert!((a.scale(Some(frame)) / expected - 1.).abs() < 0.0002);
    }
    let mut budget = 1;
    assert!(compile_lane(&p, RATE, &p.vcas[0], &mut budget).is_err());
}

const GRAPH: &str = r#"velto 1
title "Taps"
tempo 120
meter 4/4
bars 1
vca g "Group" -2 active live
  member src
  point gain v 0 -6 hold
end
track pre "Pre"
  gain 0
end
track post "Post"
  gain 0
end
track src "Source"
  gain -12
  point gain a 0 -3 hold
  send x pre pre 0
  send y post post 0
  clip c 1:1 pulse
end
pattern pulse 1
  note 1:1 A4 0.25 32
end
finish"#;

fn peaks(p: &Project, offline: bool) -> [f32; 3] {
    let mut graph = Graph::compile(
        p,
        &Status {
            playing: true,
            ..Default::default()
        },
        RATE,
        0,
        0,
        p.frame_at(p.beats(), RATE),
        p.routing().unwrap(),
        Vec::new(),
        None,
        offline,
    )
    .unwrap();
    graph.render(Some(0), RATE, &mut [[0.; 2]; BLOCK], None);
    std::array::from_fn(|i| graph.peaks()[i][0])
}

#[test]
fn vca_preview_and_export_share_post_fader_gain_and_leave_pre_sends_live() {
    let mut p = format::parse(GRAPH).unwrap();
    for offline in [false, true] {
        p.vcas[0].paused = false;
        p.vcas[0].mute = false;
        let [pre, post, strip] = peaks(&p, offline);
        assert!(pre > 0.);
        assert_eq!(post, strip);
        assert!((post / pre - linear(-9.)).abs() < 0.00001);
        p.vcas[0].mute = true;
        assert_eq!(peaks(&p, offline), [pre, 0., 0.]);
        p.vcas[0].paused = true;
        let [dry, wet, _] = peaks(&p, offline);
        assert_eq!(dry, pre);
        assert!((wet / dry - linear(-3.)).abs() < 0.00001);
    }
}

#[test]
fn vca_stems_keep_the_trim_and_freeze_isolates_the_unmixed_source() {
    let source = GRAPH
        .replace("  send x pre pre 0\n  send y post post 0\n", "")
        .replace("member src", "member src\n  member pre");
    let mut original = format::parse(&source).unwrap();
    original.modulation = serde_json::from_value(serde_json::json!({
        "nodes":[{"id":"osc","source":{"kind":"lfo","waveform":"square",
            "rate_hz":1,"phase":0,"amplitude":1}}],
        "connections":[{"id":"wire","source":"osc","target":"track:src:gain",
            "depth":6,"inverted":false,"bypass":false}]
    }))
    .unwrap();
    for through_master in [false, true] {
        let mut stem = original.clone();
        crate::audio::wav::isolate(&mut stem, "src", through_master).unwrap();
        assert_eq!(stem.modulation, original.modulation);
        let gain = Plan::compile(&stem, RATE).unwrap().for_track(2);
        assert_eq!(gain.scale(Some(0)), linear(-6.));
    }
    let selection = crate::model::Consolidation {
        freeze_track: Some("src".into()),
        clips: vec!["src:c".into()],
        media_id: "flat".into(),
        media_path: "Media/flat.wav".into(),
        clip_uid: None,
        committed_revision: None,
        error: None,
    };
    let mut copy = original.clone();
    crate::media::isolate_selection(&mut copy, &selection, 0., original.beats(), 48_000).unwrap();
    assert!(copy.vcas.is_empty());
    assert!(copy.modulation.nodes.is_empty() && copy.modulation.connections.is_empty());
    let flat = Plan::compile(&copy, RATE).unwrap().for_track(0);
    assert_eq!(flat.scale(Some(0)), 1.);
    assert_eq!(original.vcas[0].tracks, ["src", "pre"]);
}

#[test]
fn vca_offset_follows_modulation_without_clamping_back_to_member_range() {
    let mut p = format::parse(GRAPH).unwrap();
    p.vcas[0].automation[0].value = 12.;
    p.modulation = serde_json::from_value(serde_json::json!({
        "nodes":[{"id":"osc","source":{"kind":"lfo","waveform":"square",
            "rate_hz":1,"phase":0,"amplitude":1}}],
        "connections":[{"id":"wire","source":"osc","target":"track:src:gain",
            "depth":6,"inverted":false,"bypass":false}]
    }))
    .unwrap();
    for offline in [false, true] {
        let [pre, post, _] = peaks(&p, offline);
        assert!(pre > 0.);
        assert!((post / pre - linear(15.)).abs() < 0.0001);
    }
}

#[test]
fn vca_tempo_and_gain_ramps_can_agree_only_at_the_midpoint() {
    // Choose a tempo ratio where the middle frame lies on the chord
    // between unity and 0.25 even though both quarter points miss it.
    let fraction = 0.625_f64.ln() / 0.25_f64.ln();
    let end_bpm = 60. * (1. / fraction - 1.).powi(2);
    let end_db = 20. * 0.25_f64.log10();
    let source = SOURCE
        .replace("tempo 120", "tempo 60")
        .replace(
            "member right",
            &format!("member right\n  point gain a 0 0 linear\n  point gain b 8 {end_db} hold"),
        )
        .replace(
            "finish",
            &format!("tempo_point ramp 3:1 {end_bpm} linear\nfinish"),
        );
    let p = format::parse(&source).unwrap();
    let plan = Plan::compile(&p, RATE).unwrap();
    let gain = plan.for_track(0);
    let end = p.frame_at(8., RATE) - 1;
    for k in 1..4 {
        let frame = end * k / 4;
        let expected = linear(
            p.vcas[0]
                .automated_db(p.beat_at_frame(frame, RATE))
                .unwrap(),
        );
        assert!((gain.scale(Some(frame)) / expected - 1.).abs() < 0.00006);
    }
}
