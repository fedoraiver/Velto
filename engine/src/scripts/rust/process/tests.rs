//! In-memory transport and temporary file checks. No child process is started.
use super::{CHUNK, MAX_IMAGE, MAX_REPLY, MAX_REQUEST, exchange, run, validate_sizes, verify};
use std::cell::Cell;
use std::io::{self, Read, Write};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[test]
fn rejects_cancelled_expired_and_invalid_inputs_before_staging() {
    assert_eq!(
        run(&[], &[], &AtomicBool::new(true), Instant::now()).unwrap_err(),
        "Script cancelled."
    );
    assert_eq!(
        run(&[], &[], &AtomicBool::new(false), Instant::now()).unwrap_err(),
        "Script timed out."
    );
    assert!(validate_sizes(MAX_IMAGE, MAX_REQUEST).is_ok());
    assert!(validate_sizes(0, 1).is_err());
    assert!(validate_sizes(1, 0).is_err());
    assert!(
        validate_sizes(MAX_IMAGE + 1, 1)
            .unwrap_err()
            .contains("64 MiB")
    );
    assert!(
        validate_sizes(1, MAX_REQUEST + 1)
            .unwrap_err()
            .contains("32 MiB")
    );
}

#[test]
fn staged_bytes_must_match_the_whole_reviewed_image() {
    let image = vec![0x5a; CHUNK + 1];
    verify(image.as_slice(), &image, || Ok(())).unwrap();
    assert!(verify(&image[..CHUNK], &image, || Ok(())).is_err());
    assert!(verify(image.as_slice(), &image[..CHUNK], || Ok(())).is_err());
    let mut changed = image.clone();
    changed[CHUNK] ^= 1;
    assert!(verify(changed.as_slice(), &image, || Ok(())).is_err());
}

fn decode(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut polls = 0;
    exchange(
        io::sink(),
        bytes,
        b"{}",
        || {
            polls += 1;
            assert!(polls < 32);
            Ok(polls > 2)
        },
        || Ok(()),
    )
}

#[test]
fn accepts_one_bounded_frame_and_leaves_envelope_validation_to_the_caller() {
    let mut bytes = (MAX_REPLY as u32).to_le_bytes().to_vec();
    bytes.resize(MAX_REPLY + 4, 0xff);
    assert_eq!(decode(&bytes).unwrap(), &bytes[4..]);
    for size in [0, MAX_REPLY as u32 + 1, u32::MAX] {
        let error = decode(&size.to_le_bytes()).unwrap_err();
        assert!(error.to_string().contains("1 MiB"));
    }
}

#[test]
fn requires_full_header_body_and_eof_without_a_second_frame() {
    let frame = b"\x02\0\0\0{}";
    for n in 0..frame.len() {
        let error = decode(&frame[..n]).unwrap_err();
        assert!(error.to_string().contains("Truncated"));
    }
    for suffix in [&b"\n"[..], &frame[..]] {
        let error = decode(&[&frame[..], suffix].concat()).unwrap_err();
        assert!(error.to_string().contains("trailing"));
    }
}

struct ShortWriter<'a> {
    bytes: &'a mut Vec<u8>,
    closed: &'a Cell<bool>,
}

impl Write for ShortWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        assert!(bytes.len() <= CHUNK);
        let n = bytes.len().min(3);
        self.bytes.extend_from_slice(&bytes[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for ShortWriter<'_> {
    fn drop(&mut self) {
        self.closed.set(true);
    }
}

struct Fragmented<'a>(&'a [u8]);

impl Read for Fragmented<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.0.read(&mut bytes[..1])
    }
}

#[test]
fn partial_transfers_preserve_raw_bytes_and_close_stdin_before_exit() {
    let request = vec![0x80; CHUNK + 1];
    let mut written = Vec::new();
    let closed = Cell::new(false);
    let mut polls = 0;
    let reply = exchange(
        ShortWriter {
            bytes: &mut written,
            closed: &closed,
        },
        Fragmented(b"\x02\0\0\0{}"),
        &request,
        || {
            polls += 1;
            assert!(polls < CHUNK);
            Ok(closed.get())
        },
        || Ok(()),
    )
    .unwrap();
    assert_eq!(reply, b"{}");
    assert_eq!(&written[..4], &[1, 0, 1, 0]);
    assert_eq!(&written[4..], &request);
}

struct OpenPipe;

impl Read for OpenPipe {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }
}

impl Write for OpenPipe {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn blocked_input_does_not_prevent_cancellation_or_output_limits() {
    let polls = Cell::new(0);
    let error = exchange(
        OpenPipe,
        OpenPipe,
        b"{}",
        || Ok(false),
        || {
            polls.set(polls.get() + 1);
            if polls.get() == 2 {
                Err(io::Error::other("Script cancelled."))
            } else {
                Ok(())
            }
        },
    )
    .unwrap_err();
    assert_eq!(error.to_string(), "Script cancelled.");
    let error = exchange(
        OpenPipe,
        &b"\xff\xff\xff\xff"[..],
        b"{}",
        || Ok(false),
        || Ok(()),
    )
    .unwrap_err();
    assert!(error.to_string().contains("1 MiB"));
}

#[test]
fn a_valid_reply_needs_successful_exit_and_no_inherited_stdout_writer() {
    let mut polls = 0;
    let error = exchange(
        io::sink(),
        &b"\x02\0\0\0{}"[..],
        b"{}",
        || {
            polls += 1;
            if polls == 4 {
                Err(io::Error::other("Exited with status 7."))
            } else {
                Ok(false)
            }
        },
        || Ok(()),
    )
    .unwrap_err();
    assert!(error.to_string().contains("status 7"));

    let mut polls = 0;
    let error = exchange(
        io::sink(),
        (&b"\x02\0\0\0{}"[..]).chain(OpenPipe),
        b"{}",
        || {
            polls += 1;
            assert!(polls < 5);
            Ok(polls > 2)
        },
        || Ok(()),
    )
    .unwrap_err();
    assert!(error.to_string().contains("remained open"));
}

#[test]
fn cancellation_or_deadline_at_exit_discards_even_a_complete_reply() {
    for reason in ["Script cancelled.", "Script timed out."] {
        let mut polls = 0;
        let stopped = Cell::new(false);
        let error = exchange(
            io::sink(),
            &b"\x02\0\0\0{}"[..],
            b"{}",
            || {
                polls += 1;
                stopped.set(polls == 3);
                Ok(stopped.get())
            },
            || {
                if stopped.get() {
                    Err(io::Error::other(reason))
                } else {
                    Ok(())
                }
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), reason);
    }
}

#[cfg(all(windows, target_arch = "x86_64"))]
#[test]
fn cleanup_retries_a_locked_image_only_within_the_remaining_budget() {
    use super::platform::retry_image_removal;
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Duration;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("extension.exe");
    std::fs::write(&path, b"fixture").unwrap();
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(&path)
        .unwrap();

    let mut lock = Some(lock);
    let mut attempts = 0;
    retry_image_removal(Instant::now(), || {
        attempts += 1;
        assert_eq!(attempts, 1);
        std::fs::remove_file(&path)
    });
    assert!(path.exists());
    retry_image_removal(Instant::now() + Duration::from_secs(1), || {
        let result = std::fs::remove_file(&path);
        if let Some(handle) = lock.take() {
            assert!(result.is_err());
            drop(handle);
        }
        result
    });
    assert!(!path.exists());
    dir.close().unwrap();
}
