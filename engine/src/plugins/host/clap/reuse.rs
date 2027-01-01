//! Owned by one CLAP instance. Only an already authorized open may take a
//! hidden view. Neither the view nor its permit can move to another UI thread.
use std::{
    cell::Cell,
    marker::PhantomData,
    rc::Rc,
    time::{Duration, Instant},
};

const LIFETIME: Duration = Duration::from_secs(30);
const LIMIT: usize = 2;

thread_local! {
    // A worker has exactly one window thread. Never keep a global view or
    // look one up by device ID, slot, HWND or module after a reload.
    static HIDDEN: Cell<usize> = const { Cell::new(0) };
}

pub(super) struct Permit {
    since: Instant,
    _thread: PhantomData<Rc<()>>,
}

impl Permit {
    fn acquire(now: Instant) -> Option<Self> {
        if HIDDEN.get() >= LIMIT {
            return None;
        }
        HIDDEN.set(HIDDEN.get() + 1);
        Some(Self {
            since: now,
            _thread: PhantomData,
        })
    }

    fn valid(&self, now: Instant) -> bool {
        now.duration_since(self.since) < LIFETIME
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        HIDDEN.set(HIDDEN.get() - 1);
    }
}

#[derive(Default)]
pub(super) enum Editor<T> {
    #[default]
    Closed,
    Open(T),
    Hidden(T, Permit),
}

pub(super) enum Resume {
    Shown,
    Recreate,
    Cancelled,
}

impl<T> Editor<T> {
    pub(super) fn active(&self) -> Option<&T> {
        match self {
            Self::Open(view) => Some(view),
            _ => None,
        }
    }

    pub(super) fn active_mut(&mut self) -> Option<&mut T> {
        match self {
            Self::Open(view) => Some(view),
            _ => None,
        }
    }

    pub(super) fn open(
        &mut self,
        now: Instant,
        resume: impl FnOnce(&mut T) -> Resume,
        create: impl FnOnce() -> Option<T>,
    ) -> bool {
        if self.active().is_some() {
            return false;
        }
        if let Self::Hidden(mut view, permit) = std::mem::take(self)
            && permit.valid(now)
        {
            match resume(&mut view) {
                Resume::Shown => {
                    *self = Self::Open(view);
                    return true;
                }
                Resume::Cancelled => return false,
                Resume::Recreate => {}
            }
        }
        // The old GUI must be destroyed before create, even if show refused.
        let Some(view) = create() else {
            return false;
        };
        *self = Self::Open(view);
        true
    }

    pub(super) fn close(&mut self, now: Instant, hide: impl FnOnce(&mut T) -> bool) {
        if let Self::Open(mut view) = std::mem::take(self)
            && let Some(permit) = Permit::acquire(now)
            && hide(&mut view)
        {
            *self = Self::Hidden(view, permit);
        }
    }

    pub(super) fn expire(&mut self, now: Instant, valid: impl FnOnce(&T) -> bool) {
        if let Self::Hidden(view, permit) = self
            && (!permit.valid(now) || !valid(view))
        {
            *self = Self::Closed;
        }
    }

    pub(super) fn discard_hidden(&mut self) {
        if matches!(self, Self::Hidden(..)) {
            *self = Self::Closed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct View<'a> {
        patch: &'a Cell<u32>,
        destroys: &'a Cell<usize>,
    }

    impl Drop for View<'_> {
        fn drop(&mut self) {
            self.destroys.set(self.destroys.get() + 1);
        }
    }

    #[test]
    fn editor_reuse_hidden_is_closed_until_another_approved_open() {
        let now = Instant::now();
        let patch = Cell::new(0);
        let destroys = Cell::new(0);
        let mut editor = Editor::Open(View {
            patch: &patch,
            destroys: &destroys,
        });
        editor.active_mut().unwrap().patch.set(73);
        for _ in 0..64 {
            assert!(!editor.open(now, |_| unreachable!(), || unreachable!()));
            editor.close(now, |_| true);
            assert!(editor.active().is_none());
            assert!(editor.active_mut().is_none());
            editor.expire(now, |_| true);
            assert!(editor.active().is_none());
            assert!(editor.open(
                now,
                |v| {
                    assert_eq!(v.patch.get(), 73);
                    Resume::Shown
                },
                || unreachable!()
            ));
            assert_eq!(destroys.get(), 0);
        }
        editor.close(now, |_| true);
        drop(editor);
        assert_eq!(destroys.get(), 1);
        assert_eq!(patch.get(), 73);
        assert_eq!(HIDDEN.get(), 0);
    }

    #[test]
    fn editor_reuse_refusal_destroys_before_single_cold_attempt_on_live_instance() {
        let now = Instant::now();
        for (hide, create) in [(false, true), (true, true), (true, false)] {
            let patch = Cell::new(37);
            let destroys = Cell::new(0);
            let view = || View {
                patch: &patch,
                destroys: &destroys,
            };
            let mut editor = Editor::Open(view());
            editor.close(now, |_| hide);
            assert_eq!(destroys.get(), usize::from(!hide));
            let opened = editor.open(
                now,
                |_| {
                    assert!(hide);
                    Resume::Recreate
                },
                || {
                    assert_eq!(destroys.get(), 1);
                    assert_eq!(patch.get(), 37);
                    create.then(view)
                },
            );
            assert_eq!(opened, create);
            assert_eq!(editor.active().is_some(), create);
            assert_eq!(HIDDEN.get(), 0);
            drop(editor);
            assert_eq!(destroys.get(), 1 + usize::from(create));
        }
    }

    #[test]
    fn editor_reuse_close_during_show_does_not_retry_under_the_same_approval() {
        let now = Instant::now();
        let mut editor = Editor::Open(1);
        editor.close(now, |_| true);
        assert!(!editor.open(now, |_| Resume::Cancelled, || unreachable!()));
        assert!(matches!(editor, Editor::Closed));
        assert_eq!(HIDDEN.get(), 0);
    }

    #[test]
    fn editor_reuse_expiry_and_native_destruction_cannot_revive_a_view() {
        let now = Instant::now();
        for expired in [false, true] {
            let mut editor = Editor::Open(1);
            editor.close(now, |_| true);
            editor.expire(now + LIFETIME - Duration::from_millis(1), |_| true);
            assert_eq!(HIDDEN.get(), 1);
            if expired {
                editor.expire(now + LIFETIME, |_| unreachable!());
            } else {
                editor.expire(now, |_| false);
            }
            assert_eq!(HIDDEN.get(), 0);
            assert!(editor.open(now, |_| unreachable!(), || Some(2)));
            assert_eq!(editor.active(), Some(&2));
        }
        // No pump between close and open, e.g. during a long vendor call.
        let mut editor = Editor::Open(1);
        editor.close(now, |_| true);
        assert!(editor.open(now + LIFETIME, |_| unreachable!(), || Some(2)));
        assert_eq!(editor.active(), Some(&2));
    }

    #[test]
    fn editor_reuse_reload_and_project_replacement_do_not_share_hidden_views() {
        let now = Instant::now();
        let mut original = Editor::Open(1);
        original.discard_hidden();
        assert_eq!(original.active(), Some(&1));
        original.close(now, |_| true);
        original.discard_hidden();
        assert_eq!(HIDDEN.get(), 0);
        assert!(original.open(now, |_| unreachable!(), || Some(2)));
        original.close(now, |_| true);

        // A replacement can start while the old rack is still retiring.
        let mut replacement = Editor::default();
        assert!(replacement.open(now, |_| unreachable!(), || Some(3)));
        assert_eq!(replacement.active(), Some(&3));
        drop(original);
        assert_eq!(HIDDEN.get(), 0);
    }

    #[test]
    fn editor_reuse_budget_is_refunded_on_show_destroy_and_failed_hide() {
        let now = Instant::now();
        let mut views: Vec<_> = (0..LIMIT).map(Editor::Open).collect();
        for view in &mut views {
            view.close(now, |_| true);
        }
        let mut excess = Editor::Open(LIMIT);
        excess.close(now, |_| unreachable!());
        assert!(matches!(excess, Editor::Closed));
        assert_eq!(HIDDEN.get(), LIMIT);
        assert!(views[0].open(now, |_| Resume::Shown, || unreachable!()));
        assert_eq!(HIDDEN.get(), LIMIT - 1);
        views[0].close(now, |_| false);
        assert_eq!(HIDDEN.get(), LIMIT - 1);
        drop(views);
        assert_eq!(HIDDEN.get(), 0);
    }
}
