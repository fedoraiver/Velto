//! State-only handoff fixtures and separate numeric regressions.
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
            removed: false,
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
            strip.refresh(&mut level, reading, Some(active));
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
        strip.refresh(&mut level, reading, Some(true));
    }
    assert_eq!(level.sample_peak, 3.);
    assert_eq!(level.clipped_frames, 3);
    assert!(level.true_peak_incomplete);
    strip.shared.reset.store(1, Ordering::Release);
    strip.previous_count = 0;
    let mut reset = Level::default();
    assert!(analyzer.step());
    strip.refresh(&mut reset, reading, Some(true));
    assert_eq!(reset, Level::default());
    let after = block(&mut tap, &[[0.5, -0.25]], true);
    assert!(analyzer.step());
    strip.refresh(&mut reset, after, Some(true));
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
            lifetime: Arc::default(),
            taps: vec![tap],
            reports,
            frames: 0,
            collecting: false,
        }),
        ..Default::default()
    };
    graph.capture_levels(&[[2.; 2]; 40]);
    graph.start_levels();
    graph.capture_levels(&[[0.5, -0.25]; 35]);
    graph.capture_levels(&[[0.5, -0.25]; 65]);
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
    use serde_json::json;
    let track = |id: &str| {
        json!({
            "id":id, "name":id, "color":[1,2,3], "sound":"sine", "gain_db":0, "pan":0,
            "mute":false, "solo":false, "clips":[], "line":0,
        })
    };
    let mut project: Project = serde_json::from_value(json!({
        "id":"demo", "id_persisted":true, "title":"Demo", "tempo":120,
        "meter":[4,4], "bars":1, "sections":[], "tracks":[track("a"),track("b")]
    }))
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
                    removed: false,
                })
                .collect(),
            reports,
            remap: true,
            lifetime: Arc::default(),
            analyzing: true,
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
    meters.reset(&project.id, Some("a"));
    meters.refresh(&mut levels, &project, false);
    assert_eq!(levels.tracks["a"], Level::default());
    assert_eq!(levels.tracks["b"].clipped_frames, 3);
    assert_eq!(levels.master.clipped_frames, 6);
    project.id = "next".into();
    levels.reconcile(&project);
    meters.refresh(&mut levels, &project, true);
    assert_eq!(levels.master, Level::default());
    assert_eq!(levels.tracks["b"], Level::default());
}

// No graph, samples, DSP or threads. All inputs are published status fields.
fn reports(id: Option<&str>) -> (Input<Vec<Reading>>, Receiver) {
    let (writer, reports) = triple_buffer(&vec![Reading::default()]);
    (
        writer,
        Receiver {
            project: "demo".into(),
            strips: vec![Strip {
                id: id.map(str::to_owned),
                shared: Arc::default(),
                previous_count: 0,
                removed: false,
            }],
            reports,
            remap: false,
            lifetime: Arc::default(),
            analyzing: true,
        },
    )
}

#[test]
fn levels_retirement_collects_last_report_once_and_waits_for_completion() {
    let (mut writer, mut old) = reports(Some("a"));
    let mut levels = Levels {
        project: "demo".into(),
        ..Default::default()
    };
    levels.tracks.entry("a".into()).or_default().rms = [0.2, 0.3];
    writer.write(vec![Reading {
        clipped_frames: 3,
        ..Default::default()
    }]);
    assert!(!old.collect(&mut levels, None, true));
    // The device ran again after the last poll and before it adopted a seek.
    writer.write(vec![Reading {
        clipped_frames: 7,
        sample_peak: 1.2,
        ..Default::default()
    }]);
    old.lifetime.retired.store(true, Ordering::Release);
    assert!(!old.collect(&mut levels, None, true));
    assert_eq!(levels.tracks["a"].clipped_frames, 7);
    old.strips[0]
        .shared
        .true_peak
        .store(u64::from(1.5f32.to_bits()), Ordering::Release);
    old.lifetime.finished.store(true, Ordering::Release);
    assert!(old.collect(&mut levels, None, true));
    assert_eq!(
        levels.tracks["a"],
        Level {
            clipped_frames: 7,
            sample_peak: 1.2,
            true_peak: 1.5,
            rms: [0.2, 0.3],
            true_peak_incomplete: false,
        }
    );
}

#[test]
fn levels_reset_fences_pending_and_current_reports_through_close() {
    let (mut previous, old) = reports(None);
    let (mut latest, current) = reports(None);
    let mut meters = LevelMeters {
        current: Some(current),
        retired: vec![old],
        worker: None,
    };
    let mut levels = Levels {
        project: "demo".into(),
        ..Default::default()
    };
    meters.reset("demo", None);
    for reader in meters.current.iter().chain(&meters.retired) {
        assert_eq!(reader.strips[0].shared.reset.load(Ordering::Acquire), 1);
        reader.strips[0]
            .shared
            .true_peak
            .store(u64::from(4f32.to_bits()), Ordering::Release);
        reader.lifetime.finished.store(true, Ordering::Release);
    }
    previous.write(vec![Reading {
        clipped_frames: 12,
        sample_peak: 3.,
        incomplete: true,
        ..Default::default()
    }]);
    latest.write(vec![Reading {
        epoch: 1,
        clipped_frames: 1,
        sample_peak: 1.1,
        ..Default::default()
    }]);
    meters.finish(&mut levels);
    assert!(meters.retired.is_empty());
    assert_eq!(
        levels.master,
        Level {
            clipped_frames: 1,
            sample_peak: 1.1,
            true_peak: 1.1,
            ..Default::default()
        }
    );
}

#[test]
fn levels_close_flags_missing_analysis_and_never_revives_removed_ids() {
    let (mut writer, mut old) = reports(Some("removed"));
    let mut levels = Levels {
        project: "demo".into(),
        ..Default::default()
    };
    assert!(!old.collect(&mut levels, None, true));
    levels.tracks.insert("removed".into(), Level::default());
    writer.write(vec![Reading {
        clipped_frames: 7,
        ..Default::default()
    }]);
    let (mut last, current) = reports(None);
    last.write(vec![Reading {
        clipped_frames: 2,
        sample_peak: 1.25,
        ..Default::default()
    }]);
    let mut meters = LevelMeters {
        current: Some(current),
        retired: vec![old],
        worker: None,
    };
    meters.finish(&mut levels);
    assert_eq!(levels.tracks["removed"], Level::default());
    assert_eq!(levels.master.clipped_frames, 2);
    assert_eq!(levels.master.true_peak, 1.25);
    assert!(levels.master.true_peak_incomplete);
}

#[test]
fn levels_first_overload_survives_control_and_callback_priming() {
    use crate::audio::Playback;
    let project = crate::format::parse_with_id(
        "velto 1\ntitle \"Priming\"\ntempo 120\nmeter 4/4\nbars 1\ntrack a \"A\"\nend\ntrack b \"B\"\ninsert lag 128\nend\nfinish",
        "demo",
    ).unwrap();
    for callback in [false, true] {
        let mut plan = Playback::project(&project, &Default::default(), 48000.).unwrap();
        let graph = &mut plan.graph;
        let slot = graph.output_slot(0).unwrap();
        let (reports, mut output) = triple_buffer(&vec![Reading::default(); 3]);
        let mut capture = Some(Capture {
            taps: (0..3).map(|_| pair(48000, 2).0).collect(),
            reports,
            frames: 0,
            collecting: false,
            lifetime: Arc::default(),
        });
        if callback {
            graph.levels = capture.take();
        }
        graph.nodes.channels[slot].active = true;
        graph.nodes.channels[slot].post[0] = [1.25, 0.];
        graph.capture_levels(&[[3.; 2]; 97]);
        graph.nodes.channels[slot].active = false;
        graph.capture_levels(&[[3.; 2]; 31]);
        if !callback {
            graph.levels = capture.take();
        }
        graph.start_levels();
        let mut first = [[1.25, 0.]];
        graph.finish_output(&mut first);
        assert_eq!(first, [[1., 0.]]);
        graph.capture_levels(&[[0.; 2]; 3]);
        graph.publish_levels(true);
        let result = output.read();
        assert_eq!(result[0].clipped_frames, 1);
        assert_eq!(result[0].sample_peak, 1.25);
        assert_eq!(result[1].clipped_frames, 1);
        assert_eq!(result[1].sample_peak, 1.25);
        assert_eq!(result[2].clipped_frames, 0);
    }
}

#[test]
fn levels_close_drains_pending_packets_and_flushes_the_interpolator() {
    let project = crate::format::parse_with_id(
        "velto 1\ntitle \"Tail\"\ntempo 120\nmeter 4/4\nbars 1\ntrack a \"A\"\nend\nfinish",
        "demo",
    )
    .unwrap();
    let mut graph = Graph::default();
    let mut meters = LevelMeters::default();
    graph.attach_levels(&mut meters, &project, 48_000);
    graph.start_levels();
    graph.capture_levels(&[[1.1, 0.]; 2]);
    graph.publish_levels(true);
    let mut levels = Levels::default();
    levels.reconcile(&project);
    meters.finish(&mut levels);
    assert_eq!(levels.master.clipped_frames, 2);
    assert!(levels.master.true_peak > levels.master.sample_peak);
    assert!(!levels.master.true_peak_incomplete);
}
