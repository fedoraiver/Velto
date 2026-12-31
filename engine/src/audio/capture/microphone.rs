//! The OS grant is additional to Velto's session and connection checks.
//! An asynchronous answer never retains or resumes an arm request.
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

// AVAuthorizationStatus is an NSInteger.
const NOT_DETERMINED: isize = 0;
const RESTRICTED: isize = 1;
const DENIED: isize = 2;
const AUTHORIZED: isize = 3;

fn check_access(
    has_purpose: bool,
    status: impl FnOnce() -> isize,
    pending: &AtomicBool,
    request: impl FnOnce(),
) -> Result<(), String> {
    if !has_purpose {
        return Err(
            "This build lacks NSMicrophoneUsageDescription. Audio input cannot open.".into(),
        );
    }
    match status() {
        AUTHORIZED => Ok(()),
        NOT_DETERMINED => {
            if !pending.swap(true, Ordering::AcqRel) {
                request();
            }
            Err("Respond to the macOS microphone permission request, then arm the input again.".into())
        }
        RESTRICTED => Err("Microphone access is restricted on this Mac.".into()),
        DENIED => Err("Allow microphone access in System Settings > Privacy & Security > Microphone, then arm the input again.".into()),
        _ => Err("Cannot verify macOS microphone access.".into()),
    }
}

pub(super) fn revoked(
    last: &Cell<Instant>,
    now: Instant,
    authorized: impl FnOnce() -> bool,
) -> bool {
    if now.duration_since(last.get()) < Duration::from_secs(1) {
        return false;
    }
    last.set(now);
    !authorized()
}

#[cfg(target_os = "macos")]
pub(super) mod system {
    use super::*;
    use objc2::{class, msg_send, rc::autoreleasepool, runtime::Bool};
    use objc2_foundation::{NSBundle, NSString, ns_string};

    #[link(name = "AVFoundation", kind = "framework")]
    unsafe extern "C" {
        static AVMediaTypeAudio: &'static NSString;
    }

    static PENDING: AtomicBool = AtomicBool::new(false);
    block2::global_block! {
        static ANSWER = |_granted: Bool| {
            PENDING.store(false, Ordering::Release);
        };
    }

    fn status() -> isize {
        // SAFETY: AVFoundation supplies the immutable audio media type and
        // this class method returns an AVAuthorizationStatus for it.
        unsafe {
            msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio]
        }
    }

    pub(in crate::audio::capture) fn authorized() -> bool {
        autoreleasepool(|_| status() == AUTHORIZED)
    }

    pub(in crate::audio::capture) fn authorize() -> Result<(), String> {
        autoreleasepool(|_| {
            let has_purpose = NSBundle::mainBundle()
                .objectForInfoDictionaryKey(ns_string!("NSMicrophoneUsageDescription"))
                .and_then(|value| value.downcast::<NSString>().ok())
                .is_some_and(|text| !text.to_string().trim().is_empty());
            check_access(has_purpose, status, &PENDING, || {
                // SAFETY: +requestAccessForMediaType:completionHandler: takes
                // an NSString and a void (^)(BOOL). The block has static
                // lifetime and touches only the process-wide pending flag.
                let _: () = unsafe {
                    msg_send![class!(AVCaptureDevice),
                        requestAccessForMediaType: AVMediaTypeAudio,
                        completionHandler: &*ANSWER]
                };
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coreaudio_only_an_explicit_retry_can_open_after_the_prompt() {
        let pending = AtomicBool::new(false);
        let mut prompts = 0;
        for _ in 0..2 {
            assert!(check_access(true, || NOT_DETERMINED, &pending, || prompts += 1).is_err());
        }
        assert_eq!(prompts, 1);
        pending.store(false, Ordering::Release);
        assert!(check_access(true, || AUTHORIZED, &pending, || panic!()).is_ok());
        assert!(check_access(true, || DENIED, &pending, || panic!()).is_err());
    }

    #[test]
    fn coreaudio_never_prompts_for_restricted_denied_unknown_or_missing_purpose() {
        let pending = AtomicBool::new(false);
        for status in [RESTRICTED, DENIED, -1, 4] {
            assert!(check_access(true, || status, &pending, || panic!()).is_err());
        }
        assert!(check_access(false, || panic!(), &pending, || panic!()).is_err());
        assert!(!pending.load(Ordering::Acquire));
    }

    #[test]
    fn coreaudio_detects_revocation_without_requesting_access_again() {
        let start = Instant::now();
        let last = Cell::new(start);
        assert!(!revoked(&last, start, || panic!()));
        assert!(!revoked(&last, start + Duration::from_secs(1), || true));
        assert!(!revoked(
            &last,
            start + Duration::from_millis(1500),
            || panic!()
        ));
        assert!(revoked(&last, start + Duration::from_secs(2), || false));
    }
}
