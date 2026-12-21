//! Remap use, reported from the keyboard hook to the engine.
//!
//! The hook must never wait or allocate while Windows waits for it, so it
//! only writes the id of the remap that was pressed into a fixed ring of
//! atomics; the engine empties the ring on its tick and writes the log.
//! One writer (the hook thread) and one reader (the engine thread). When the
//! ring is full the press is counted as dropped rather than waited for.
//!
//! Only remap ids go through here, never the keys that were typed.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

pub const CAPACITY: usize = 1024;

pub struct UsageRing {
    slots: Box<[AtomicU64]>,
    /// Next slot to write (only the hook thread writes it).
    head: AtomicUsize,
    /// Next slot to read (only the engine thread writes it).
    tail: AtomicUsize,
    dropped: AtomicU64,
}

impl Default for UsageRing {
    fn default() -> Self {
        UsageRing::new()
    }
}

impl UsageRing {
    pub fn new() -> UsageRing {
        UsageRing {
            slots: (0..CAPACITY).map(|_| AtomicU64::new(0)).collect(),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            dropped: AtomicU64::new(0),
        }
    }

    /// Notes one press of a remap. Never blocks or allocates: a few atomic
    /// operations. Returns false when the ring was full (the press is only counted).
    pub fn push(&self, remap_id: u64) -> bool {
        let h = self.head.load(Ordering::Relaxed);
        let t = self.tail.load(Ordering::Acquire);
        if h.wrapping_sub(t) >= CAPACITY {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        self.slots[h % CAPACITY].store(remap_id, Ordering::Relaxed);
        self.head.store(h.wrapping_add(1), Ordering::Release);
        true
    }

    /// Takes everything noted so far, oldest first (engine thread).
    pub fn drain(&self, mut each: impl FnMut(u64)) -> usize {
        let t = self.tail.load(Ordering::Relaxed);
        let h = self.head.load(Ordering::Acquire);
        let n = h.wrapping_sub(t);
        for i in 0..n {
            each(self.slots[t.wrapping_add(i) % CAPACITY].load(Ordering::Relaxed));
        }
        self.tail.store(h, Ordering::Release);
        n
    }

    /// Presses that did not fit (taken: the counter starts again at 0).
    pub fn take_dropped(&self) -> u64 {
        self.dropped.swap(0, Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn keeps_order_and_counts_what_does_not_fit() {
        let r = UsageRing::new();
        for i in 0..(CAPACITY as u64 + 5) {
            r.push(i);
        }
        assert_eq!(r.take_dropped(), 5);
        let mut got = Vec::new();
        assert_eq!(r.drain(|id| got.push(id)), CAPACITY);
        assert_eq!(got, (0..CAPACITY as u64).collect::<Vec<_>>());
        assert_eq!(r.drain(|_| panic!("empty")), 0);
        assert!(r.push(7));
    }

    #[test]
    fn one_writer_and_one_reader_under_load_lose_nothing() {
        // The hook thread writes 200 000 presses as fast as it can while the
        // engine thread reads; every press arrives once, in order, or is
        // counted as dropped.
        const N: u64 = 200_000;
        let r = Arc::new(UsageRing::new());
        let w = r.clone();
        let writer = std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let mut sent = 0u64;
            for i in 1..=N {
                if w.push(i) {
                    sent += 1;
                }
            }
            (sent, started.elapsed())
        });
        let mut seen = 0u64;
        let mut last = 0u64;
        loop {
            r.drain(|id| {
                assert!(id > last, "in order: {id} after {last}");
                last = id;
                seen += 1;
            });
            if writer.is_finished() {
                r.drain(|id| {
                    assert!(id > last);
                    last = id;
                    seen += 1;
                });
                break;
            }
            std::thread::yield_now();
        }
        let (sent, took) = writer.join().unwrap();
        assert_eq!(seen, sent);
        assert_eq!(sent + r.take_dropped(), N);
        // A push is a handful of atomics: 200 000 of them take far less
        // than a second even in a debug build on a busy machine.
        assert!(took.as_secs_f64() < 2.0, "{took:?}");
    }
}
