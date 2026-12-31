//! Frame indices and scalar weights only. No media, mixer, worker or device.
use super::super::storage::FRAMES;
use super::{SourceClock, Taps, interpolate};
use crate::model::media::{Region, Source, WarpPoint};

fn cut(rate: u32, start: f64, length: f64) -> (Source, Region) {
    let source = Source {
        id: "marker".into(),
        path: String::new(),
        frames: Some(4_000_000_000),
        sample_rate: Some(rate),
        duration_seconds: None,
        line: 0,
    };
    let region = Region {
        source: source.id.clone(),
        offset_seconds: start / f64::from(rate),
        duration_seconds: length / f64::from(rate),
        edits: Default::default(),
    };
    (source, region)
}

#[test]
fn native_centers_need_only_one_index_even_at_a_block_edge() {
    let first = FRAMES * 300_000 - 1;
    let (source, mut region) = cut(44_100, first as f64, 5.);
    let clock = SourceClock::new(&region, &source, 44_100.).unwrap();
    for at in 0..5 {
        region.edits.reverse = false;
        assert_eq!(clock.taps(&region, at), Taps::Exact(first + at as usize));
        region.edits.reverse = true;
        assert_eq!(
            clock.taps(&region, at),
            Taps::Exact(first + 4 - at as usize)
        );
    }
}

#[test]
fn fractional_cuts_keep_both_edge_phases_and_clamp_to_the_rounded_interval() {
    // Absolute edges 1.25 and 3.625 round to [1, 4), even though the length rounds to 2.
    let (source, mut region) = cut(32_768, 1.25, 2.375);
    let clock = SourceClock::new(&region, &source, 32_768.).unwrap();
    assert_eq!(clock.taps(&region, 0), Taps::Between(1, 0.25));
    assert_eq!(clock.taps(&region, 2), Taps::Exact(3));
    region.edits.reverse = true;
    assert_eq!(clock.taps(&region, 0), Taps::Between(2, 0.625));
    assert_eq!(clock.taps(&region, 2), Taps::Exact(1));

    let (source, mut region) = cut(44_100, 13., 1.);
    let clock = SourceClock::new(&region, &source, 96_000.).unwrap();
    for reverse in [false, true] {
        region.edits.reverse = reverse;
        for at in 0..3 {
            assert_eq!(clock.taps(&region, at), Taps::Exact(13));
        }
    }
}

#[test]
fn upsampling_holds_the_outer_centers_and_interpolates_across_the_block() {
    let (source, mut region) = cut(48_000, (FRAMES - 1) as f64, 2.);
    let clock = SourceClock::new(&region, &source, 96_000.).unwrap();
    let expected = [
        Taps::Exact(FRAMES - 1),
        Taps::Between(FRAMES - 1, 0.25),
        Taps::Between(FRAMES - 1, 0.75),
        Taps::Exact(FRAMES),
    ];
    for (i, taps) in expected.into_iter().enumerate() {
        region.edits.reverse = false;
        assert_eq!(clock.taps(&region, i as u64), taps);
        region.edits.reverse = true;
        assert_eq!(clock.taps(&region, 3 - i as u64), taps);
    }
}

#[test]
fn downsampling_can_straddle_a_decoded_block_in_either_direction() {
    let (source, mut region) = cut(96_000, (FRAMES - 1) as f64, 4.);
    let clock = SourceClock::new(&region, &source, 48_000.).unwrap();
    assert_eq!(clock.taps(&region, 0), Taps::Between(FRAMES - 1, 0.5));
    region.edits.reverse = true;
    assert_eq!(clock.taps(&region, 1), Taps::Between(FRAMES - 1, 0.5));
}

#[test]
fn page_and_partial_export_offsets_preserve_the_absolute_center_phase() {
    let first = 1_100_000_000usize;
    let length = 1_500_000_000usize;
    let (source, mut region) = cut(44_100, first as f64, length as f64);
    // 160 output frames advance exactly 147 source frames. Check a fresh
    // clock on each side of a page boundary and a late partial export.
    for offset in [1, 16_382, 16_384, 1_600_000_001] {
        let clock = SourceClock::new(&region, &source, 48_000.).unwrap();
        for at in offset..offset + 4 {
            let numerator = (2 * at + 1) * 147 - 160;
            let whole = (numerator / 320) as usize;
            let remainder = (numerator % 320) as f64;
            region.edits.reverse = false;
            let Taps::Between(left, phase) = clock.taps(&region, at) else {
                panic!("Expected a fractional forward center");
            };
            assert_eq!(left, first + whole);
            assert!((phase - remainder / 320.).abs() <= f64::EPSILON);
            region.edits.reverse = true;
            let Taps::Between(left, phase) = clock.taps(&region, at) else {
                panic!("Expected a fractional reverse center");
            };
            assert_eq!(left, first + length - 2 - whole);
            assert!((phase - (320. - remainder) / 320.).abs() <= f64::EPSILON);
        }
    }
}

#[test]
fn a_nonuniform_time_map_still_selects_the_absolute_source_center() {
    // Check the coordinate calculation independently of processing eligibility.
    let (source, mut region) = cut(32_768, 5., 8.);
    region.edits.warp.push(WarpPoint {
        id: "point".into(),
        seconds: 4. / 32_768.,
        source_seconds: 2. / 32_768.,
    });
    let clock = SourceClock::new(&region, &source, 32_768.).unwrap();
    assert_eq!(clock.taps(&region, 2), Taps::Between(5, 0.75));
    region.edits.reverse = true;
    assert_eq!(clock.taps(&region, 2), Taps::Between(11, 0.25));
}

#[test]
fn interpolation_keeps_a_small_weight_until_the_final_rounding() {
    let small = f32::EPSILON / 8.;
    assert_eq!(interpolate(1., 0., 1. - f64::from(small)), small);
    assert_eq!(interpolate(0., 1., f64::from(small)), small);
}
