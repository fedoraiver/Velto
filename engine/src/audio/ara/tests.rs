//! Metadata, gain coefficients and empty packets only. No bridge, signal,
//! media file, audio device or worker is required.
use super::*;
use crate::{audio::wav::Progress, model::Status, plugins::host::shared::Packet};

const UID: &str = "origin:voice";
const RATE: f64 = 48_000.;

fn project() -> Project {
    let mut p = crate::format::parse(
        r#"velto 1
title "ARA route"
tempo 120
meter 4/4
bars 4
media take "opaque.mock" frames 96000 48000
track lead "Lead"
  media_clip lead 1:3 take 0.25 0.5 uid origin:voice gain_db -6
end
track other "Other"
end
tempo_point slower 2:1 60 step
finish"#,
    )
    .unwrap();
    let info = media::ara::Info {
        media_id: "take".into(),
        fingerprint: "a".repeat(64),
        generation: 3,
        source_rate: RATE,
        source_frames: 96_000,
        channels: 1,
    };
    let binding =
        crate::edit::ara::new_binding(&"b".repeat(64), &"c".repeat(32), &"d".repeat(64), &info)
            .unwrap();
    let region = p.tracks[0].clips[0].media.as_mut().unwrap();
    region.edits.ara = Some(binding);
    p
}

#[test]
fn ara_clip_approval_follows_selection_stem_and_exclusive_end() {
    let mut p = project();
    let route = p.routing().unwrap();
    assert!(selection_requires_host(&p, &[UID.into()]));
    assert!(!selection_requires_host(&p, &["other:voice".into()]));
    assert_eq!(required(&p, &route, RATE, 0..48_000).unwrap(), None);
    assert_eq!(required(&p, &route, RATE, 72_000..96_000).unwrap(), None);
    assert_eq!(
        required(&p, &route, RATE, 71_999..72_000).unwrap(),
        Some(UID)
    );
    let mut stem = p.routing().unwrap();
    stem.isolate(&p.tracks, 1, false);
    assert_eq!(required(&p, &stem, RATE, 0..96_000).unwrap(), None);
    let mut copy = p.tracks[0].clips[0].clone();
    copy.uid = "other:voice".into();
    let edits = &mut copy.media.as_mut().unwrap().edits;
    edits.ara.as_mut().unwrap().modification_id = "second".into();
    p.tracks[1].clips.push(copy);
    assert!(required(&p, &route, RATE, 0..96_000).is_err());
    assert_eq!(
        required(&p, &stem, RATE, 0..96_000).unwrap(),
        Some("other:voice")
    );
}

#[test]
fn ara_clip_unavailable_excludes_dry_preview_and_rejects_offline() {
    let mut p = project();
    let routing = p.routing().unwrap();
    let range = 48_000..48_004;
    let mut pool = media::Pool::default();
    pool.install_metadata(p.media[0].clone());
    let snapshot = pool.freeze(&p, &routing, RATE, range.clone()).unwrap();
    let plan = media::Input::Preview(&mut pool)
        .compile(&p, &routing, RATE, range.clone(), range.start, false, None)
        .unwrap();
    assert!(plan.tracks[0].is_empty() && plan.ara_level.is_empty());
    assert!(plan.warning.unwrap().contains(UID));
    let progress = Progress::default();
    let error = media::Input::Export(&snapshot, &progress)
        .compile(&p, &routing, RATE, range.clone(), range.start, false, None)
        .err()
        .unwrap();
    assert!(error.contains(UID) && error.contains("ARA"));
    let region = p.tracks[0].clips[0].media.as_mut().unwrap();
    region.edits.ara.as_mut().unwrap().bypassed = true;
    assert_eq!(required(&p, &routing, RATE, range.clone()).unwrap(), None);
    assert!(!selection_requires_host(&p, &[UID.into()]));
    // The bypassed clip again needs an ordinary prepared source.
    pool.clear();
    let plan = media::Input::Preview(&mut pool)
        .compile(&p, &routing, RATE, range.clone(), range.start, false, None)
        .unwrap();
    assert!(plan.warning.unwrap().contains("offline"));
}

#[test]
fn ara_clip_preview_and_export_prepare_the_same_cut_level_lane() {
    let p = project();
    let routing = p.routing().unwrap();
    let range = 47_999..48_002;
    let mut pool = media::Pool::default();
    pool.install_metadata(p.media[0].clone());
    let snapshot = pool.freeze(&p, &routing, RATE, range.clone()).unwrap();
    let progress = Progress::default();
    for input in [
        media::Input::Preview(&mut pool),
        media::Input::Export(&snapshot, &progress),
    ] {
        // A metadata-only source has no readable frames. Preparing its level
        // lane must not consult a sample reader or populate the dry premix.
        let plan = input
            .compile(
                &p,
                &routing,
                RATE,
                range.clone(),
                range.start,
                false,
                Some(UID),
            )
            .unwrap();
        assert!(plan.warning.is_none() && plan.tracks[0].is_empty());
        let mut levels = [[0.; 2]; 3];
        assert!(plan.ara_level.mix(range.start, &mut levels, false));
        let gain = 10f64.powf(-6. / 20.) as f32;
        assert_eq!(levels, [[0.; 2], [gain; 2], [gain; 2]]);
    }
    // Losing a worker must invalidate the cached approval-dependent lane.
    let plan = media::Input::Preview(&mut pool)
        .compile(&p, &routing, RATE, range.clone(), range.start, false, None)
        .unwrap();
    assert!(plan.warning.is_some() && plan.ara_level.is_empty());
}

#[test]
fn ara_clip_stage_zero_splits_tempo_wrap_and_stopped_contexts() {
    let state = Status {
        beat: 2.,
        looping: true,
        loop_start: 1.,
        loop_end: 5.,
        ..Default::default()
    };
    let host = Clock::new(project(), &state, RATE);
    let mut packet = Packet::allocate();
    let mut cursor = StripClock::new(95_998, 96_003, Some(95_997));
    for (frame, n, tempo) in [(95_998, 2, 120.), (96_000, 3, 60.), (95_997, 3, 120.)] {
        let size = host.contexts(&mut packet, std::iter::once(0), Some(cursor), 0, 0, BLOCK);
        assert_eq!(size, n);
        let context = packet.block.contexts[0];
        assert_eq!(
            (context.project, context.playing, context.tempo),
            (frame, 1, tempo)
        );
        assert_eq!(packet.block.cycling, 1);
        cursor.advance(size);
    }
    for cursor in [None, Some(StripClock::new(48_000, 48_000, None))] {
        assert_eq!(
            host.contexts(&mut packet, std::iter::once(0), cursor, 0, 0, BLOCK),
            BLOCK
        );
        let context = packet.block.contexts[0];
        assert_eq!((context.project, context.playing), (48_000, 0));
    }
}

#[test]
fn ara_clip_offline_requires_a_separate_snapshot_only_for_the_audible_route() {
    use crate::model::{ExportFormat, ExportJob, ExportState};
    let p = project();
    let progress = Progress::default();
    let media = media::Snapshot::default();
    let mut job = ExportJob {
        id: 1,
        attempt: 2,
        state: ExportState::Running,
        priority: 0,
        project: "opaque.veltopack".into(),
        revision: 7,
        source: None,
        realtime: false,
        realtime_input: None,
        through_master: true,
        master_gain: 0.,
        start: 0.,
        end: 4.,
        sample_rate: 48_000,
        format: ExportFormat::Wav,
        bit_depth: 16,
        first_frame: 0,
        frames: 96_000,
        tail_frames: 0,
        loudness: None,
        written: 0,
        path: "unused.wav".into(),
        error: None,
        consolidation: None,
    };
    assert!(authorize(None, &p, &job, 0..96_000, &media, &progress).is_err());
    job.source = Some("other".into());
    assert!(
        authorize(None, &p, &job, 0..96_000, &media, &progress)
            .unwrap()
            .is_none()
    );
    job.source = Some("lead".into());
    assert!(authorize(None, &p, &job, 0..96_000, &media, &progress).is_err());
}
