//! Fixed-capacity typed event queues with zero steady-state allocations.
//!
//! # Event lifetime relative to the fixed 60 Hz step
//!
//! * All ring storage is allocated once in [`EventQueue::new`] (or [`EventQueue::from_spec`]).
//!   [`EventQueue::push`], [`EventQueue::drain`], [`EventQueue::read`] and [`EventQueue::pop_for`]
//!   never allocate on the heap.
//! * **Multi-subscriber mode** (used by [`crate::core::system::Scheduler`]): each subscriber
//!   registers once at setup via [`EventQueue::subscribe`] and receives a typed [`Subscriber<T>`]
//!   cursor.
//!   - An event pushed before a step, or pushed by an earlier system during the same step, is seen
//!     in that same step by every subscriber registered after the producer.
//!   - An event pushed *after* a subscriber has already run in step `k` stays buffered until that
//!     subscriber runs in step `k + 1` (or its next scheduled run).
//!   - Every subscriber sees each surviving event **exactly once**, in push (FIFO) order.
//!   - Once **every** registered subscriber has advanced past an event, its slot is retired and
//!     reused automatically.
//! * **Single-consumer mode**: when no subscribers are registered, [`EventQueue::drain`] yields
//!   buffered events by value in FIFO order and frees their slots immediately.
//! * **Overflow (`WhenFull`)**: when all `capacity` slots hold unretired events, [`WhenFull`]
//!   decides whether to overwrite the oldest slot (`RecycleOldest`), drop the incoming event
//!   (`Skip`), or refuse and record a rejection (`Reject`). Every drop is counted in
//!   [`EventStats`] (`recycled`, `skipped`, `rejected`, and total [`EventStats::dropped`]).

use std::fmt;
use std::iter::FusedIterator;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::core::pool::WhenFull;
use crate::core::system::SystemSpec;

static NEXT_QUEUE_ID: AtomicU64 = AtomicU64::new(1);

/// Result of pushing one event into an [`EventQueue`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushOutcome {
    /// Stored in a free slot without dropping anything.
    Stored,
    /// Queue was full under [`WhenFull::RecycleOldest`]; oldest buffered event was overwritten.
    RecycledOldest,
    /// Queue was full under [`WhenFull::Skip`]; incoming event was dropped.
    Skipped,
    /// Queue was full under [`WhenFull::Reject`]; incoming event was refused.
    Rejected,
}

impl PushOutcome {
    /// `true` when the new event is now in the queue (`Stored` or `RecycledOldest`).
    pub fn is_stored(self) -> bool {
        matches!(self, Self::Stored | Self::RecycledOldest)
    }
}

/// Per-subscriber read cursor bound to one [`EventQueue<T>`].
pub struct Subscriber<T> {
    queue_id: u64,
    index: usize,
    _t: PhantomData<fn() -> T>,
}

impl<T> Clone for Subscriber<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Subscriber<T> {}
impl<T> PartialEq for Subscriber<T> {
    fn eq(&self, other: &Self) -> bool {
        self.queue_id == other.queue_id && self.index == other.index
    }
}
impl<T> Eq for Subscriber<T> {}
impl<T> fmt::Debug for Subscriber<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Subscriber(q{}#{})", self.queue_id, self.index)
    }
}

/// Cumulative counters for an [`EventQueue`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EventStats {
    pub capacity: usize,
    /// Unretired events currently waiting for at least one reader.
    pub pending: usize,
    /// Highest buffered occupancy ever observed.
    pub peak: usize,
    /// Events written into the ring (`Stored` + `RecycledOldest`).
    pub pushed: u64,
    /// Oldest buffered events overwritten under [`WhenFull::RecycleOldest`].
    pub recycled: u64,
    /// Incoming events dropped under [`WhenFull::Skip`].
    pub skipped: u64,
    /// Incoming events refused under [`WhenFull::Reject`].
    pub rejected: u64,
}

impl EventStats {
    /// Total events lost across all overflow policies (`recycled + skipped + rejected`).
    pub fn dropped(&self) -> u64 {
        self.recycled + self.skipped + self.rejected
    }
}

/// Fixed-capacity ring buffer of typed events `T`.
pub struct EventQueue<T> {
    id: u64,
    slots: Box<[Option<T>]>,
    head: usize,
    len: usize,
    first_seq: u64,
    next_seq: u64,
    when_full: WhenFull,
    cursors: Vec<u64>,
    stats: EventStats,
}

impl<T> EventQueue<T> {
    /// Allocates ring storage for `capacity` events once.
    pub fn new(capacity: usize, when_full: WhenFull) -> Self {
        let slots = (0..capacity).map(|_| None).collect::<Vec<_>>().into_boxed_slice();
        Self {
            id: NEXT_QUEUE_ID.fetch_add(1, Ordering::Relaxed),
            slots,
            head: 0,
            len: 0,
            first_seq: 0,
            next_seq: 0,
            when_full,
            cursors: Vec::new(),
            stats: EventStats { capacity, ..EventStats::default() },
        }
    }

    /// Builds an event queue using `spec.capacity` and `spec.when_full`.
    pub fn from_spec(spec: &SystemSpec) -> Self {
        Self::new(spec.capacity, spec.when_full)
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub fn when_full(&self) -> WhenFull {
        self.when_full
    }

    pub fn subscriber_count(&self) -> usize {
        self.cursors.len()
    }

    /// Pending events in drain order, without moving subscriber cursors.
    pub fn pending_events(&self) -> impl Iterator<Item = &T> {
        (self.len - self.len()..self.len).filter_map(|i| self.slots[(self.head + i) % self.slots.len()].as_ref())
    }

    /// Number of unretired events currently buffered.
    pub fn len(&self) -> usize {
        (self.next_seq - self.effective_first_seq()) as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn stats(&self) -> EventStats {
        EventStats { pending: self.len(), ..self.stats }
    }

    /// Registers a new subscriber cursor during setup.
    ///
    /// Allocates inside the internal cursor list if needed; call at registration time, not inside
    /// a simulation step.
    pub fn subscribe(&mut self) -> Subscriber<T> {
        self.retire_seen();
        let index = self.cursors.len();
        self.cursors.push(self.first_seq);
        Subscriber { queue_id: self.id, index, _t: PhantomData }
    }

    /// `true` when `sub` has at least one unread event waiting.
    pub fn has_pending(&self, sub: Subscriber<T>) -> bool {
        self.pending_for(sub) > 0
    }

    /// Unread events currently available for `sub`.
    pub fn pending_for(&self, sub: Subscriber<T>) -> usize {
        assert_eq!(sub.queue_id, self.id, "subscriber used with a different EventQueue");
        let start = self.cursors[sub.index].max(self.first_seq);
        (self.next_seq.saturating_sub(start)) as usize
    }

    /// Pushes `event` without allocating. Applies [`WhenFull`] if all slots hold unretired events.
    pub fn push(&mut self, event: T) -> PushOutcome {
        self.retire_seen();
        let cap = self.slots.len();
        if self.len < cap {
            let idx = (self.head + self.len) % cap;
            self.slots[idx] = Some(event);
            self.len += 1;
            self.next_seq += 1;
            self.stats.pushed += 1;
            self.stats.pending = self.len;
            self.stats.peak = self.stats.peak.max(self.len);
            return PushOutcome::Stored;
        }
        match self.when_full {
            WhenFull::RecycleOldest if cap > 0 => {
                self.slots[self.head] = Some(event);
                self.head = (self.head + 1) % cap;
                self.first_seq += 1;
                self.next_seq += 1;
                self.stats.pushed += 1;
                self.stats.recycled += 1;
                self.stats.pending = self.len;
                PushOutcome::RecycledOldest
            }
            WhenFull::RecycleOldest | WhenFull::Skip => {
                self.stats.skipped += 1;
                PushOutcome::Skipped
            }
            WhenFull::Reject => {
                self.stats.rejected += 1;
                PushOutcome::Rejected
            }
        }
    }

    /// Iterates every unread event for `sub` in push order and marks them read for `sub`.
    /// Never allocates.
    pub fn read(&mut self, sub: Subscriber<T>) -> ReadIter<'_, T> {
        assert_eq!(sub.queue_id, self.id, "subscriber used with a different EventQueue");
        self.retire_seen();
        let start = self.cursors[sub.index].max(self.first_seq);
        let end = self.next_seq;
        self.cursors[sub.index] = end;
        ReadIter { queue: self, cur: start, end }
    }

    /// Pops one unread event for `sub` by cloning `T`, releasing the borrow on `self` between
    /// iterations so callers can invoke `&mut World` methods freely. Never allocates if `T::clone`
    /// does not allocate.
    pub fn pop_for(&mut self, sub: Subscriber<T>) -> Option<T>
    where
        T: Clone,
    {
        assert_eq!(sub.queue_id, self.id, "subscriber used with a different EventQueue");
        self.retire_seen();
        let cur = self.cursors[sub.index].max(self.first_seq);
        if cur >= self.next_seq {
            return None;
        }
        let item = self.slot_at(cur).clone();
        self.cursors[sub.index] = cur + 1;
        self.retire_seen();
        Some(item)
    }

    /// Single-consumer FIFO drain by value, without allocating. Events are removed as they are
    /// taken; what the iterator does not reach stays queued. `clear` drops everything.
    pub fn drain(&mut self) -> Drain<'_, T> {
        self.retire_seen();
        Drain { queue: self }
    }

    /// Drops all currently buffered events without allocating.
    pub fn clear(&mut self) {
        let cap = self.slots.len();
        for _ in 0..self.len {
            self.slots[self.head] = None;
            if cap > 0 {
                self.head = (self.head + 1) % cap;
            }
        }
        self.head = 0;
        self.len = 0;
        self.first_seq = self.next_seq;
        for c in &mut self.cursors {
            *c = (*c).max(self.first_seq);
        }
        self.stats.pending = 0;
    }

    pub(crate) fn next_seq(&self) -> u64 {
        self.next_seq
    }

    pub(crate) fn consume_until(&mut self, sub: Subscriber<T>, end_seq: u64) {
        assert_eq!(sub.queue_id, self.id, "subscriber used with a different EventQueue");
        let target = end_seq.min(self.next_seq);
        if self.cursors[sub.index] < target {
            self.cursors[sub.index] = target;
        }
        self.retire_seen();
    }

    fn effective_first_seq(&self) -> u64 {
        match self.cursors.iter().copied().min() {
            Some(min_c) => min_c.max(self.first_seq).min(self.next_seq),
            None => self.first_seq,
        }
    }

    fn retire_seen(&mut self) {
        let Some(min_cursor) = self.cursors.iter().copied().min() else {
            return;
        };
        if min_cursor <= self.first_seq {
            return;
        }
        let retire_to = min_cursor.min(self.next_seq);
        let count = (retire_to - self.first_seq) as usize;
        let cap = self.slots.len();
        for _ in 0..count {
            self.slots[self.head] = None;
            self.head = (self.head + 1) % cap;
        }
        self.len -= count;
        self.first_seq = retire_to;
        self.stats.pending = self.len;
    }

    fn slot_at(&self, seq: u64) -> &T {
        let offset = (seq - self.first_seq) as usize;
        let idx = (self.head + offset) % self.slots.len();
        self.slots[idx].as_ref().expect("sequence in first_seq..next_seq must be occupied")
    }
}

/// Zero-allocation iterator over unread events for one [`Subscriber`].
pub struct ReadIter<'a, T> {
    queue: &'a EventQueue<T>,
    cur: u64,
    end: u64,
}

impl<'a, T> Iterator for ReadIter<'a, T> {
    type Item = &'a T;

    fn next(&mut self) -> Option<Self::Item> {
        if self.cur >= self.end {
            return None;
        }
        let item = self.queue.slot_at(self.cur);
        self.cur += 1;
        Some(item)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = (self.end - self.cur) as usize;
        (rem, Some(rem))
    }
}

impl<T> ExactSizeIterator for ReadIter<'_, T> {}
impl<T> FusedIterator for ReadIter<'_, T> {}

/// Zero-allocation draining iterator over an [`EventQueue`].
pub struct Drain<'a, T> {
    queue: &'a mut EventQueue<T>,
}

impl<T> Iterator for Drain<'_, T> {
    type Item = T;

    fn next(&mut self) -> Option<Self::Item> {
        if self.queue.len == 0 {
            return None;
        }
        let cap = self.queue.slots.len();
        let item = self.queue.slots[self.queue.head].take();
        self.queue.head = (self.queue.head + 1) % cap;
        self.queue.len -= 1;
        self.queue.first_seq += 1;
        self.queue.stats.pending = self.queue.len;
        item
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.queue.len, Some(self.queue.len))
    }
}

impl<T> ExactSizeIterator for Drain<'_, T> {}
impl<T> FusedIterator for Drain<'_, T> {}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::core::measure;

    #[test]
    fn single_consumer_drain_preserves_order_and_drops_once() {
        struct Tracked(u32, Rc<Cell<u32>>);
        impl Drop for Tracked {
            fn drop(&mut self) {
                self.1.set(self.1.get() + 1);
            }
        }

        let drops = Rc::new(Cell::new(0));
        let mut q = EventQueue::new(4, WhenFull::Reject);
        for i in 0..4 {
            assert_eq!(q.push(Tracked(i, Rc::clone(&drops))), PushOutcome::Stored);
        }
        assert_eq!(q.len(), 4);

        // Partial drain: take two and drop the iterator; the other two stay queued.
        {
            let mut d = q.drain();
            assert_eq!(d.next().unwrap().0, 0);
            assert_eq!(d.next().unwrap().0, 1);
        }
        assert_eq!((q.len(), drops.get()), (2, 2));
        assert_eq!(q.drain().next().unwrap().0, 2);
        assert_eq!(q.drain().next().unwrap().0, 3);
        assert!(q.drain().next().is_none());
        assert_eq!(drops.get(), 4);
    }

    #[test]
    fn full_queue_policies_count_every_drop() {
        // RecycleOldest keeps the newest `capacity` items in push order.
        let mut recycle = EventQueue::new(3, WhenFull::RecycleOldest);
        assert_eq!(recycle.push(10), PushOutcome::Stored);
        assert_eq!(recycle.push(20), PushOutcome::Stored);
        assert_eq!(recycle.push(30), PushOutcome::Stored);
        assert_eq!(recycle.push(40), PushOutcome::RecycledOldest);
        assert_eq!(recycle.push(50), PushOutcome::RecycledOldest);
        let st = recycle.stats();
        assert_eq!((st.pushed, st.recycled, st.skipped, st.rejected, st.dropped()), (5, 2, 0, 0, 2));
        assert_eq!(recycle.drain().collect::<Vec<_>>(), vec![30, 40, 50]);

        // Skip drops incoming items when full.
        let mut skip = EventQueue::new(2, WhenFull::Skip);
        assert_eq!(skip.push(1), PushOutcome::Stored);
        assert_eq!(skip.push(2), PushOutcome::Stored);
        assert_eq!(skip.push(3), PushOutcome::Skipped);
        let st = skip.stats();
        assert_eq!((st.pushed, st.recycled, st.skipped, st.rejected, st.dropped()), (2, 0, 1, 0, 1));
        assert_eq!(skip.drain().collect::<Vec<_>>(), vec![1, 2]);

        // Reject refuses incoming items and counts rejections.
        let mut reject = EventQueue::new(2, WhenFull::Reject);
        assert_eq!(reject.push(7), PushOutcome::Stored);
        assert_eq!(reject.push(8), PushOutcome::Stored);
        assert_eq!(reject.push(9), PushOutcome::Rejected);
        assert_eq!(reject.push(10), PushOutcome::Rejected);
        let st = reject.stats();
        assert_eq!((st.pushed, st.recycled, st.skipped, st.rejected, st.dropped()), (2, 0, 0, 2, 2));
        assert_eq!(reject.drain().collect::<Vec<_>>(), vec![7, 8]);
    }

    #[test]
    fn multiple_subscribers_each_see_every_event_once_and_retire_slots() {
        let mut q = EventQueue::new(3, WhenFull::Reject);
        let s1 = q.subscribe();
        let s2 = q.subscribe();

        for batch in 0..10u32 {
            let a = batch * 2;
            let b = a + 1;
            assert_eq!(q.push(a), PushOutcome::Stored);
            assert_eq!(q.push(b), PushOutcome::Stored);

            assert_eq!(q.read(s1).copied().collect::<Vec<_>>(), vec![a, b]);
            // Second read in the same step sees nothing new.
            assert_eq!(q.read(s1).count(), 0);
            // s2 has not read yet, so items are still retained for s2.
            assert_eq!(q.len(), 2);

            let mut s2_seen = Vec::new();
            while let Some(v) = q.pop_for(s2) {
                s2_seen.push(v);
            }
            assert_eq!(s2_seen, vec![a, b]);
            // Both subscribers consumed [a, b], so the ring is empty again.
            assert_eq!(q.len(), 0);
        }
        assert_eq!(q.stats().dropped(), 0);
    }

    #[test]
    fn push_read_pop_and_drain_do_not_allocate() {
        let mut q_sub = EventQueue::new(8, WhenFull::RecycleOldest);
        let s1 = q_sub.subscribe();
        let s2 = q_sub.subscribe();

        let mut q_drain = EventQueue::new(4, WhenFull::Reject);

        measure::section_begin();
        for i in 0..100u32 {
            q_sub.push(i);
            let mut sum = 0u32;
            for &v in q_sub.read(s1) {
                sum = sum.wrapping_add(v);
            }
            while let Some(v) = q_sub.pop_for(s2) {
                sum = sum.wrapping_add(v);
            }
            std::hint::black_box(sum);

            q_drain.push(i);
            q_drain.push(i + 1);
            for v in q_drain.drain() {
                std::hint::black_box(v);
            }
        }
        let allocs = measure::section_end();
        assert_eq!(allocs, 0);
    }
}
