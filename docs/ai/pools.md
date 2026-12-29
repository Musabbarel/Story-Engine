# Pools

`engine/src/core/pool.rs`. A `Pool<T>` holds game objects (bullets, enemies, particles) in fixed memory.
Capacity is chosen at construction; all storage is allocated then. `spawn`, `despawn`, `get`, `iter`,
`retain` never allocate (tested with the counting allocator).

## API

```rust
pub enum WhenFull { RecycleOldest, Skip, Reject }
pub struct Handle<T>;                       // Copy, Eq, Hash, typed per T
pub struct PoolStats { capacity, active, peak, recycled, rejected, retired }

Pool::<T>::new(capacity: usize, policy: WhenFull) -> Pool<T>   // panics if capacity >= u32::MAX
pool.spawn(value: T) -> Option<Handle<T>>
pool.despawn(h: Handle<T>) -> Option<T>        // None if stale; returns the value
pool.get(h) -> Option<&T>                      // O(1)
pool.get_mut(h) -> Option<&mut T>
pool.contains(h) -> bool
pool.as_slice() -> &[T]                        // active items, contiguous
pool.as_mut_slice() -> &mut [T]
pool.iter() -> impl Iterator<Item = (Handle<T>, &T)>
pool.iter_mut() -> impl Iterator<Item = (Handle<T>, &mut T)>
pool.retain(|handle, &mut item| -> bool)       // despawn the ones that return false
pool.clear()                                   // despawn all, oldest first
pool.len(), pool.is_empty(), pool.stats() -> PoolStats
```

## Rules

- `spawn` takes a complete value, so no field of a previous occupant can survive.
- Full pool, by policy: `RecycleOldest` drops the oldest live item and reuses its slot (counted in
  `recycled`); `Skip` returns `None`; `Reject` returns `None` and counts `rejected`. On `None` the value
  you passed is dropped. Read `stats().rejected` after a run: a non-zero value means the capacity is too small.
- "Oldest" means oldest by spawn time, found in O(1).
- A handle is stale after its item is despawned or recycled. `get` returns `None`; it never returns the
  new occupant of the slot. Handles of `Pool<A>` and `Pool<B>` are different types and do not compile together.
- Generation wrap: each slot has a `u32` generation that grows on every despawn. A slot that reaches
  `u32::MAX` is retired, not reused, so an old handle can never alias a new item. `stats().retired`
  counts retired slots; each one lowers the usable capacity by one (needs 2^32 despawns of the same slot).
- Active items are dense. Despawn is swap-remove, so the order of `as_slice` changes. Do not rely on order.
- Do not despawn inside `iter`/`iter_mut` (the borrow checker prevents it). Use `retain`, or collect handles
  into a fixed array first.
- `Drop` of `T` runs exactly once: on `despawn` (when you drop the returned value), on recycle, on
  `retain` false, `clear`, and when the pool is dropped.

## Example (compiled: `cargo run -p angine-engine --example pools`)

```rust
//! Pool example: bullets that expire. Run: cargo run -p angine-engine --example pools
use angine_engine::core::pool::{Pool, WhenFull};

struct Bullet {
    x: f32,
    ttl: u32,
}

fn main() {
    // Capacity is fixed here; nothing allocates after this line.
    let mut bullets: Pool<Bullet> = Pool::new(3, WhenFull::RecycleOldest);

    let first = bullets.spawn(Bullet { x: 0.0, ttl: 2 }).expect("capacity > 0");
    bullets.spawn(Bullet { x: 1.0, ttl: 5 });
    bullets.spawn(Bullet { x: 2.0, ttl: 5 });
    // Full: RecycleOldest drops the oldest bullet (`first`) and reuses its slot.
    bullets.spawn(Bullet { x: 3.0, ttl: 5 });
    assert!(bullets.get(first).is_none(), "stale handle returns None");

    for tick in 0..3 {
        for (_, b) in bullets.iter_mut() {
            b.x += 1.0;
        }
        // Despawn while iterating: use retain.
        bullets.retain(|_, b| {
            b.ttl = b.ttl.saturating_sub(1);
            b.ttl > 0 || b.x < 3.0
        });
        println!("tick {tick}: active {}", bullets.len());
    }
    let s = bullets.stats();
    println!("stats: active {} peak {} recycled {} rejected {}", s.active, s.peak, s.recycled, s.rejected);
}
```

Output:

```
tick 0: active 3
tick 1: active 3
tick 2: active 3
stats: active 3 peak 3 recycled 1 rejected 0
```
