//! Deterministic numeric fixtures. Drive both queue ends directly, without
//! spawning a worker, opening a device or compiling a playback plan.
use super::*;
use crate::audio::loudness::meter::Meter;

fn pair(rate: u32, capacity: usize) -> (Tap, Analyzer, Strip) {
    let shared = Arc::new(Shared::default());
    let (tx, rx) = HeapRb::new(capacity).split();
    (
        Tap::new(rate, shared.clone(), tx),
        Analyzer::new(rate, shared.clone(), rx),
        Strip {
            id: None,
            shared,
            previous_count: 0,
        },
    )
}

fn block(tap: &mut Tap, frames: &[Stereo], active: bool) -> Reading {
    tap.start();
    tap.copy(0, frames);
    tap.publish(frames.len(), active)
}

#[test]
fn levels_rms_uses_per_channel_power_and_expires_after_300_ms() {
    let (mut tap, _, _) = pair(48_000, 1);
    let mut reading = Reading::default();
    for _ in 0..4 {
        reading = block(&mut tap, &[[0.5, -0.25]; 120], true);
    }
    assert_eq!(reading.rms, [0.5, 0.25]);
    for _ in 0..29 * 4 {
        tap.start();
        reading = tap.publish(120, true);
    }
    assert!((reading.rms[0] - 0.5 / 30_f32.sqrt()).abs() < 1e-6);
    assert!((reading.rms[1] - 0.25 / 30_f32.sqrt()).abs() < 1e-6);
    for _ in 0..4 {
        tap.start();
        reading = tap.publish(120, true);
    }
    assert_eq!(reading.rms, [0.; 2]);
    assert_eq!(reading.sample_peak, 0.5);
}

#[test]
fn levels_true_peak_matches_export_across_quiet_blocks_gaps_and_final_pair() {
    for rate in [44_100, 48_000, 96_000] {
        let (mut tap, mut analyzer, mut strip) = pair(rate, 2);
        let mut meter = Meter::new(rate);
        let mut level = Level::default();
        let parts: &[&[Stereo]] = &[
            &[[0.5, 0.]],
            &[[0.01, -0.01]; BLOCK],
            &[[0.02, 0.01]; BLOCK],
            &[[0.; 2]; 3],
            &[[0., -0.9]],
            &[[0., -0.9]],
        ];
        for (i, &part) in parts.iter().enumerate() {
            for &frame in part {
                meter.push(frame);
            }
            let active = i + 1 < parts.len();
            let reading = block(&mut tap, part, active);
            assert!(analyzer.step());
            strip.refresh(&mut level, reading, active);
        }
        assert_eq!(level.sample_peak, 0.9);
        assert_eq!(level.clipped_frames, 0);
        assert_eq!(level.true_peak, meter.finish() as f32);
        assert!(level.true_peak > 1.);
        assert!(!level.true_peak_incomplete);
    }
}

#[test]
fn levels_saturation_keeps_exact_overloads_and_reset_rejects_old_work() {
    let (mut tap, mut analyzer, mut strip) = pair(48_000, 1);
    let mut level = Level::default();
    block(&mut tap, &[[1., -1.], [1.25, -1.1]], true);
    let reading = block(&mut tap, &[[0., 2.], [-3., 0.]], true);
    for _ in 0..2 {
        strip.refresh(&mut level, reading, true);
    }
    assert_eq!(level.sample_peak, 3.);
    assert_eq!(level.clipped_frames, 3);
    assert!(level.true_peak_incomplete);
    strip.shared.reset.store(1, Ordering::Release);
    strip.previous_count = 0;
    let mut reset = Level::default();
    assert!(analyzer.step());
    strip.refresh(&mut reset, reading, true);
    assert_eq!(reset, Level::default());
    let after = block(&mut tap, &[[0.5, -0.25]], true);
    assert!(analyzer.step());
    strip.refresh(&mut reset, after, true);
    assert_eq!(reset.sample_peak, 0.5);
    assert_eq!(reset.true_peak, 0.5);
    assert_eq!(reset.clipped_frames, 0);
    assert!(!reset.true_peak_incomplete);
}

#[test]
fn levels_capture_excludes_priming_and_fills_missing_fragments_with_silence() {
    let (tap, _, _) = pair(10_000, 2);
    let (reports, mut output) = triple_buffer(&vec![Reading::default()]);
    let mut graph = Graph {
        levels: Some(Capture {
            taps: vec![tap],
            reports,
            frames: 0,
            collecting: false,
        }),
        ..Default::default()
    };
    graph.levels.as_mut().unwrap().capture(&[], &[[2.; 2]; 40]);
    graph.start_levels();
    let capture = graph.levels.as_mut().unwrap();
    capture.capture(&[], &[[0.5, -0.25]; 35]);
    capture.capture(&[], &[[0.5, -0.25]; 65]);
    graph.publish_levels(true);
    let result = output.read()[0];
    assert_eq!(result.clipped_frames, 0);
    assert_eq!(result.rms, [0.5, 0.25]);
    let (mut track, _, _) = pair(10_000, 2);
    block(&mut track, &[[1.; 2]; 100], true);
    track.start();
    track.copy(25, &[[0.5, -0.25]; 25]);
    let next = track.publish(100, true);
    assert!((next.rms[0] - ((100. + 25. * 0.25) / 200_f32).sqrt()).abs() < 1e-6);
}

#[test]
fn levels_reorder_keeps_track_history_and_reset_targets_only_its_stable_id() {
    let mut project = crate::format::parse(
        "velto 1\ntitle \"Levels\"\ntempo 120\nmeter 4/4\nbars 1\ntrack a \"A\"\nend\ntrack b \"B\"\nend\nfinish",
    )
    .unwrap();
    let mut meters = LevelMeters::default();
    let mut levels = Levels::default();
    for pass in 0..2 {
        let readings: Vec<_> = [3, 1, 2]
            .map(|clipped_frames| Reading {
                clipped_frames,
                ..Default::default()
            })
            .into();
        let (_, reports) = triple_buffer(&readings);
        meters.current = Some(Receiver {
            project: project.id.clone(),
            strips: std::iter::once(None)
                .chain(project.tracks.iter().map(|t| Some(t.id.clone())))
                .map(|id| Strip {
                    id,
                    shared: Arc::default(),
                    previous_count: 0,
                })
                .collect(),
            reports,
            remap: true,
        });
        meters.refresh(&mut levels, &project, true);
        if pass == 0 {
            assert_eq!(levels.tracks["a"].clipped_frames, 1);
            project.tracks.reverse();
        }
    }
    assert_eq!(levels.tracks["a"].clipped_frames, 3);
    assert_eq!(levels.tracks["b"].clipped_frames, 3);
    levels.reset(&project, Some("a")).unwrap();
    meters.reset(&project, Some("a"));
    meters.refresh(&mut levels, &project, false);
    assert_eq!(levels.tracks["a"], Level::default());
    assert_eq!(levels.tracks["b"].clipped_frames, 3);
    assert_eq!(levels.master.clipped_frames, 6);
}
