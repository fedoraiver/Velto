//! Only the worker knows which native control was hit. One generation
//! publishes a coalesced wake request, never a key, position or HWND.
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(any(
    test,
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum EditorActivity {
    #[default]
    Idle,
    Renew,
    Press,
}

#[repr(transparent)]
#[derive(Default)]
pub(super) struct Signal(AtomicU64);

impl Signal {
    #[cfg(any(
        test,
        all(windows, target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64")
    ))]
    pub(super) fn publish(&self, activity: EditorActivity) {
        if activity != EditorActivity::Idle {
            // A release in the same control tick must not erase a short tap.
            self.0.fetch_max(activity as u64, Ordering::Release);
        }
    }

    pub(super) fn take(&self) -> EditorActivity {
        if self.0.load(Ordering::Relaxed) == 0 {
            return EditorActivity::Idle;
        }
        match self.0.swap(0, Ordering::Acquire) {
            1 => EditorActivity::Renew,
            2 => EditorActivity::Press,
            _ => EditorActivity::Idle,
        }
    }
}

#[cfg(any(
    test,
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
#[derive(Clone, Copy, Default)]
pub(super) struct Pointer {
    pending: EditorActivity,
    held: Option<(Instant, Instant)>,
}

#[cfg(any(
    test,
    all(windows, target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]
impl Pointer {
    pub(super) fn button(&mut self, now: Instant, hit: bool, down: bool) {
        if down && hit {
            self.pending = EditorActivity::Press;
            self.held = Some((now, now));
        } else if self.held.take().is_some() {
            self.pending = self.pending.max(EditorActivity::Renew);
        }
    }

    pub(super) fn poll(&mut self, now: Instant, captured: bool) -> EditorActivity {
        if let Some((start, last)) = self.held {
            if !captured || now.duration_since(start) >= Duration::from_secs(30) {
                self.held = None;
            } else if now.duration_since(last) >= Duration::from_millis(250) {
                self.held = Some((start, now));
                self.pending = self.pending.max(EditorActivity::Renew);
            }
        }
        std::mem::take(&mut self.pending)
    }

    pub(super) fn held(&self) -> bool {
        self.held.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::{EditorActivity::*, *};

    #[test]
    fn only_an_editor_press_can_start_a_preview_and_quick_taps_survive() {
        let now = Instant::now();
        let mut pointer = Pointer::default();
        let signal = Signal::default();
        for (hit, down) in [(false, true), (true, false)] {
            pointer.button(now, hit, down);
            assert_eq!(pointer.poll(now, true), Idle);
        }
        pointer.button(now, true, true);
        pointer.button(now, true, false);
        assert!(!pointer.held());
        signal.publish(pointer.poll(now, false));
        signal.publish(Renew);
        assert_eq!(signal.take(), Press);
        assert_eq!(signal.take(), Idle);
        signal.0.store(u64::MAX, Ordering::Relaxed);
        assert_eq!(signal.take(), Idle);
    }

    #[test]
    fn captured_press_renews_until_release_capture_loss_or_deadline() {
        let now = Instant::now();
        let mut pointer = Pointer::default();
        for end in ["release", "capture loss", "timeout"] {
            pointer.button(now, true, true);
            assert_eq!(pointer.poll(now, true), Press);
            assert_eq!(pointer.poll(now + Duration::from_millis(249), true), Idle);
            assert_eq!(pointer.poll(now + Duration::from_millis(250), true), Renew);
            match end {
                "release" => {
                    pointer.button(now + Duration::from_secs(1), false, false);
                    assert_eq!(pointer.poll(now + Duration::from_secs(1), true), Renew);
                }
                "capture loss" => {
                    assert_eq!(pointer.poll(now + Duration::from_secs(1), false), Idle)
                }
                _ => assert_eq!(pointer.poll(now + Duration::from_secs(30), true), Idle),
            }
            assert!(!pointer.held());
            assert_eq!(pointer.poll(now + Duration::from_secs(32), true), Idle);
        }
    }
}
