//! Framework-independent control of a native editor and its read-only preview.
//! One shared presentation per authenticated editor lifetime and pixel extent.
//! Only the window owner manipulates native resources. The compositor owns
//! the layout grant. The audio thread is never involved.
mod geometry;
pub use geometry::{FramePixels, Viewport};
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod win32;

use std::sync::atomic::{
    AtomicU32,
    Ordering::{AcqRel, Acquire},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Native,
    Texture,
}

const BOUND: u32 = 1;
const GRANT: u32 = 2;
const IMAGE: u32 = 4;
const VISIBLE: u32 = 8;

/// Zero-initialized in the stream's private shared memory. This word is
/// independent of the GPU producer fence. Reading or retiring a texture
/// can never give the window permission to cover a different rectangle.
#[derive(Default)]
#[repr(transparent)]
pub struct Presentation(AtomicU32);

impl Presentation {
    pub fn bind(&self) -> bool {
        self.0.compare_exchange(0, BOUND, AcqRel, Acquire).is_ok()
    }

    pub fn bound(&self) -> bool {
        self.0.load(Acquire) & BOUND != 0
    }

    /// Called after final layout. Revoke *before* queuing any placement
    /// change. Only an image actually submitted for this stream can be used.
    pub fn layout(&self, confirmed: bool, has_image: bool) {
        let _ = self.0.try_update(AcqRel, Acquire, |old| {
            if old & BOUND == 0 {
                return None;
            }
            let grant = if confirmed {
                GRANT | (old & VISIBLE)
            } else {
                0
            };
            Some(BOUND | grant | if has_image { IMAGE } else { 0 })
        });
    }

    pub fn permitted(&self) -> bool {
        self.0.load(Acquire) & GRANT != 0
    }

    /// Called only after validating the real window, clip and stacking.
    /// A simultaneous layout revocation always wins.
    pub fn presented(&self, visible: bool) -> bool {
        if !visible {
            self.0.fetch_and(!VISIBLE, AcqRel);
            return true;
        }
        self.0
            .try_update(AcqRel, Acquire, |old| {
                (old & GRANT != 0).then_some(old | VISIBLE)
            })
            .is_ok()
    }

    pub fn mode(&self) -> Mode {
        if self.0.load(Acquire) & (GRANT | VISIBLE) == GRANT | VISIBLE {
            Mode::Native
        } else {
            Mode::Texture
        }
    }

    /// A hidden view has no permission to receive input in either mode.
    /// Keep the last good image if capture stalls during a gesture.
    pub fn can_composite(&self) -> bool {
        self.0.load(Acquire) & (BOUND | IMAGE | GRANT) == BOUND | IMAGE
    }
}

/// Inputs are evaluated again at every layout pass. A change in overlay
/// bounds or stream identity requires a fresh confirmation, even on release.
#[derive(Clone, Copy, Debug, Default)]
pub struct Layout {
    pub confirmed: bool,
    pub interactive: bool,
    pub moving: bool,
    pub image: bool,
}

impl Layout {
    pub fn native(self) -> bool {
        self.confirmed && self.interactive && (!self.moving || !self.image)
    }
}

/// A desktop renews this lease every layout pass that needs composition.
/// Process-local Instant values cannot be compared across the mapping.
#[repr(transparent)]
#[derive(Default)]
pub struct PreviewDemand(std::sync::atomic::AtomicU64);

impl PreviewDemand {
    const LEASE_MS: u64 = 500;

    pub fn request(&self, wanted: bool, now_ms: u64) {
        let until = if wanted {
            now_ms.saturating_add(Self::LEASE_MS)
        } else {
            0
        };
        self.0.store(until, std::sync::atomic::Ordering::Release);
    }

    pub fn active(&self, clock_ms: impl FnOnce() -> u64) -> bool {
        // Sample time after loading the deadline. A renewal between an
        // earlier clock read and this load can appear longer than a lease.
        let until = self.0.load(Acquire);
        matches!(until.checked_sub(clock_ms()), Some(1..=Self::LEASE_MS))
    }
}

#[test]
fn preview_demand_must_be_renewed_and_can_be_revoked_immediately() {
    let p = PreviewDemand::default();
    assert!(!p.active(|| 0));
    p.request(true, 20);
    assert!(p.active(|| 519));
    p.request(true, 500);
    assert!(p.active(|| 999));
    assert!(!p.active(|| 1000));
    p.request(true, 2000);
    assert!(!p.active(|| 1000));
    assert!(p.active(|| {
        p.request(true, 2001);
        2000
    }));
    p.request(false, 2001);
    assert!(!p.active(|| 2001));
}

/// Per demand interval, wait briefly for capture threads from a previous size to
/// release their resources. Never wait on a driver or spin on a busy pool.
/// A successful acquisition authorizes one capture task until demand ends.
#[derive(Default)]
pub struct CaptureAttempts {
    next: Option<std::time::Instant>,
    exhausted: bool,
    retries: u8,
}

impl CaptureAttempts {
    pub fn acquire<T>(
        &mut self,
        now: std::time::Instant,
        take: impl FnOnce() -> Option<T>,
    ) -> Option<T> {
        if self.exhausted || self.next.is_some_and(|next| next > now) {
            return None;
        }
        let permit = take();
        if permit.is_some() || self.retries == 16 {
            self.exhausted = true;
        } else {
            self.next = Some(now + std::time::Duration::from_millis(250));
            self.retries += 1;
        }
        permit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transient_budget_pressure_retries_without_restarting_a_task() {
        use std::time::{Duration, Instant};
        let now = Instant::now();
        let mut a = CaptureAttempts::default();
        assert!(a.acquire(now, || None::<()>).is_none());
        assert!(a.acquire::<()>(now, || panic!()).is_none());
        assert_eq!(
            a.acquire(now + Duration::from_millis(250), || Some(7)),
            Some(7)
        );
        assert!(
            a.acquire::<()>(now + Duration::from_secs(5), || panic!())
                .is_none()
        );
        let mut a = CaptureAttempts::default();
        let mut attempts = 0;
        for i in 0..100 {
            a.acquire(now + Duration::from_millis(250 * i), || {
                attempts += 1;
                None::<()>
            });
        }
        assert_eq!(attempts, 17);
    }

    #[test]
    fn preview_releases_only_the_newly_confirmed_window() {
        let p = Presentation::default();
        p.layout(true, true);
        assert!(!p.permitted() && !p.can_composite());
        assert!(p.bind());
        assert!(!p.bind());
        p.layout(true, false);
        assert!(p.presented(true));
        assert_eq!(p.mode(), Mode::Native);
        p.layout(false, true);
        assert_eq!(p.mode(), Mode::Texture);
        assert!(p.can_composite());
        assert!(!p.presented(true));
        p.layout(true, true);
        assert!(!p.can_composite());
        assert_eq!(p.mode(), Mode::Texture);
        assert!(p.presented(true));
        assert_eq!(p.mode(), Mode::Native);
        p.presented(false);
        assert_eq!(p.mode(), Mode::Texture);
    }

    #[test]
    fn capture_failure_never_overrides_clipping_or_activation() {
        for confirmed in [false, true] {
            for interactive in [false, true] {
                let mut l = Layout {
                    confirmed,
                    interactive,
                    moving: true,
                    image: false,
                };
                assert_eq!(l.native(), confirmed && interactive);
                l.image = true;
                assert!(!l.native());
                l.moving = false;
                assert_eq!(l.native(), confirmed && interactive);
            }
        }
    }
}
