//! Bound both the number of exported resources and their allocation sizes.
//! The ordinary CPU mailbox keeps its independent reservation for fallback.
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const SLOTS: usize = 32;
const BYTES: usize = 256 * 1024 * 1024;

#[derive(Default)]
struct Pool {
    slots: AtomicUsize,
    bytes: AtomicUsize,
}

pub(super) struct Lease<'a> {
    pool: &'a Pool,
    bytes: usize,
}

impl Pool {
    fn acquire(&self, shared: u64, private: u64) -> Option<Lease<'_>> {
        if shared == 0 || private == 0 {
            return None;
        }
        let bytes = usize::try_from(shared.checked_add(private)?).ok()?;
        self.slots
            .try_update(Relaxed, Relaxed, |n| (n < SLOTS).then_some(n + 1))
            .ok()?;
        if self
            .bytes
            .try_update(Relaxed, Relaxed, |n| {
                n.checked_add(bytes).filter(|&total| total <= BYTES)
            })
            .is_err()
        {
            self.slots.fetch_sub(1, Relaxed);
            return None;
        }
        Some(Lease { pool: self, bytes })
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        self.pool.bytes.fetch_sub(self.bytes, Relaxed);
        self.pool.slots.fetch_sub(1, Relaxed);
    }
}

pub(super) fn acquire(shared: u64, private: u64) -> Option<Lease<'static>> {
    static POOL: Pool = Pool {
        slots: AtomicUsize::new(0),
        bytes: AtomicUsize::new(0),
    };
    POOL.acquire(shared, private)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn shared_texture_budget_follows_in_flight_copies_and_retained_images() {
        let pool = Pool::default();
        assert!(pool.acquire(u64::MAX, 1).is_none());
        assert!(pool.acquire(0, 1).is_none());
        let half = BYTES as u64 / 2;
        let stream = Arc::new(pool.acquire(half, half).unwrap());
        let submitted = stream.clone();
        let registered = stream.clone();
        drop(stream);
        assert!(pool.acquire(1, 1).is_none());
        drop(registered);
        assert!(pool.acquire(1, 1).is_none());
        drop(submitted);
        let mut small: Vec<_> = (0..SLOTS).map(|_| pool.acquire(1, 1).unwrap()).collect();
        assert!(pool.acquire(1, 1).is_none());
        small.pop();
        assert!(pool.acquire(1, 1).is_some());
        drop(small);
        assert_eq!(pool.slots.load(Relaxed), 0);
        assert_eq!(pool.bytes.load(Relaxed), 0);
    }
}
