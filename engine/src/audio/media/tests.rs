//! Metadata and opaque byte markers only. No worker, graph or audio device.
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
