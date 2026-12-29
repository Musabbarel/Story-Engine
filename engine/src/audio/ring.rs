//! Fixed-capacity lock-free single-producer single-consumer ring.
//!
//! One `Producer` and one `Consumer` own the two ends; `&mut self` on every operation makes
//! "single producer" and "single consumer" a compile-time fact. Neither end locks, allocates or blocks.
//! `T: Copy` rings also support bulk slice transfer (used for streamed audio samples).

use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Ring<T> {
    buf: Box<[UnsafeCell<MaybeUninit<T>>]>,
    mask: usize,
    /// Next slot the consumer reads. Written only by the consumer.
    head: AtomicUsize,
    /// Next slot the producer writes. Written only by the producer.
    tail: AtomicUsize,
}

// SAFETY: slots are handed over through the head/tail atomics (release/acquire); a slot is only ever
// accessed by the side that currently owns it, so sharing the ring between two threads is sound for T: Send.
unsafe impl<T: Send> Sync for Ring<T> {}
// SAFETY: see above; the ring owns only T values.
unsafe impl<T: Send> Send for Ring<T> {}

impl<T> Drop for Ring<T> {
    fn drop(&mut self) {
        let (mut h, t) = (*self.head.get_mut(), *self.tail.get_mut());
        while h != t {
            // SAFETY: slots in head..tail hold initialized values nobody else can reach any more.
            unsafe { (*self.buf[h & self.mask].get()).assume_init_drop() };
            h = h.wrapping_add(1);
        }
    }
}

pub struct Producer<T> {
    ring: Arc<Ring<T>>,
}

pub struct Consumer<T> {
    ring: Arc<Ring<T>>,
}

/// Creates a ring holding at least `min_capacity` items (rounded up to a power of two).
pub fn channel<T>(min_capacity: usize) -> (Producer<T>, Consumer<T>) {
    let cap = min_capacity.max(2).next_power_of_two();
    let buf = (0..cap).map(|_| UnsafeCell::new(MaybeUninit::uninit())).collect();
    let ring = Arc::new(Ring { buf, mask: cap - 1, head: AtomicUsize::new(0), tail: AtomicUsize::new(0) });
    (Producer { ring: ring.clone() }, Consumer { ring })
}

impl<T> Producer<T> {
    pub fn capacity(&self) -> usize {
        self.ring.buf.len()
    }

    /// Free slots right now (can only grow while the producer is not pushing).
    pub fn free(&self) -> usize {
        let tail = self.ring.tail.load(Ordering::Relaxed);
        let head = self.ring.head.load(Ordering::Acquire);
        self.capacity() - tail.wrapping_sub(head)
    }

    /// Pushes one item, or gives it back when the ring is full.
    pub fn push(&mut self, value: T) -> Result<(), T> {
        let tail = self.ring.tail.load(Ordering::Relaxed);
        let head = self.ring.head.load(Ordering::Acquire);
        if tail.wrapping_sub(head) == self.capacity() {
            return Err(value);
        }
        // SAFETY: the slot at `tail` is free (not in head..tail) and only the producer writes it.
        unsafe { (*self.ring.buf[tail & self.ring.mask].get()).write(value) };
        self.ring.tail.store(tail.wrapping_add(1), Ordering::Release);
        Ok(())
    }
}

impl<T: Copy> Producer<T> {
    /// Copies as many items as fit and returns how many were taken.
    pub fn push_slice(&mut self, src: &[T]) -> usize {
        let tail = self.ring.tail.load(Ordering::Relaxed);
        let head = self.ring.head.load(Ordering::Acquire);
        let n = src.len().min(self.capacity() - tail.wrapping_sub(head));
        for (i, v) in src[..n].iter().enumerate() {
            // SAFETY: slots tail..tail+n are free and only the producer writes them.
            unsafe { (*self.ring.buf[tail.wrapping_add(i) & self.ring.mask].get()).write(*v) };
        }
        self.ring.tail.store(tail.wrapping_add(n), Ordering::Release);
        n
    }
}

impl<T> Consumer<T> {
    pub fn len(&self) -> usize {
        let head = self.ring.head.load(Ordering::Relaxed);
        self.ring.tail.load(Ordering::Acquire).wrapping_sub(head)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn pop(&mut self) -> Option<T> {
        let head = self.ring.head.load(Ordering::Relaxed);
        let tail = self.ring.tail.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        // SAFETY: the slot at `head` was fully written before the producer's release store of `tail`.
        let v = unsafe { (*self.ring.buf[head & self.ring.mask].get()).assume_init_read() };
        self.ring.head.store(head.wrapping_add(1), Ordering::Release);
        Some(v)
    }
}

impl<T: Copy> Consumer<T> {
    /// Copies up to `dst.len()` items out and returns how many were read.
    pub fn pop_slice(&mut self, dst: &mut [T]) -> usize {
        let head = self.ring.head.load(Ordering::Relaxed);
        let tail = self.ring.tail.load(Ordering::Acquire);
        let n = dst.len().min(tail.wrapping_sub(head));
        for (i, d) in dst[..n].iter_mut().enumerate() {
            // SAFETY: slots head..head+n were written before the producer's release store of `tail`.
            *d = unsafe { (*self.ring.buf[head.wrapping_add(i) & self.ring.mask].get()).assume_init_read() };
        }
        self.ring.head.store(head.wrapping_add(n), Ordering::Release);
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn fifo_wraps_and_reports_full() {
        let (mut p, mut c) = channel::<u32>(4);
        for i in 0..4 {
            p.push(i).unwrap();
        }
        assert_eq!(p.push(9), Err(9));
        for round in 0..20u32 {
            assert_eq!(c.pop(), Some(round));
            p.push(round + 4).unwrap();
        }
    }

    #[test]
    fn bulk_transfer_and_partial() {
        let (mut p, mut c) = channel::<f32>(8);
        assert_eq!(p.push_slice(&[1.0; 20]), 8);
        let mut out = [0.0; 5];
        assert_eq!(c.pop_slice(&mut out), 5);
        assert_eq!(p.free(), 5);
        assert_eq!(p.push_slice(&[2.0; 10]), 5);
        let mut all = [0.0; 16];
        assert_eq!(c.pop_slice(&mut all), 8);
        assert_eq!(&all[..8], &[1.0, 1.0, 1.0, 2.0, 2.0, 2.0, 2.0, 2.0]);
    }

    #[test]
    fn unread_items_are_dropped_once() {
        let rc = Rc::new(());
        {
            // Rc is !Send, so use a Send wrapper only for this single-thread drop test.
            struct S(#[allow(dead_code)] Rc<()>);
            // SAFETY: test only; the ring never leaves this thread.
            unsafe impl Send for S {}
            let (mut p, _c) = channel::<S>(4);
            p.push(S(rc.clone())).ok();
            p.push(S(rc.clone())).ok();
            assert_eq!(Rc::strong_count(&rc), 3);
        }
        assert_eq!(Rc::strong_count(&rc), 1);
    }

    #[test]
    fn threads_deliver_in_order() {
        let (mut p, mut c) = channel::<u64>(64);
        let t = std::thread::spawn(move || {
            let mut next = 0u64;
            while next < 100_000 {
                if let Some(v) = c.pop() {
                    assert_eq!(v, next);
                    next += 1;
                }
            }
        });
        let mut i = 0u64;
        while i < 100_000 {
            if p.push(i).is_ok() {
                i += 1;
            }
        }
        t.join().unwrap();
    }
}
