//! Metadata and opaque byte markers only. No device or rendered samples.
use super::*;
use crate::media::access::{MAX_BYTES, PAGE_BYTES};

fn declaration() -> Source {
    Source {
        id: "take".into(),
        path: "marker.wav".into(),
        frames: None,
        sample_rate: None,
        duration_seconds: None,
        line: 0,
    }
}

#[test]
fn streamed_media_large_layout_reads_only_headers_and_checks_the_last_chunk() {
    // A virtual RIFF data chunk, with no sample payload or large allocation.
    let size = MAX_BYTES as u32 + 4;
    let mut header = Vec::from(*b"RIFF");
    header.extend((size + 36).to_le_bytes());
    header.extend(b"WAVEfmt ");
    header.extend(16u32.to_le_bytes());
    header.extend(1u16.to_le_bytes());
    header.extend(2u16.to_le_bytes());
    header.extend(48000u32.to_le_bytes());
    header.extend(192000u32.to_le_bytes());
    header.extend(4u16.to_le_bytes());
    header.extend(16u16.to_le_bytes());
    header.extend(b"data");
    header.extend(size.to_le_bytes());
    let len = u64::from(size) + 44;
    let parse = |len, source: &Source| {
        decode::Layout::read(len, source, |at, out| {
            let start = at as usize;
            out.copy_from_slice(&header[start..start + out.len()]);
            Ok(())
        })
    };
    let mut source = declaration();
    let layout = parse(len, &source).unwrap();
    assert_eq!(
        (layout.start, layout.rate(), layout.stride()),
        (44, 48000, 4)
    );
    assert_eq!(layout.frames, size as usize / 4);
    assert!(parse(len - 1, &source).is_err());
    source.frames = Some(1);
    assert!(parse(len, &source).is_err());
}

#[test]
fn streamed_media_aiff_layout_accounts_for_sound_offset_and_odd_padding() {
    let mut header = Vec::from(*b"FORM");
    header.extend(50u32.to_be_bytes());
    header.extend(b"AIFFCOMM");
    header.extend(18u32.to_be_bytes());
    header.extend(1u16.to_be_bytes());
    header.extend(1u32.to_be_bytes());
    header.extend(16u16.to_be_bytes());
    header.extend(16398u16.to_be_bytes());
    header.extend((48000u64 << 48).to_be_bytes());
    header.extend(b"SSND");
    header.extend(11u32.to_be_bytes());
    header.extend(1u32.to_be_bytes());
    let read = |header: &[u8]| {
        decode::Layout::read(58, &declaration(), |at, out| {
            let start = at as usize;
            out.copy_from_slice(&header[start..start + out.len()]);
            Ok(())
        })
    };
    let layout = read(&header).unwrap();
    assert_eq!((layout.start, layout.frames, layout.rate()), (55, 1, 48000));
    header[49] = 4;
    assert!(read(&header).is_err());
}

#[test]
fn streamed_media_marker_ranges_cross_verified_pages_in_both_directions() {
    let mut marker = vec![b'a'; PAGE_BYTES];
    marker.extend(b"tail");
    let len = marker.len() as u64;
    let (pages, _) = Pages::copy(marker.as_slice(), len, len).unwrap();
    let mut reader = storage::Bytes::default();
    let mut out = [0; 4];
    for (at, expected) in [
        (len - 4, b"tail"),
        (len - 6, b"aata"),
        (0, b"aaaa"),
        (len - 5, b"atai"),
    ] {
        reader.read(&pages, at, &mut out).unwrap();
        assert_eq!(&out, expected);
    }
    assert!(reader.read(&pages, len - 3, &mut out).is_err());
    assert!(reader.read(&pages, u64::MAX, &mut out).is_err());
}

#[test]
fn streamed_media_export_freezes_load_identity_beyond_the_resident_plan_limit() {
    let project = crate::format::parse(
        r#"velto 1
title "Metadata"
tempo 120
meter 4/4
bars 256
media take "marker.wav" frames 24000000 48000
track a "A"
  media_clip first 1:1 take 0 400
end
track b "B"
  media_clip second 1:1 take 0 400
end
finish"#,
    )
    .unwrap();
    let route = project.routing().unwrap();
    let source = project.media[0].clone();
    let mut pool = Pool::default();
    let range = 0..400 * 48000u64;
    assert!(range.end < PLAN_FRAMES && 2 * range.end > PLAN_FRAMES);
    assert!(
        pool.freeze(&project, &route, 48000., range.clone())
            .is_err()
    );
    let mut original = Loaded::metadata(source.clone(), false);
    Arc::get_mut(&mut original).unwrap().fingerprint = "a".repeat(64);
    pool.install(original.clone());
    let job = pool
        .freeze(&project, &route, 48000., range.clone())
        .unwrap();
    assert_eq!(job.0.len(), 1);
    pool.unload("take");
    let mut replacement = Loaded::metadata(source, false);
    Arc::get_mut(&mut replacement).unwrap().fingerprint = "b".repeat(64);
    pool.install(replacement);
    let next = pool.freeze(&project, &route, 48000., range).unwrap();
    assert!(Arc::ptr_eq(&job.0["take"], &original));
    assert_ne!(job.0["take"].fingerprint, next.0["take"].fingerprint);
    assert!(job.0["take"].reader().peak(0..1).is_err());
}

// The first clip is far beyond the primed window. The producer can fill
// empty pages and park without opening a file or processing any samples.
fn long_project() -> (Project, Pool) {
    let project = crate::format::parse(
        r#"velto 1
title "Page ownership"
tempo 120
meter 4/4
bars 1024
media take "marker.wav" frames 38400000 48000
track a "A"
  media_clip late 100:1 take 0 800
end
finish"#,
    )
    .unwrap();
    let mut pool = Pool::default();
    pool.install_metadata(project.media[0].clone());
    (project, pool)
}

#[test]
fn streamed_media_full_loop_seek_to_rounded_end_has_no_input_window() {
    let (project, mut pool) = long_project();
    let end = project.beats();
    for beat in [end, end - 0.25 / 24000.] {
        let state = crate::model::Status {
            playing: true,
            looping: true,
            beat,
            ..Default::default()
        };
        let plan = super::super::Playback::routed(
            &project,
            &state,
            48000.,
            project.routing().unwrap(),
            None,
            Input::Preview(&mut pool),
        )
        .unwrap();
        assert_eq!(plan.frame, plan.length);
        assert!(!plan.playing);
        assert!(!plan.media_stream.enabled());
        assert!(plan.media_warning.is_none());
    }
}

#[test]
fn streamed_media_replaced_plans_release_sources_without_another_edit() {
    use std::time::{Duration, Instant};
    for adopted in [false, true] {
        let (project, mut pool) = long_project();
        let source = Arc::downgrade(&pool.current.0["take"]);
        let (mut audio, mut device) = super::super::Audio::pair(48000.);
        let state = crate::model::Status {
            playing: true,
            ..Default::default()
        };
        let hosts = Default::default();
        audio
            .update_hosted(&project, &state, &hosts, &mut pool, None)
            .unwrap();
        if adopted {
            assert!(device.adopt_plan());
            assert!(!device.adopt_plan());
        }
        audio
            .update_hosted(&project, &Default::default(), &hosts, &mut pool, None)
            .unwrap();
        pool.unload("take");
        if adopted {
            assert!(source.upgrade().is_some());
        }
        assert!(device.adopt_plan());
        let deadline = Instant::now() + Duration::from_secs(2);
        while source.strong_count() != 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(source.strong_count(), 0, "adopted = {adopted}");
        assert!(audio.media_monitor.error().is_none());
    }
}

#[test]
fn streamed_media_empty_lead_in_recycles_a_bounded_window_across_seeks() {
    let (project, mut pool) = long_project();
    let routing = project.routing().unwrap();
    let range = 0..project.frame_at(project.beats(), 48000.);
    let mut compile = |frame| {
        Input::Preview(&mut pool)
            .compile(&project, &routing, 48000., range.clone(), frame, true, None)
            .unwrap()
    };
    let first = compile(0);
    assert!(first.stream.enabled());
    let second = compile(9 * 16384);
    assert!(second.stream.enabled());
    // Move the owner across several windows without requesting any audio.
    for i in 9..25 {
        let at = i * 16384;
        second.stream.prime(at).unwrap();
        assert!(second.stream.ready(at, 128));
        second.stream.consumed(at, 128);
    }
    assert!(first.stream.ready(0, 128));
    assert!(first.stream.check().is_ok());
    assert!(second.stream.check().is_ok());
}
