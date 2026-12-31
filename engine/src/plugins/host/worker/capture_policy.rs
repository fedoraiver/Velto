//! UI-thread deadlines and capture-thread resource policy. No native calls.
use super::FrameWatch;
use std::time::{Duration, Instant};
use velto_protocol::editor_surface::EditorStream;

const HANDOFF: Duration = Duration::from_secs(4);
const STALL: Duration = Duration::from_secs(3);

/// DWMWA_CLOAKED on a never-shown HWND cannot establish whether the first
/// composition will be cloaked. Require a successful set before showing and
/// the application bit on the visible window before binding WGC.
pub fn show_cloaked(
    armed: bool,
    show: impl FnOnce() -> bool,
    read: impl FnOnce() -> Option<bool>,
) -> bool {
    armed && show() && read() == Some(true)
}

/// Sending cancellation messages can itself destroy the frame. Neither a
/// stale target nor a replacement may receive the next placement operation.
pub fn cancel_input(live: impl Fn() -> bool, cancel: impl FnOnce()) -> bool {
    if !live() {
        return false;
    }
    cancel();
    live()
}

/// A successful placement call alone does not guarantee a usable window.
/// Retry once for a delayed uncloak, without touching a replacement HWND.
pub fn reveal_window(
    live: impl Fn() -> bool,
    reveal: impl Fn(),
    verified: impl Fn() -> bool,
) -> bool {
    for _ in 0..2 {
        if !live() {
            return false;
        }
        reveal();
        if live() && verified() {
            return true;
        }
    }
    false
}

#[derive(Debug, PartialEq, Eq)]
pub enum Binding {
    Start,
    Use,
    Wait,
    Restore,
}

/// The desktop can retire a mapping before its placement reaches the worker.
/// Never retry a spent nonce every pump or extend the deadline on another miss.
#[derive(Default)]
pub struct Handoff {
    since: Option<Instant>,
    missing: Option<EditorStream>,
}

impl Handoff {
    pub fn select(
        &mut self,
        now: Instant,
        key: EditorStream,
        size_matches: bool,
        current: Option<(EditorStream, bool)>,
    ) -> Binding {
        if current == Some((key, true)) {
            self.missing(key);
        }
        // A replacement already connected within the deadline gets its own
        // first-frame check, even if this UI pump was delayed.
        if size_matches && current == Some((key, false)) {
            return Binding::Use;
        }
        if self.since.is_some_and(|t| now.duration_since(t) >= HANDOFF) {
            return Binding::Restore;
        }
        self.since.get_or_insert(now);
        if !size_matches || self.missing == Some(key) {
            Binding::Wait
        } else {
            Binding::Start
        }
    }

    pub fn missing(&mut self, key: EditorStream) {
        self.missing = Some(key);
    }

    pub fn hide(&mut self) {
        self.since = None;
    }

    pub fn ready(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Health {
    Starting,
    Ready,
    Failed,
}

/// A healthy idle poll proves the capture thread is running. Only a successful
/// publication proves a first frame or a response to input.
#[derive(Default)]
pub struct Watch {
    frames: FrameWatch,
    pulse: u64,
    since: Option<Instant>,
}

impl Watch {
    pub fn check(&mut self, now: Instant, pulse: u64, published: u64, failed: bool) -> Health {
        if self.pulse != pulse {
            self.pulse = pulse;
            self.since = Some(now);
        }
        if failed
            || now.duration_since(*self.since.get_or_insert(now)) >= STALL
            || !self.frames.responsive(now, published, false)
        {
            Health::Failed
        } else if published == 0 {
            Health::Starting
        } else {
            Health::Ready
        }
    }

    pub fn interact(&mut self, now: Instant, published: u64) -> bool {
        self.frames.responsive(now, published, true)
    }
}

pub enum Read {
    Empty,
    WrongSize,
    Copied,
}

/// Keep only the existing staging texture. An empty poll can retry a busy
/// reader once, but cannot mark an undelivered or mismatched frame as live.
#[derive(Default)]
pub enum Delivery {
    #[default]
    Idle,
    Retry,
    Dropped,
}

impl Delivery {
    // Probe an empty, newly started pool for at most four display intervals.
    // Keep the normal retry budget for a copied frame blocked by its reader.
    pub fn interval(&self, elapsed: Duration, published: bool) -> Duration {
        if !published && elapsed < Duration::from_millis(64) && self.healthy() {
            Duration::from_millis(4)
        } else {
            Duration::from_millis(16)
        }
    }

    pub fn suspend(&mut self) {
        if matches!(self, Self::Retry) {
            *self = Self::Dropped;
        }
    }

    /// A fresh validated frame is a capture even if zero bytes changed. Only
    /// new staging data or its single pending retry may reach the mapper.
    pub fn deliver<E>(
        &mut self,
        read: Read,
        map: impl FnOnce() -> Result<Option<usize>, E>,
    ) -> Result<bool, E> {
        if self.stage(read) && map()?.is_some() {
            self.published();
            return Ok(true);
        }
        Ok(false)
    }

    fn stage(&mut self, read: Read) -> bool {
        match read {
            Read::Copied => {
                *self = Self::Retry;
                true
            }
            Read::WrongSize => {
                *self = Self::Dropped;
                false
            }
            Read::Empty if matches!(self, Self::Retry) => {
                *self = Self::Dropped;
                true
            }
            Read::Empty => false,
        }
    }

    fn published(&mut self) {
        *self = Self::Idle;
    }

    pub fn healthy(&self) -> bool {
        matches!(self, Self::Idle)
    }
}

/// The two-slot pool may coalesce notifications. Release the older lease
/// before readback and propagate a failed second read even with a first frame.
pub fn latest<T, E>(mut next: impl FnMut() -> Result<Option<T>, E>) -> Result<Option<T>, E> {
    let Some(first) = next()? else {
        return Ok(None);
    };
    Ok(next()?.or(Some(first)))
}

pub fn on_drop<F: FnMut()>(cleanup: F) -> impl Drop {
    struct Guard<F: FnMut()>(F);
    impl<F: FnMut()> Drop for Guard<F> {
        fn drop(&mut self) {
            (self.0)();
        }
    }
    Guard(cleanup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn stream(id: u8) -> EditorStream {
        EditorStream {
            nonce: [id; 16],
            width: u32::from(id) * 100,
            height: 400,
        }
    }

    #[test]
    fn editor_launch_only_accelerates_the_empty_first_frame_poll() {
        let mut delivery = Delivery::default();
        let ms = Duration::from_millis;
        assert_eq!(delivery.interval(ms(0), false), ms(4));
        assert_eq!(delivery.interval(ms(64), false), ms(16));
        assert!(!delivery.stage(Read::Empty));
        assert_eq!(delivery.interval(ms(12), false), ms(4));
        assert!(delivery.stage(Read::Copied));
        assert_eq!(delivery.interval(ms(16), false), ms(16));
        delivery.published();
        assert_eq!(delivery.interval(ms(16), true), ms(16));
        assert!(!delivery.stage(Read::WrongSize));
        assert_eq!(delivery.interval(ms(20), false), ms(16));
    }

    #[test]
    fn first_show_requires_a_successful_set_then_a_visible_app_cloak() {
        let shown = Cell::new(false);
        let show = || {
            shown.set(true);
            true
        };
        let read = || shown.get().then_some(true);
        assert!(!show_cloaked(false, show, read));
        assert!(!shown.get());
        assert!(show_cloaked(true, show, read));
        assert!(!show_cloaked(true, || false, || Some(true)));
        assert!(!show_cloaked(true, show, || Some(false)));
        assert!(!show_cloaked(true, show, || None));
    }

    #[test]
    fn stale_intermediate_mapping_before_connect_waits_for_the_new_size() {
        use Binding::*;
        let t = Instant::now();
        let mut handoff = Handoff::default();
        let [a, b, c] = [stream(1), stream(2), stream(3)];
        assert_eq!(handoff.select(t, a, true, Some((a, false))), Use);
        assert_eq!(handoff.select(t, b, true, Some((a, true))), Start);
        // B was already dropped by the desktop when its placement arrived.
        handoff.missing(b);
        for ms in [1, 25, 2000] {
            let now = t + Duration::from_millis(ms);
            assert_eq!(handoff.select(now, b, true, None), Wait);
        }
        let now = t + Duration::from_secs(3);
        assert_eq!(handoff.select(now, c, false, None), Wait);
        assert_eq!(handoff.select(now, c, true, None), Start);
        assert_eq!(handoff.select(t + HANDOFF, c, true, Some((c, false))), Use);
        handoff.ready();
        assert_eq!(
            handoff.select(t + HANDOFF, c, false, Some((c, false))),
            Wait
        );
    }

    #[test]
    fn closure_size_mismatch_and_bad_nonces_share_one_visible_deadline() {
        use Binding::*;
        let t = Instant::now();
        let mut handoff = Handoff::default();
        let a = stream(1);
        assert_eq!(handoff.select(t, a, false, Some((a, false))), Wait);
        assert_eq!(handoff.select(t, a, true, Some((a, true))), Wait);
        assert_eq!(handoff.select(t, a, true, None), Wait);
        for i in 2..=4 {
            let now = t + Duration::from_secs(i - 1);
            let key = stream(i as u8);
            assert_eq!(handoff.select(now, key, true, None), Start);
            handoff.missing(key);
        }
        assert_eq!(handoff.select(t + HANDOFF, stream(5), true, None), Restore);
        handoff.hide();
        let later = t + Duration::from_secs(90);
        assert_eq!(handoff.select(later, stream(4), true, None), Wait);
        assert_eq!(handoff.select(later, stream(5), true, None), Start);
    }

    #[test]
    fn no_input_before_publication_or_after_device_failure() {
        use Health::*;
        let mut watch = Watch::default();
        let t = Instant::now();
        assert_eq!(watch.check(t, 1, 0, false), Starting);
        assert_eq!(watch.check(t + STALL, 120, 0, false), Failed);
        let mut watch = Watch::default();
        assert_eq!(watch.check(t, 1, 1, false), Ready);
        assert_eq!(watch.check(t + STALL, 2, 1, false), Ready);
        assert_eq!(watch.check(t + STALL, 2, 1, true), Failed);
    }

    #[test]
    fn idle_editor_is_live_but_a_blocked_readback_or_rejected_frame_times_out() {
        use Health::*;
        let mut watch = Watch::default();
        let t = Instant::now();
        assert_eq!(watch.check(t, 1, 1, false), Ready);
        let idle = t + Duration::from_secs(120);
        assert_eq!(watch.check(idle, 2, 1, false), Ready);
        assert_eq!(watch.check(idle + STALL, 2, 1, false), Failed);
        assert_eq!(watch.check(idle + STALL, 3, 2, false), Ready);
        assert!(watch.interact(idle + STALL, 2));
        assert!(watch.interact(idle + STALL, 2));
        assert_eq!(watch.check(idle + STALL * 2, 4, 2, false), Failed);
    }

    #[test]
    fn texture_transfer_counts_fresh_identical_captures_but_never_replays_the_last_map() {
        let mut delivery = Delivery::default();
        let mut watch = Watch::default();
        let start = Instant::now();
        let mut maps = 0;
        let mut captures = 0;
        let mut poll = |read, bytes| {
            delivery
                .deliver(read, || {
                    maps += 1;
                    Ok::<_, ()>(bytes)
                })
                .unwrap()
        };
        assert!(!poll(Read::Empty, Some(0)));
        assert_eq!(watch.check(start, 1, captures, false), Health::Starting);
        for bytes in [16, 0] {
            assert!(poll(Read::Copied, Some(bytes)));
            captures += 1;
            assert_eq!(watch.check(start, 2, captures, false), Health::Ready);
            assert!(watch.interact(start, captures));
            assert!(watch.interact(start, captures));
        }
        for _ in 0..64 {
            assert!(!poll(Read::Empty, Some(0)));
        }
        assert_eq!(maps, 2);
        assert_eq!(
            watch.check(start + STALL, 66, captures, false),
            Health::Failed
        );
    }

    #[test]
    fn last_frame_gets_one_retry_and_only_a_real_copy_clears_a_drop() {
        let mut delivery = Delivery::default();
        assert!(delivery.stage(Read::Copied));
        assert!(!delivery.healthy());
        assert!(delivery.stage(Read::Empty));
        assert!(!delivery.stage(Read::Empty));
        assert!(!delivery.healthy());
        assert!(delivery.stage(Read::Copied));
        delivery.published();
        assert!(!delivery.stage(Read::Empty));
        assert!(delivery.healthy());
        assert!(delivery.stage(Read::Copied));
        assert!(!delivery.stage(Read::WrongSize));
        assert!(!delivery.stage(Read::Empty));
        assert!(!delivery.healthy());
    }

    #[test]
    fn resume_preserves_idle_content_but_never_retries_a_pre_pause_copy() {
        let mut delivery = Delivery::default();
        delivery.suspend();
        assert!(delivery.healthy());
        assert!(delivery.stage(Read::Copied));
        delivery.suspend();
        assert!(!delivery.stage(Read::Empty));
        assert!(!delivery.healthy());
        assert!(delivery.stage(Read::Copied));
        delivery.published();
        assert!(delivery.healthy());
    }

    #[test]
    fn coalesced_frames_are_returned_even_when_the_second_read_fails() {
        struct Frame<'a>(u32, &'a Cell<u32>);
        impl Drop for Frame<'_> {
            fn drop(&mut self) {
                self.1.set(self.1.get() + 1);
            }
        }
        let closed = Cell::new(0);
        let mut calls = 0;
        let frame = latest(|| {
            calls += 1;
            Ok::<_, ()>(Some(Frame(calls, &closed)))
        })
        .unwrap()
        .unwrap();
        assert_eq!((calls, frame.0, closed.get()), (2, 2, 1));
        drop(frame);
        assert_eq!(closed.get(), 2);
        let mut first = Some(Frame(3, &closed));
        assert!(latest(|| first.take().map(Some).ok_or(())).is_err());
        assert_eq!(closed.get(), 3);
        let mut one = Some(Frame(4, &closed));
        let frame = latest(|| Ok::<_, ()>(one.take())).unwrap().unwrap();
        assert_eq!(frame.0, 4);
        drop(frame);
        assert_eq!(closed.get(), 4);
    }

    #[test]
    fn partial_setup_and_readback_unwind_in_reverse_order() {
        let trace = std::cell::RefCell::new(Vec::new());
        let failed = |early| -> Result<(), ()> {
            let _apartment = on_drop(|| trace.borrow_mut().push("apartment"));
            let _handler = on_drop(|| trace.borrow_mut().push("handler"));
            let _pool = on_drop(|| trace.borrow_mut().push("pool"));
            if early {
                return Err(());
            }
            let _session = on_drop(|| trace.borrow_mut().push("session"));
            let _mapping = on_drop(|| trace.borrow_mut().push("unmap"));
            Err(())
        };
        assert!(failed(true).is_err());
        assert_eq!(*trace.borrow(), ["pool", "handler", "apartment"]);
        trace.borrow_mut().clear();
        assert!(failed(false).is_err());
        assert_eq!(
            *trace.borrow(),
            ["unmap", "session", "pool", "handler", "apartment"]
        );
    }

    #[test]
    fn recovery_rechecks_visibility_and_uncloaks_again_only_on_a_live_frame() {
        let attempts = Cell::new(0);
        let reveal = || attempts.set(attempts.get() + 1);
        assert!(reveal_window(|| true, reveal, || attempts.get() == 2));
        assert_eq!(attempts.get(), 2);
        assert!(!reveal_window(|| true, reveal, || false));
        assert_eq!(attempts.get(), 4);
        assert!(!reveal_window(|| false, reveal, || true));
        assert_eq!(attempts.get(), 4);
    }

    #[test]
    fn close_cancels_only_the_verified_editor_and_rechecks_after_dispatch() {
        let active = Cell::new(1);
        let released = Cell::new(false);
        let live = || active.get() == 1;
        assert!(!cancel_input(live, || {
            released.set(true);
            active.set(2);
        }));
        assert!(released.get());
        assert!(!cancel_input(live, || released.set(false)));
        assert!(released.get());
        active.set(1);
        assert!(cancel_input(live, || released.set(false)));
        assert!(!released.get());
    }
}
