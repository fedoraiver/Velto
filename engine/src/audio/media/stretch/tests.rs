//! In-memory numeric fixtures only. No file, plug-in, worker or audio device.
use super::super::{Input, Loaded, Pool, Progress, Project, Samples, Stereo, process::Automation};
use std::{ops::Range, sync::Arc};

const RATE: usize = 8000;

fn project(edits: &str, curves: &str) -> Project {
    crate::format::parse(&format!(
        r#"velto 1
title "Grains"
tempo 120
meter 4/4
bars 16
media take "unused.wav" frames 12000 8000
track t "Markers"
  media_clip cut 1:2 take 0.25 1 {edits}
end
{curves}
finish"#
    ))
    .unwrap()
}

fn source(p: &Project, marker: impl Fn(usize) -> f32) -> Arc<Loaded> {
    let mut loaded = Loaded::metadata(p.media[0].clone(), false);
    // Any read past either cut would mix the sentinel into the result.
    let mut frames = vec![[1000.; 2]; 12000];
    for (i, frame) in frames[2000..10000].iter_mut().enumerate() {
        let value = marker(i);
        *frame = [value, -value];
    }
    Arc::get_mut(&mut loaded).unwrap().samples = Samples::Resident(frames);
    loaded
}

fn triangle(i: usize) -> f32 {
    // A 200 Hz triangular marker at 8 kHz.
    ((i % 40) as f32 / 10. - 2.).abs() - 1.
}

fn mix(p: &Project, loaded: &Loaded, rate: usize) -> Vec<Stereo> {
    let clip = &p.tracks[0].clips[0];
    let end = p.frame_at(clip.start + clip.length, rate as f64);
    let n = end - p.frame_at(clip.start, rate as f64);
    let mut frames = vec![[0.; 2]; n as usize];
    Automation::new(p)
        .unwrap()
        .mix(
            clip,
            clip.media.as_ref().unwrap(),
            Some(&mut loaded.reader()),
            rate as f64,
            0,
            &mut frames,
            &|| Ok(()),
        )
        .unwrap();
    assert!(frames.iter().all(|[l, r]| l.abs() <= 1. && *l == -*r));
    frames
}

fn assert_frequency(frames: &[Stereo], hz: f64) {
    let crossings = frames
        .windows(2)
        .filter(|w| w[0][0] <= 0. && w[1][0] > 0.)
        .count();
    let expected = hz * frames.len() as f64 / RATE as f64;
    assert!(
        (crossings as f64 - expected).abs() <= 3.,
        "{crossings} vs {expected}"
    );
    let energy: f32 = frames.iter().map(|frame| frame[0].powi(2)).sum();
    assert!(energy > frames.len() as f32 * 0.15);
}

#[test]
fn independent_pitch_and_duration_keep_stereo_phase_and_cut_bounds() {
    for (edits, frames, hz) in [
        ("stretch_ratio 2", RATE * 2, 200.),
        ("stretch_ratio 1.6", 12800, 200.),
        ("stretch_ratio 0.5", RATE / 2, 200.),
        ("pitch_semitones 12", RATE, 400.),
        ("pitch_semitones -12", RATE, 100.),
        (
            "pitch_semitones 5.5 stretch_ratio 1.5 reverse true",
            12000,
            200. * (5.5_f64 / 12.).exp2(),
        ),
    ] {
        let p = project(edits, "");
        let output = mix(&p, &source(&p, triangle), RATE);
        assert_eq!(output.len(), frames);
        assert_frequency(&output[400..frames - 400], hz);
    }
}

#[test]
fn warp_pins_the_source_landmark_in_both_directions_without_retuning() {
    for reverse in [false, true] {
        // Both coordinates are frame centers, halfway between boundaries.
        let p = project(
            &format!("warp hit:0.7500625:0.2500625 reverse {reverse}"),
            "",
        );
        let landmark = if reverse { 5999 } else { 2000 };
        let impulse = source(&p, |i| if i == landmark { 1. } else { 0. });
        let output = mix(&p, &impulse, RATE);
        assert!(output[6000][0] > 0.99);
        assert_eq!(output[2000], [0.; 2]);
        let output = mix(&p, &source(&p, triangle), RATE);
        assert_frequency(&output[800..5600], 200.);
        assert_frequency(&output[6400..7600], 200.);
    }
}

#[test]
fn pitch_lane_overrides_local_pitch_only_inside_its_project_beats() {
    let p = project(
        "stretch_ratio 2 pitch_semitones -12",
        "curve_source step 1\ncurve_point step high 0 1 hold\n\
         curve_instance shift step 2 2 clip:t:cut:pitch_semitones amount 0 12",
    );
    let output = mix(&p, &source(&p, triangle), RATE);
    // The clip begins at beat 1, so the override occupies [0.5, 1.5] seconds.
    assert_frequency(&output[400..3600], 100.);
    assert_frequency(&output[4400..11600], 400.);
    assert_frequency(&output[12400..15600], 100.);
}

#[test]
fn inactive_pitch_intervals_use_the_exact_source_clock() {
    let p = project(
        "",
        "curve_source step 1\ncurve_point step high 0 1 hold\n\
         curve_instance shift step 1.5 0.5 clip:t:cut:pitch_semitones amount 0 7",
    );
    let loaded = source(&p, |i| (i % 97) as f32 / 97.);
    let shifted = mix(&p, &loaded, 11025);
    let direct = mix(&project("", ""), &loaded, 11025);
    // The first edited frame is ceil(11025 / 4), the last floor(11025 / 2).
    assert_eq!(shifted[..2757], direct[..2757]);
    assert_ne!(shifted[3000..5000], direct[3000..5000]);
    assert_eq!(shifted[5513..], direct[5513..]);
}

#[test]
fn reverse_gain_and_fade_automation_stay_on_the_output_clock() {
    let p = project(
        "stretch_ratio 2 fade_in_seconds 0.25 envelope start:0:-6:hold",
        "curve_source step 1\ncurve_point step high 0 1 hold\n\
         curve_instance flip step 2 0.5 clip:t:cut:reverse switch 0 1\n\
         curve_instance level step 2 0.5 clip:t:cut:gain_db amount -6 0",
    );
    let loaded = source(&p, |i| if i < 4000 { 0.25 } else { 0.75 });
    let output = mix(&p, &loaded, RATE);
    let gain = 10_f32.powf(-6. / 20.);
    assert!((output[1000][0] - 0.125 * gain).abs() < 1e-6);
    assert_eq!(output[5000], [0.75, -0.75]);
    assert!((output[7000][0] - 0.25 * gain).abs() < 1e-6);
}

#[test]
fn single_frame_cuts_at_extreme_pitch_never_read_a_neighbor() {
    for semitones in [-48, 48] {
        let mut p = project(
            &format!("pitch_semitones {semitones} stretch_ratio 16 reverse true"),
            "",
        );
        let clip = &mut p.tracks[0].clips[0];
        let region = clip.media.as_mut().unwrap();
        region.duration_seconds = 1. / RATE as f64;
        clip.length = 2. * region.output_seconds();
        let loaded = source(&p, |i| if i == 0 { 0.25 } else { 1. });
        assert_eq!(mix(&p, &loaded, RATE), vec![[0.25, -0.25]; 16]);
    }
}

#[test]
fn cancellation_during_seek_alignment_precedes_any_output_write() {
    let p = project("stretch_ratio 1.5", "");
    let loaded = source(&p, triangle);
    let clip = &p.tracks[0].clips[0];
    let mut output = [[9.; 2]];
    let checks = std::cell::Cell::new(0);
    let result = Automation::new(&p).unwrap().mix(
        clip,
        clip.media.as_ref().unwrap(),
        Some(&mut loaded.reader()),
        RATE as f64,
        1900,
        &mut output,
        &|| {
            checks.set(checks.get() + 1);
            if checks.get() == 3 {
                return Err("Cancelled".into());
            }
            Ok(())
        },
    );
    assert_eq!(result, Err("Cancelled".into()));
    assert_eq!(output, [[9.; 2]]);
}

#[test]
fn preview_replay_and_partial_exports_match_across_page_and_warp_boundaries() {
    let p = project(
        "stretch_ratio 1.5 warp pivot:0.817:0.4 gain_db -6 fade_in_seconds 0.1",
        "curve_source rise 1\ncurve_point rise low 0 0 linear\ncurve_point rise high 0.5 1 hold\n\
         curve_instance bend rise 1 3 clip:t:cut:pitch_semitones depth -4 7\n\
         curve_instance flip rise 1 3 clip:t:cut:reverse switch 0 1",
    );
    let mut pool = Pool::default();
    pool.install(source(&p, |i| (i % 137) as f32 / 137.));
    let route = p.routing().unwrap();
    let origin = 6000;
    let full = origin..origin + 18000;
    let snapshot = pool.freeze(&p, &route, 12000., full.clone()).unwrap();
    let preview = Input::Preview(&mut pool)
        .compile(&p, &route, 12000., full, origin, true, None)
        .unwrap();
    assert!(preview.warning.is_none());
    let mut expected = vec![[0.; 2]; 18000];
    assert!(preview.tracks[0].mix(origin, &mut expected, false));
    assert_eq!(expected[0], [0.; 2]);
    assert!(expected.iter().all(|[l, r]| *l == -*r && l.abs() < 0.502));
    assert!(expected.iter().any(|frame| frame[0] > 0.25));
    let progress = Progress::default();
    let compare = |range: Range<usize>| {
        let at = origin + range.start as u64;
        let mut part = vec![[0.; 2]; range.len()];
        assert!(preview.tracks[0].mix(at, &mut part, false));
        assert_eq!(part, expected[range.clone()]);
        let export = Input::Export(&snapshot, &progress)
            .compile(
                &p,
                &route,
                12000.,
                at..at + part.len() as u64,
                at,
                false,
                None,
            )
            .unwrap();
        part.fill([9.; 2]);
        assert!(export.tracks[0].mix(at, &mut part, false));
        assert_eq!(part, expected[range]);
    };
    for range in [16384..18000, 9803..9806, 1..16384, 0..1, 8191..8193] {
        compare(range);
    }
}
