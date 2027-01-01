//! Synthetic placements only. The paging regression uses an anonymous snapshot
//! and the media page producer. No plug-in, device or export writer.
use super::super::{
    Input, Loaded, Pool, Progress, Project, Samples, Stereo, process::Automation, storage::FRAMES,
};
use crate::media::access::{PAGE_BYTES, Pages};
use std::sync::Arc;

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
fn compression_keeps_isolated_attacks_at_cuts_grain_edges_and_gaps() {
    // At 4:1 the first 160 output frames used only 0..160 and 480..640.
    // The isolated attack at source frame 320 belongs at output frame 80.
    for reverse in [false, true] {
        for speed in [2, 4, 16] {
            let p = project(
                &format!("stretch_ratio {} reverse {reverse}", 1. / speed as f64),
                "",
            );
            for hit in [
                0, 1, 159, 160, 319, 320, 321, 479, 480, 639, 640, 641, 7679, 7998, 7999,
            ] {
                let impulse = source(&p, |i| if i == hit { 1. } else { 0. });
                let output = mix(&p, &impulse, RATE);
                let offset = if reverse { RATE - 1 - hit } else { hit };
                let at = offset / speed;
                assert_eq!(output.len(), RATE / speed);
                assert_eq!(output[at], [1., -1.], "{reverse} {speed} {hit}");
                assert!(
                    output
                        .iter()
                        .enumerate()
                        .all(|(i, f)| i == at || f[0].abs() < 1e-5),
                    "Repeated attack: {reverse} {speed} {hit}"
                );
            }
        }
    }
}

#[test]
fn compression_pins_separate_attacks_inside_a_warp_segment() {
    for reverse in [false, true] {
        let p = project(&format!("warp fast:0.1:0.4 reverse {reverse}"), "");
        let impulse = source(&p, |i| {
            let offset = if reverse { RATE - 1 - i } else { i };
            match offset {
                178 => 0.5,
                320 => -1.,
                3199 => 0.75,
                _ => 0.,
            }
        });
        let output = mix(&p, &impulse, RATE);
        assert_eq!(output[44], [0.5, -0.5]);
        assert_eq!(output[80], [-1., 1.]);
        assert_eq!(output[799], [0.75, -0.75]);
    }
}

fn paged_source(loaded: &Loaded) -> Arc<Loaded> {
    let Samples::Resident(frames) = &loaded.samples else {
        unreachable!()
    };
    let size = (frames.len() * 8) as u32;
    let mut wav = Vec::from(*b"RIFF");
    wav.extend((size + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(3u16.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend((RATE as u32).to_le_bytes());
    wav.extend((RATE as u32 * 8).to_le_bytes());
    wav.extend(8u16.to_le_bytes());
    wav.extend(32u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(size.to_le_bytes());
    for sample in frames.iter().flatten() {
        wav.extend(sample.to_le_bytes());
    }
    assert!(wav.len() > PAGE_BYTES);
    let len = wav.len() as u64;
    let (pages, fingerprint) = Pages::copy(wav.as_slice(), len, len).unwrap();
    Loaded::paged(loaded.native.clone(), pages, fingerprint).unwrap()
}

#[test]
fn preview_replay_and_partial_exports_match_across_page_and_warp_boundaries() {
    let p = project(
        "stretch_ratio 1.5 warp pivot:0.817:0.4 gain_db -6 fade_in_seconds 0.1",
        "curve_source rise 1\ncurve_point rise low 0 0 linear\ncurve_point rise high 0.5 1 hold\n\
         curve_instance bend rise 1 3 clip:t:cut:pitch_semitones depth -4 7\n\
         curve_instance flip rise 1 2 clip:t:cut:reverse switch 0 1",
    );
    // End the reverse override before the last half second. Only the second
    // decoded block has negative left samples, so a late seek must read it.
    let resident = source(&p, |i| {
        let value = (i % 137) as f32 / 137.;
        if 2000 + i < FRAMES {
            value
        } else {
            -0.5 - 0.5 * value
        }
    });
    let expected = mix(&p, &resident, 48000);
    assert_eq!(expected.len(), 72000);
    assert_eq!(expected[0], [0.; 2]);
    assert!(expected.iter().all(|[l, r]| *l == -*r && l.abs() < 0.502));
    assert!(expected.iter().any(|frame| frame[0] > 0.25));
    assert!(expected[65535..].iter().all(|frame| frame[0] < -0.24));

    let mut pool = Pool::default();
    let paged = paged_source(&resident);
    assert!(matches!(&paged.samples, Samples::Paged { .. }));
    pool.install(paged);
    let route = p.routing().unwrap();
    let origin = p.frame_at(p.tracks[0].clips[0].start, 48000.);
    let full = origin..origin + expected.len() as u64;
    let snapshot = pool.freeze(&p, &route, 48000., full.clone()).unwrap();
    let compare = |plan: &super::super::Plan, offset: usize, end: usize| {
        assert!(plan.warning.is_none());
        // An odd fragment length straddles output pages. Advance only after
        // reading the same fragment twice, just as a speculative reader may.
        for i in (offset..end).step_by(127) {
            let at = origin + i as u64;
            let n = (end - i).min(127);
            plan.stream.wait(at, n).unwrap();
            for _ in 0..2 {
                let mut part = [[9.; 2]; 127];
                assert!(plan.tracks[0].mix(at, &mut part[..n], false));
                assert_eq!(&part[..n], &expected[i..i + n], "offset {i}");
            }
            plan.stream.consumed(at, n);
        }
        plan.stream.check().unwrap();
    };
    {
        let preview = Input::Preview(&mut pool)
            .compile(&p, &route, 48000., full.clone(), origin, true, None)
            .unwrap();
        assert!(preview.stream.enabled() && preview.tracks[0].paged.is_some());
        compare(&preview, 0, expected.len());
        compare(&preview, 0, 129);
        let seek = Input::Preview(&mut pool)
            .compile(
                &p,
                &route,
                48000.,
                full.clone(),
                origin + 65535,
                false,
                None,
            )
            .unwrap();
        assert!(seek.stream.enabled());
        compare(&seek, 65535, expected.len());
        compare(&preview, 129, 258);
    }
    pool.unload("take");
    let progress = Progress::default();
    for range in [
        1..65537,
        17..65554,
        16383..16385,
        39215..39218,
        65535..72000,
    ] {
        let span = origin + range.start as u64..origin + range.end as u64;
        let export = Input::Export(&snapshot, &progress)
            .compile(&p, &route, 48000., span.clone(), span.start, false, None)
            .unwrap();
        assert_eq!(export.stream.enabled(), range.len() > 65536);
        compare(&export, range.start, range.end);
    }
    assert!(progress.cancel());
    let cancelled =
        Input::Export(&snapshot, &progress).compile(&p, &route, 48000., full, origin, false, None);
    assert_eq!(cancelled.err().as_deref(), Some("Export cancelled."));
}
