//! Raw metadata and synthetic private frames. No module or process is opened.
use super::*;
use crate::plugins::host::Info;

fn response(ara: Option<Reply>) -> Response {
    Response {
        ara,
        capture_error: None,
        editor_error: None,
        release_error: None,
        placement_failures: vec![],
        mapped: None,
        infos: vec![Info::default()],
        accepted: true,
        gesture: None,
    }
}

#[test]
fn ara_archive_calls_are_exclusive_to_live_documents() {
    let request = Call::Archive { checkpoint: false };
    assert!(check_call(true, false, &request).is_ok());
    assert!(check_call(true, true, &request).is_err());
    assert!(check_call(false, false, &request).is_err());
    assert!(check_call(true, false, &Call::Capture(0)).is_err());
    assert!(check_call(false, false, &Call::Capture(0)).is_ok());
    let mut bound = response(Some(Reply::Bound));
    assert!(read_reply(&mut io::empty(), &request, &mut bound).is_err());
    assert!(read_reply(&mut io::empty(), &Call::Idle(None), &mut bound).is_err());
    let mut missing = response(None);
    assert!(read_reply(&mut io::empty(), &request, &mut missing).is_err());
}

#[test]
fn ara_archive_frames_bound_the_payload_and_reject_corruption_or_extra_state() {
    let bytes = b"opaque document";
    let request = Call::Archive { checkpoint: false };
    let mut frame = Vec::new();
    let reply = response(Some(Reply::saved(bytes.to_vec())));
    super::super::write_frame(&mut frame, &reply).unwrap();
    assert!(!frame.windows(bytes.len()).any(|w| w == bytes));
    let mut decoded: Response = super::super::read_frame(&mut frame.as_slice()).unwrap();
    let mut raw = &bytes[..];
    read_reply(&mut raw, &request, &mut decoded).unwrap();
    assert!(raw.is_empty());
    let Some(Reply::Saved {
        bytes: received, ..
    }) = decoded.ara
    else {
        panic!("Missing archive bytes")
    };
    assert_eq!(received.as_slice(), bytes);
    for size in [0, ARCHIVE_LIMIT + 1, u32::MAX] {
        let mut raw = &bytes[..];
        assert!(read_bytes(&mut raw, size).is_err());
        assert_eq!(raw.len(), bytes.len());
    }
    let mut invalid = response(Some(Reply::saved(bytes.to_vec())));
    invalid.capture_error = Some((0, "foreign capture".into()));
    let mut raw = &bytes[..];
    assert!(read_reply(&mut raw, &request, &mut invalid).is_err());
    assert_eq!(raw.len(), bytes.len());
    invalid.capture_error = None;
    assert!(read_reply(&mut &bytes[1..], &request, &mut invalid).is_err());
    let mut changed = *bytes;
    changed[0] ^= 1;
    assert!(read_reply(&mut &changed[..], &request, &mut invalid).is_err());
    invalid.infos[0].history = true;
    let checkpoint = Call::Archive { checkpoint: true };
    assert!(read_reply(&mut &bytes[..], &checkpoint, &mut invalid).is_err());
    assert!(read_reply(&mut &bytes[..], &Call::Idle(None), &mut invalid).is_err());
}

#[test]
fn ara_refusals_require_a_bounded_diagnostic_and_no_success_flag() {
    let request = Call::Archive { checkpoint: true };
    let mut refused = response(Some(Reply::Refused("Retry later.".into())));
    assert!(read_reply(&mut io::empty(), &request, &mut refused).is_err());
    refused.accepted = false;
    read_reply(&mut io::empty(), &request, &mut refused).unwrap();
    for detail in [String::new(), "x".repeat(1025), "line\nbreak".into()] {
        refused.ara = Some(Reply::Refused(detail));
        assert!(read_reply(&mut io::empty(), &request, &mut refused).is_err());
    }
}
