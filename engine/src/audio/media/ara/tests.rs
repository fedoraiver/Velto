//! Synthetic signed zero distinguishes frames and channels without sound.
use super::*;
use crate::media::access::Pages;
use std::io::{Seek, SeekFrom};

const COUNT: usize = FRAMES * 2 + 3;

fn marker(frame: usize, channel: usize, inverted: bool) -> f32 {
    if ((frame.count_ones() as usize + channel) % 2 == 0) ^ inverted {
        -0.
    } else {
        0.
    }
}

fn install(pool: &mut Pool, channels: u16, paged: bool, inverted: bool) -> Source {
    let declared = Declaration {
        id: "take".into(),
        path: "never-opened.wav".into(),
        frames: None,
        sample_rate: None,
        duration_seconds: None,
        line: 0,
    };
    let stride = channels * 4;
    let len = COUNT as u32 * u32::from(stride);
    let mut bytes = Vec::from(*b"RIFF");
    bytes.extend((36 + len).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(3u16.to_le_bytes());
    bytes.extend(channels.to_le_bytes());
    bytes.extend(48000u32.to_le_bytes());
    bytes.extend((48000 * u32::from(stride)).to_le_bytes());
    bytes.extend(stride.to_le_bytes());
    bytes.extend(32u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(len.to_le_bytes());
    for frame in 0..COUNT {
        for channel in 0..channels {
            bytes.extend(marker(frame, channel as usize, inverted).to_le_bytes());
        }
    }
    let loaded = if paged {
        let (pages, fingerprint) =
            Pages::copy(&bytes[..], bytes.len() as u64, SNAPSHOT_BYTES).unwrap();
        Loaded::paged(declared.clone(), pages, fingerprint).unwrap()
    } else {
        Loaded::from_freeze(declared.clone(), &bytes).unwrap()
    };
    pool.install(loaded);
    pool.ara_source(&declared).unwrap()
}

fn open(snapshot: &Snapshot, info: &Info) -> Result<Reader, String> {
    Reader::checked(snapshot.file.try_clone().unwrap(), info, snapshot.seal)
}

fn check(reader: &Reader, start: usize, count: usize, channels: usize, inverted: bool) {
    let mut out = vec![f32::NAN; count * channels];
    reader.read(start as i64, count as i64, &mut out).unwrap();
    for (i, sample) in out.iter().enumerate() {
        assert_eq!(
            sample.to_bits(),
            marker(start + i / channels, i % channels, inverted).to_bits()
        );
    }
}

#[test]
fn ara_source_native_channels_and_absolute_frames_survive_both_load_modes() {
    for channels in [1, 2] {
        for paged in [false, true] {
            let source = install(&mut Pool::default(), channels, paged, false);
            let info = source.info();
            assert_eq!(info.channels, u32::from(channels));
            assert_eq!(info.source_rate, 48000.);
            assert_eq!(info.source_frames, COUNT as i64);
            assert!(
                !serde_json::to_string(info)
                    .unwrap()
                    .contains("never-opened")
            );
            let snapshot = source.snapshot(&AtomicBool::new(false)).unwrap();
            let reader = open(&snapshot, info).unwrap();
            for (start, count) in [(COUNT - 4, 4), (0, 1), (FRAMES - 1, 4096), (9, 42)] {
                check(&reader, start, count, channels as usize, false);
            }
        }
    }
}

#[test]
fn ara_source_rejects_forged_metadata_ranges_and_unbounded_allocations() {
    let source = install(&mut Pool::default(), 2, false, false);
    let snapshot = source.snapshot(&AtomicBool::new(false)).unwrap();
    let info = source.info();
    let changes: [fn(&mut Info); 10] = [
        |v: &mut Info| v.generation += 1,
        |v: &mut Info| v.source_frames = i64::MAX,
        |v: &mut Info| v.source_frames = -1,
        |v: &mut Info| v.source_frames -= 1,
        |v: &mut Info| v.channels = 0,
        |v: &mut Info| v.channels = 3,
        |v: &mut Info| v.source_rate = f64::NAN,
        |v: &mut Info| v.source_rate = 44100.,
        |v: &mut Info| v.fingerprint = "f".repeat(64),
        |v: &mut Info| v.media_id = "other".into(),
    ];
    for change in changes {
        let mut forged = info.clone();
        change(&mut forged);
        assert!(open(&snapshot, &forged).is_err());
    }
    assert!(Reservation::new(SNAPSHOT_BYTES + 1).is_err());
    let reader = open(&snapshot, info).unwrap();
    for (start, count, size) in [
        (-1, 1, 2),
        (0, 0, 0),
        (0, -1, 0),
        (0, 4097, 8194),
        (0, 1, 1),
        (0, 1, 3),
        (COUNT as i64 - 1, 2, 4),
        (i64::MAX, 1, 2),
        (1, i64::MAX, 0),
    ] {
        let mut out = vec![f32::NAN; size];
        assert!(reader.read(start, count, &mut out).is_err());
        assert!(out.iter().all(|x| x.is_nan()));
    }
}

#[test]
fn ara_source_rejects_replaced_loads_and_mismatched_snapshot_indices() {
    let mut pool = Pool::default();
    let source = install(&mut pool, 1, true, false);
    let mut changed = source.loaded.declared.clone();
    changed.path = "changed.wav".into();
    assert!(pool.ara_source(&changed).is_err());
    let active = AtomicBool::new(false);
    let first = source.snapshot(&active).unwrap();
    let second = source.snapshot(&active).unwrap();
    assert!(Reader::checked(first.file.try_clone().unwrap(), source.info(), second.seal).is_err());
    assert!(source.is_current(&pool));
    pool.unload("take");
    assert!(!source.is_current(&pool));
    assert!(pool.ara_source(&source.loaded.declared).is_err());
    let same = install(&mut pool, 1, true, false);
    assert_eq!(same.info().fingerprint, source.info().fingerprint);
    assert!(!source.is_current(&pool));
    assert!(open(&first, same.info()).is_err());
    let mut another_pool = Pool::default();
    let other = install(&mut another_pool, 1, true, false);
    assert_eq!(other.info(), source.info());
    assert!(!source.is_current(&another_pool));
    // Unloading detaches the session, but teardown may still read this copy.
    let reader = open(&first, source.info()).unwrap();
    drop(source);
    drop(first);
    check(&reader, COUNT - 1, 1, 1, false);
}

#[test]
fn ara_source_truncation_and_second_block_corruption_leave_output_untouched() {
    let source = install(&mut Pool::default(), 1, true, false);
    let snapshot = source.snapshot(&AtomicBool::new(false)).unwrap();
    // Corrupt a separate writable copy. The Mac snapshot is already read-only.
    let mut file = tempfile::tempfile().unwrap();
    let mut original = snapshot.file.try_clone().unwrap();
    original.rewind().unwrap();
    io::copy(&mut original, &mut file).unwrap();
    let reader = Reader::checked(file.try_clone().unwrap(), source.info(), snapshot.seal).unwrap();
    file.seek(SeekFrom::Start((FRAMES * 4) as u64)).unwrap();
    file.write_all(&[1]).unwrap();
    let mut out = [f32::NAN; 2];
    assert!(reader.read(FRAMES as i64 - 1, 2, &mut out).is_err());
    assert!(out.iter().all(|x| x.is_nan()));
    check(&reader, 0, 1, 1, false);
    file.set_len((COUNT * 4 - 1) as u64).unwrap();
    assert!(reader.read(COUNT as i64 - 2, 2, &mut out).is_err());
    assert!(out.iter().all(|x| x.is_nan()));
    assert!(Reader::checked(file, source.info(), snapshot.seal).is_err());
}

#[test]
fn ara_source_concurrent_reads_and_cancellation_are_local_to_one_generation() {
    let mut pool = Pool::default();
    let first = install(&mut pool, 2, false, false);
    let second = install(&mut pool, 2, true, true);
    let active = AtomicBool::new(false);
    assert!(first.snapshot(&AtomicBool::new(true)).is_err());
    let old = first.snapshot(&active).unwrap();
    let new = second.snapshot(&active).unwrap();
    let a = open(&old, first.info()).unwrap();
    let b = open(&new, second.info()).unwrap();
    std::thread::scope(|scope| {
        for start in [0, FRAMES - 1, COUNT - 4096] {
            let (a, b) = (&a, &b);
            scope.spawn(move || {
                check(a, start, 4096, 2, false);
                check(b, start, 4096, 2, true);
            });
        }
    });
    a.cancel();
    let mut out = [f32::NAN; 2];
    assert!(a.read(0, 1, &mut out).is_err());
    assert!(out.iter().all(|x| x.is_nan()));
    check(&b, 0, 1, 2, true);
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn ara_source_private_child_receives_only_read_access() {
    use std::process::{Command, Stdio};
    let source = install(&mut Pool::default(), 2, true, false);
    let snapshot = source.snapshot(&AtomicBool::new(false)).unwrap();
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "audio::media::ara::reader::ara_source_child",
            "--ignored",
            "--nocapture",
        ])
        .env("VELTO_TEST_ARA_SOURCE", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let transfer = snapshot.handoff(&child).unwrap();
    assert!(snapshot.handoff(&child).is_err());
    serde_json::to_writer(child.stdin.take().unwrap(), &(source.info(), transfer)).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    assert!(String::from_utf8_lossy(&result.stdout).contains("ARA read-only handoff verified"));
}
