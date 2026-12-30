//! Fixed-capacity pool with generational handles.
//!
//! * All storage is allocated in `Pool::new`. `spawn`, `despawn` and `get` never allocate.
//! * Active items are dense and contiguous (`as_slice`), despawn is swap-remove.
//! * A handle is `(slot index, generation)`, typed per `T`. A stale handle returns `None`,
//!   also after the slot was recycled.
//! * Generation wrap: a slot's generation is a `u32` that grows by one on every despawn. When a slot
//!   reaches `u32::MAX` it is retired instead of reused, so an old handle can never alias a new item.
//!   Retired slots shrink the usable capacity (`stats().retired`); that takes 2^32 despawns of one slot.
//! * Oldest-first recycling is O(1): live slots sit in a doubly linked list in spawn order.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// What a full pool does on `spawn`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhenFull {
    /// Despawn (drop) the oldest live item and reuse its slot.
    RecycleOldest,
    /// Return `None`.
    Skip,
    /// Return `None` and count it in `stats().rejected`.
    Reject,
}

const NIL: u32 = u32::MAX;

/// Typed handle. Handles of different pools (different `T`) do not mix.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(bound = "")]
pub struct Handle<T> {
    index: u32,
    generation: u32,
    _t: PhantomData<fn() -> T>,
}

impl<T> Handle<T> {
    /// Number of the slot, below the pool's capacity and fixed while the item lives. For arrays kept
    /// beside a pool.
    pub fn slot(self) -> usize {
        self.index as usize
    }
}

impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Handle<T> {}
impl<T> PartialEq for Handle<T> {
    fn eq(&self, o: &Self) -> bool {
        self.index == o.index && self.generation == o.generation
    }
}
impl<T> Eq for Handle<T> {}
impl<T> Hash for Handle<T> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        (self.index, self.generation).hash(h);
    }
}
impl<T> fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Handle({}v{})", self.index, self.generation)
    }
}

#[derive(Clone, Copy)]
struct Slot {
    generation: u32,
    /// Index into the dense arrays while live.
    dense: u32,
    /// Age list (live) or free list (`next` only, when free).
    prev: u32,
    next: u32,
    live: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolStats {
    pub capacity: usize,
    pub active: usize,
    /// Highest `active` ever seen.
    pub peak: usize,
    /// Items dropped by `RecycleOldest`.
    pub recycled: u64,
    /// Spawns refused by `Reject`.
    pub rejected: u64,
    /// Slots permanently retired after generation wrap.
    pub retired: usize,
}

pub struct Pool<T> {
    slots: Vec<Slot>,
    items: Vec<T>,
    dense_to_slot: Vec<u32>,
    free_head: u32,
    oldest: u32,
    newest: u32,
    policy: WhenFull,
    stats: PoolStats,
}

impl<T> Pool<T> {
    /// Allocates everything now. Panics if `capacity >= u32::MAX`.
    pub fn new(capacity: usize, policy: WhenFull) -> Self {
        assert!(capacity < NIL as usize, "pool capacity must be below u32::MAX");
        let slots = (0..capacity as u32)
            .map(|i| Slot {
                generation: 0,
                dense: NIL,
                prev: NIL,
                next: if i + 1 < capacity as u32 { i + 1 } else { NIL },
                live: false,
            })
            .collect();
        Self {
            slots,
            items: Vec::with_capacity(capacity),
            dense_to_slot: Vec::with_capacity(capacity),
            free_head: if capacity > 0 { 0 } else { NIL },
            oldest: NIL,
            newest: NIL,
            policy,
            stats: PoolStats { capacity, ..PoolStats::default() },
        }
    }

    pub fn stats(&self) -> PoolStats {
        PoolStats { active: self.items.len(), ..self.stats }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Adds a full value. When the pool is full the policy decides; on `None` the value is dropped.
    pub fn spawn(&mut self, value: T) -> Option<Handle<T>> {
        while self.free_head == NIL {
            match self.policy {
                WhenFull::RecycleOldest if self.oldest != NIL => {
                    let dense = self.slots[self.oldest as usize].dense as usize;
                    drop(self.remove_dense(dense));
                    self.stats.recycled += 1;
                }
                WhenFull::Reject => {
                    self.stats.rejected += 1;
                    return None;
                }
                _ => return None,
            }
        }
        let index = self.free_head;
        let tail = self.newest;
        let dense = self.items.len() as u32;
        let s = &mut self.slots[index as usize];
        self.free_head = s.next;
        *s = Slot { generation: s.generation, dense, prev: tail, next: NIL, live: true };
        let generation = s.generation;
        if tail != NIL {
            self.slots[tail as usize].next = index;
        } else {
            self.oldest = index;
        }
        self.newest = index;
        self.items.push(value);
        self.dense_to_slot.push(index);
        self.stats.peak = self.stats.peak.max(self.items.len());
        Some(Handle { index, generation, _t: PhantomData })
    }

    /// Removes the item and returns it. `None` for a stale handle.
    pub fn despawn(&mut self, h: Handle<T>) -> Option<T> {
        let dense = self.dense_of(h)?;
        Some(self.remove_dense(dense))
    }

    pub fn get(&self, h: Handle<T>) -> Option<&T> {
        self.dense_of(h).map(|d| &self.items[d])
    }

    pub fn get_mut(&mut self, h: Handle<T>) -> Option<&mut T> {
        let d = self.dense_of(h)?;
        Some(&mut self.items[d])
    }

    pub fn contains(&self, h: Handle<T>) -> bool {
        self.dense_of(h).is_some()
    }

    /// Handle of the item at dense position `i`.
    fn handle_at(&self, i: usize) -> Handle<T> {
        let index = self.dense_to_slot[i];
        Handle { index, generation: self.slots[index as usize].generation, _t: PhantomData }
    }

    /// The active items, contiguous. Order changes on despawn (swap-remove).
    pub fn as_slice(&self) -> &[T] {
        &self.items
    }

    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.items
    }

    pub fn iter(&self) -> impl Iterator<Item = (Handle<T>, &T)> {
        self.items.iter().enumerate().map(|(i, t)| (self.handle_at(i), t))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Handle<T>, &mut T)> {
        let (slots, map) = (&self.slots, &self.dense_to_slot);
        self.items.iter_mut().enumerate().map(move |(i, t)| {
            let index = map[i];
            (Handle { index, generation: slots[index as usize].generation, _t: PhantomData }, t)
        })
    }

    /// Keeps the items for which `keep` returns true and despawns the rest, visiting each item
    /// once. This is the safe way to despawn while iterating. Visit order is not spawn order.
    pub fn retain(&mut self, mut keep: impl FnMut(Handle<T>, &mut T) -> bool) {
        let mut i = 0;
        while i < self.items.len() {
            let h = self.handle_at(i);
            if keep(h, &mut self.items[i]) {
                i += 1;
            } else {
                // The last item is swapped into `i` and has not been visited yet.
                drop(self.remove_dense(i));
            }
        }
    }

    /// Despawns everything, oldest first.
    pub fn clear(&mut self) {
        while self.oldest != NIL {
            let dense = self.slots[self.oldest as usize].dense as usize;
            drop(self.remove_dense(dense));
        }
    }

    fn dense_of(&self, h: Handle<T>) -> Option<usize> {
        let s = self.slots.get(h.index as usize)?;
        (s.live && s.generation == h.generation).then_some(s.dense as usize)
    }

    fn remove_dense(&mut self, dense: usize) -> T {
        let index = self.dense_to_slot[dense];
        let Slot { prev, next, .. } = self.slots[index as usize];
        // Unlink from the age list.
        if prev != NIL {
            self.slots[prev as usize].next = next;
        } else {
            self.oldest = next;
        }
        if next != NIL {
            self.slots[next as usize].prev = prev;
        } else {
            self.newest = prev;
        }
        let value = self.items.swap_remove(dense);
        self.dense_to_slot.swap_remove(dense);
        if let Some(&moved) = self.dense_to_slot.get(dense) {
            self.slots[moved as usize].dense = dense as u32;
        }
        let s = &mut self.slots[index as usize];
        s.live = false;
        if s.generation == u32::MAX {
            self.stats.retired += 1;
        } else {
            s.generation += 1;
            s.next = self.free_head;
            self.free_head = index;
        }
        value
    }

    #[cfg(test)]
    fn set_generation_for_test(&mut self, h: Handle<T>, generation: u32) -> Handle<T> {
        self.slots[h.index as usize].generation = generation;
        Handle { generation, ..h }
    }
}

/// Store orders, never accept linked-list pointers from disk.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct PoolSave<T> {
    generations: Vec<u32>,
    dense: Vec<u32>,
    age: Vec<u32>,
    free: Vec<u32>,
    items: Vec<T>,
}

impl<T> Default for PoolSave<T> {
    fn default() -> Self {
        let [generations, dense, age, free] = [(); 4].map(|()| Vec::new());
        PoolSave { generations, dense, age, free, items: Vec::new() }
    }
}

/// `items` in the memory of `old`, with room for `room` from the first time on: a save that is made over an older
/// one allocates nothing.
pub(crate) fn refill<T>(mut old: Vec<T>, room: usize, items: impl IntoIterator<Item = T>) -> Vec<T> {
    old.clear();
    old.reserve(room);
    old.extend(items);
    old
}

/// [`refill`] for items with memory of their own: `make` gets the one that stood in the same place.
pub(crate) fn remake<T: Default, I>(
    mut old: Vec<T>,
    items: impl Iterator<Item = I>,
    make: impl Fn(T, I) -> T,
) -> Vec<T> {
    let mut n = 0;
    for item in items {
        if n == old.len() {
            old.push(T::default());
        }
        old[n] = make(std::mem::take(&mut old[n]), item);
        n += 1;
    }
    old.truncate(n);
    old
}

impl<T: Clone> Pool<T> {
    /// Every removal advances the generation or retires its slot.
    pub(crate) fn spawn_count(&self) -> u64 {
        self.slots.iter().map(|s| u64::from(s.generation)).sum::<u64>() + self.len() as u64 + self.stats.retired as u64
    }

    /// `old` is an earlier snapshot, for its memory.
    pub(crate) fn snapshot(&self, old: PoolSave<T>) -> PoolSave<T> {
        let room = self.slots.len();
        let chain = |list: Vec<u32>, mut slot| {
            let mut list = refill(list, room, []);
            while slot != NIL {
                list.push(slot);
                slot = self.slots[slot as usize].next;
            }
            list
        };
        PoolSave {
            generations: refill(old.generations, room, self.slots.iter().map(|s| s.generation)),
            dense: refill(old.dense, room, self.dense_to_slot.iter().copied()),
            age: chain(old.age, self.oldest),
            free: chain(old.free, self.free_head),
            items: refill(old.items, room, self.items.iter().cloned()),
        }
    }

    pub(crate) fn rebuild(&mut self, s: &PoolSave<T>) -> Option<()> {
        let n = self.slots.len();
        if s.generations.len() != n
            || s.items.len() > n
            || s.items.len() != s.dense.len()
            || s.age.len() != s.dense.len()
            || s.free.len() > n
        {
            return None;
        }
        let mut seen = vec![false; n];
        for (slot, &generation) in self.slots.iter_mut().zip(&s.generations) {
            slot.generation = generation;
        }
        for (i, &id) in s.dense.iter().enumerate() {
            let slot = self.slots.get_mut(id as usize)?;
            if slot.live {
                return None;
            }
            slot.live = true;
            slot.dense = i as u32;
        }
        for (live, list) in [(true, &s.age), (false, &s.free)] {
            for (i, &id) in list.iter().enumerate() {
                let slot = self.slots.get_mut(id as usize)?;
                if slot.live != live || std::mem::replace(&mut seen[id as usize], true) {
                    return None;
                }
                slot.prev = if i == 0 { NIL } else { list[i - 1] };
                slot.next = list.get(i + 1).copied().unwrap_or(NIL);
            }
        }
        for (used, slot) in seen.into_iter().zip(&self.slots) {
            if !used {
                if slot.generation != NIL || slot.live {
                    return None;
                }
                self.stats.retired += 1;
            }
        }
        self.oldest = s.age.first().copied().unwrap_or(NIL);
        self.newest = s.age.last().copied().unwrap_or(NIL);
        self.free_head = s.free.first().copied().unwrap_or(NIL);
        self.dense_to_slot.extend_from_slice(&s.dense);
        self.items.extend_from_slice(&s.items);
        self.stats.peak = self.items.len();
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::measure::{section_begin, section_end};
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn spawn_get_despawn_and_stale() {
        let mut p = Pool::new(4, WhenFull::Skip);
        let a = p.spawn(10).unwrap();
        let b = p.spawn(20).unwrap();
        assert_eq!((p.get(a), p.get(b)), (Some(&10), Some(&20)));
        assert_eq!(p.despawn(a), Some(10));
        assert_eq!(p.get(a), None);
        assert_eq!(p.despawn(a), None);
        let c = p.spawn(30).unwrap(); // reuses a's slot with a new generation
        assert_ne!(a, c);
        assert_eq!(p.get(a), None);
        assert_eq!(p.get(c), Some(&30));
        assert_eq!(p.get(b), Some(&20));
    }

    #[test]
    fn dense_swap_remove_keeps_mapping() {
        let mut p = Pool::new(8, WhenFull::Skip);
        let hs: Vec<_> = (0..5).map(|i| p.spawn(i).unwrap()).collect();
        p.despawn(hs[1]);
        p.despawn(hs[3]);
        assert_eq!(p.len(), 3);
        for (i, h) in hs.iter().enumerate() {
            assert_eq!(p.get(*h).copied(), if i == 1 || i == 3 { None } else { Some(i as i32) });
        }
        let mut seen: Vec<i32> = p.as_slice().to_vec();
        seen.sort();
        assert_eq!(seen, [0, 2, 4]);
        for (h, v) in p.iter() {
            assert_eq!(p.get(h), Some(v));
        }
    }

    #[test]
    fn policies_when_full() {
        let mut skip = Pool::new(2, WhenFull::Skip);
        skip.spawn(1);
        skip.spawn(2);
        assert!(skip.spawn(3).is_none());
        assert_eq!(skip.stats().rejected, 0);

        let mut rej = Pool::new(2, WhenFull::Reject);
        rej.spawn(1);
        rej.spawn(2);
        assert!(rej.spawn(3).is_none() && rej.spawn(4).is_none());
        assert_eq!(rej.stats().rejected, 2);
        assert_eq!(rej.stats().active, 2);

        let mut rec = Pool::new(3, WhenFull::RecycleOldest);
        let a = rec.spawn(1).unwrap();
        let b = rec.spawn(2).unwrap();
        let c = rec.spawn(3).unwrap();
        rec.despawn(b); // oldest is now a, then c
        let d = rec.spawn(4).unwrap(); // fills the free slot, no recycling
        assert_eq!(rec.stats().recycled, 0);
        let e = rec.spawn(5).unwrap(); // full: recycles a (oldest)
        assert_eq!((rec.get(a), rec.get(c).copied(), rec.get(d).copied()), (None, Some(3), Some(4)));
        assert_eq!(rec.get(e), Some(&5));
        rec.spawn(6).unwrap(); // recycles c
        assert_eq!(rec.get(c), None);
        let s = rec.stats();
        assert_eq!((s.recycled, s.active, s.peak), (2, 3, 3));
    }

    #[test]
    fn retain_despawns_while_iterating() {
        let mut p = Pool::new(10, WhenFull::Skip);
        let hs: Vec<_> = (0..10).map(|i| p.spawn(i).unwrap()).collect();
        let mut visits = 0;
        p.retain(|_, v| {
            visits += 1;
            *v += 100;
            *v % 2 == 0
        });
        assert_eq!(visits, 10);
        assert_eq!(p.len(), 5);
        assert!(p.as_slice().iter().all(|v| v % 2 == 0 && *v >= 100));
        assert_eq!(p.get(hs[1]), None);
        assert_eq!(p.get(hs[2]), Some(&102));
    }

    #[test]
    fn generation_wrap_retires_slot() {
        let mut p = Pool::new(2, WhenFull::Skip);
        let a = p.spawn(1).unwrap();
        let a = p.set_generation_for_test(a, u32::MAX);
        assert_eq!(p.despawn(a), Some(1));
        assert_eq!(p.stats().retired, 1);
        assert_eq!(p.get(a), None, "handle with max generation must stay stale");
        let b = p.spawn(2).unwrap();
        assert_ne!(b.index, a.index);
        assert!(p.spawn(3).is_none(), "retired slot is not reused: capacity shrank to 1");
    }

    #[test]
    fn drop_runs_exactly_once() {
        let drops = Rc::new(Cell::new(0));
        struct D(Rc<Cell<u32>>);
        impl Drop for D {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let mut p = Pool::new(2, WhenFull::RecycleOldest);
        let a = p.spawn(D(drops.clone())).unwrap();
        p.spawn(D(drops.clone()));
        p.spawn(D(drops.clone())); // recycles one
        assert_eq!(drops.get(), 1);
        let kept = p.despawn(a); // stale (recycled) or live, either way no double drop
        drop(kept);
        p.retain(|_, _| false);
        assert_eq!(drops.get(), 3);
        p.spawn(D(drops.clone()));
        drop(p);
        assert_eq!(drops.get(), 4);
    }

    #[test]
    fn zero_allocations_in_steady_state() {
        let mut p = Pool::new(64, WhenFull::RecycleOldest);
        let mut hs = [None; 64];
        section_begin();
        for round in 0..200u32 {
            for h in hs.iter_mut() {
                *h = p.spawn(round);
            }
            for h in hs.iter().flatten().step_by(3) {
                p.despawn(*h);
                p.get(*h);
            }
            for (_, v) in p.iter_mut() {
                *v += 1;
            }
            p.retain(|_, v| *v % 5 != 0);
        }
        assert_eq!(section_end(), 0);
    }
}
