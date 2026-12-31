//! In-memory scalar fixtures only. No file, decoder, playback plan or device.
use super::super::Samples;
use super::*;
use crate::model::media::Source;

fn fixture(rate: u32, count: usize) -> (Loaded, Region, TransientQuery) {
    let native = Source {
        id: "source".into(),
        path: String::new(),
        frames: Some(count as u64),
        sample_rate: Some(rate),
        duration_seconds: None,
        line: 0,
    };
    let region = Region {
        source: native.id.clone(),
        offset_seconds: 0.,
        duration_seconds: count as f64 / f64::from(rate),
        edits: Default::default(),
    };
    let loaded = Loaded {
        declared: native.clone(),
        native,
        fingerprint: "f".repeat(64),
        generated: false,
        channels: 2,
        samples: Samples::Resident(vec![[0.; 2]; count]),
        overview: Default::default(),
    };
    let query = TransientQuery {
        revision: 1,
        media_generation: 7,
        clip_uid: "track:clip".into(),
        threshold_dbfs: -24.,
        offset_frames: 0,
    };
    (loaded, region, query)
}

fn rows(source: &mut Loaded) -> &mut [Stereo] {
    let Samples::Resident(data) = &mut source.samples else {
        unreachable!()
    };
    data
}

#[test]
fn transient_silence_short_cuts_and_invalid_queries() {
    let (mut source, mut region, mut query) = fixture(44_100, 3);
    assert!(
        analyze(&source, &region, &query)
            .unwrap()
            .attacks
            .is_empty()
    );
    region.offset_seconds = 1. / 44_100.;
    region.duration_seconds = 1. / 44_100.;
    rows(&mut source)[0] = [1.; 2];
    rows(&mut source)[2] = [1.; 2];
    assert!(
        analyze(&source, &region, &query)
            .unwrap()
            .attacks
            .is_empty()
    );
    rows(&mut source)[1] = [1., -1.];
    query.threshold_dbfs = 0.;
    for (reverse, expected) in [(false, 1), (true, 2)] {
        region.edits.reverse = reverse;
        let page = analyze(&source, &region, &query).unwrap();
        assert_eq!(page.bounds, 1..2);
        assert_eq!(page.end_offset_frames, 1);
        assert_eq!(page.attacks.len(), 1);
        assert_eq!(page.attacks[0].source_frame, expected);
        assert_eq!(page.attacks[0].peak_dbfs, 0.);
    }
    for threshold in [-73., 1., f32::NAN] {
        query.threshold_dbfs = threshold;
        assert!(analyze(&source, &region, &query).is_err());
    }
    query.threshold_dbfs = -72.;
    for offset in [1, u64::MAX] {
        query.offset_frames = offset;
        assert!(analyze(&source, &region, &query).is_err());
    }
}

#[test]
fn transient_spacing_is_rate_based_and_uses_either_channel_without_phase_loss() {
    for rate in [8000, 44_100, 48_000, 96_000, 192_000, 768_000] {
        let (mut source, region, mut query) = fixture(rate, rate as usize / 16);
        let at = rate as usize / 100;
        let data = rows(&mut source);
        data[at] = [0., -0.5];
        data[at + 1] = [0.2; 2];
        data[at + at / 2] = [0.4; 2];
        data[4 * at] = [0.1, -0.1];
        let hits = |q: &TransientQuery| {
            analyze(&source, &region, q)
                .unwrap()
                .attacks
                .into_iter()
                .map(|m| m.source_frame)
                .collect::<Vec<_>>()
        };
        assert_eq!(hits(&query), [at as u64, 4 * at as u64]);
        query.threshold_dbfs = -12.;
        assert_eq!(hits(&query), [at as u64]);
    }
}

#[test]
fn transient_pages_and_random_access_match_at_storage_and_analysis_boundaries() {
    let edge = TransientQuery::PAGE_FRAMES as usize;
    let (mut source, mut region, mut query) = fixture(48_000, edge + 5000);
    let data = rows(&mut source);
    data[FRAMES..FRAMES + 1500].fill([0.5; 2]);
    data[edge - 1] = [1.; 2];
    data[edge] = [0.8; 2];
    data[edge + 1700] = [0.75; 2];
    for reverse in [false, true] {
        region.edits.reverse = reverse;
        query.offset_frames = 0;
        let head = analyze(&source, &region, &query).unwrap();
        assert_eq!(head.end_offset_frames, edge as u64);
        query.offset_frames = head.end_offset_frames;
        let tail = analyze(&source, &region, &query).unwrap();
        let all: Vec<_> = head.attacks.into_iter().chain(tail.attacks).collect();
        assert_eq!(all.len(), 3);
        let offset = |hit: &Attack| {
            if reverse {
                edge as u64 + 5000 - hit.source_frame
            } else {
                hit.source_frame
            }
        };
        for hit in &all {
            let start = offset(hit);
            for jump in [start, start + 1] {
                query.offset_frames = jump;
                let page = analyze(&source, &region, &query).unwrap();
                let span = jump..page.end_offset_frames;
                assert!(
                    page.attacks
                        .iter()
                        .eq(all.iter().filter(|m| span.contains(&offset(m))))
                );
            }
        }
    }
}

#[test]
fn transient_fractional_cuts_round_absolute_edges_and_reverse_the_read_order() {
    let (mut source, mut region, query) = fixture(32_768, 6);
    source.channels = 1;
    region.offset_seconds = 1.25 / 32_768.;
    region.duration_seconds = 2.375 / 32_768.;
    rows(&mut source)[2] = [0.5; 2];
    for (reverse, boundary) in [(false, 2), (true, 3)] {
        region.edits.reverse = reverse;
        let result = analyze(&source, &region, &query).unwrap();
        assert_eq!(result.bounds, 1..4);
        assert_eq!(result.channels, 1);
        assert_eq!(result.attacks[0].source_frame, boundary);
    }
}
