# Gameplay Systems and Events

Files: `engine/src/core/system.rs`, `engine/src/core/event.rs`. Pools: see `pools.md`. Arenas and fixed step: see `core.md`.

Every gameplay system must declare its cost and bounds up front in `SystemSpec`. Omitting any field (`name`, `budget_us`, `rate`, `capacity`, `when_full`) fails at compile time (`SystemSpec` does not implement `Default`).

## Decision Order Before Writing a System

Walk these four questions in order and stop at the cheapest tier that works:

1. **Is an event enough?** (`Rate::Event`)
   Doors, dialogue triggers, item pickups, glass shattering, quest flags, alarms, and UI notifications do nothing on 99% of frames. Put an `EventQueue<E>` in your world state and implement `EventSystem<W, E>`. When the queue has no unread events for that system, the scheduler skips it completely (`run_count` does not advance; idle check costs ~7.1 ns in `--release`).
2. **Is 10 Hz enough?** (`Rate::Hz(10)`)
   Guard awareness, ambient logic, distant NPC patrol, weather checks, and objective markers do not need 60 Hz updates. `Rate::Hz(1..=60)` staggers systems across the 60-step cycle so six `Hz(10)` systems run one per step instead of piling onto step 0. Non-divisors such as `Rate::Hz(7)` use an exact integer accumulator (700 runs over 6000 steps, zero float drift). Multiply rates by `ctx.dt` (simulated seconds since *this* system last ran), not `1.0 / 60.0`.
3. **Are only nearby objects enough?**
   Inside `Hz(n)` or `EveryStep` loops, reject distant objects first with squared distance (`dx * dx + dy * dy > RADIUS_SQ`). Avoid `sqrt` and raycasts on out-of-range objects.
4. **Does it really need every step?** (`Rate::EveryStep`)
   Reserve `Rate::EveryStep` for player movement, camera, physics integration, and active interpolation. Keep only *currently active* items in a dense `Pool<T>` and despawn or retire items as soon as they finish moving so stationary props cost zero loop iterations.

## API Summary

```rust
// Mandatory declaration on every system (no Default impl):
pub enum Rate { EveryStep, Hz(u32), Event }
pub struct SystemSpec {
    pub name: &'static str,
    pub budget_us: u32,
    pub rate: Rate,
    pub capacity: usize,
    pub when_full: WhenFull,
}
pub struct StepContext { pub step: u64, pub dt: f32, pub step_dt: f32 }

pub trait System<W> {
    const SPEC: SystemSpec;
    fn run(&mut self, world: &mut W, ctx: StepContext);
}
pub trait EventSystem<W, E> {
    const SPEC: SystemSpec;
    fn queue(world: &W) -> &EventQueue<E>;
    fn queue_mut(world: &mut W) -> &mut EventQueue<E>;
    fn run(&mut self, world: &mut W, sub: Subscriber<E>, ctx: StepContext);
}

// EventQueue<T>: allocated once, zero steady-state heap allocations.
EventQueue::<T>::new(capacity, when_full)      EventQueue::<T>::from_spec(&Sys::SPEC)
queue.push(event) -> PushOutcome               // Stored | RecycledOldest | Skipped | Rejected
queue.read(sub) -> ReadIter<'_, T>             // multi-subscriber exact-once FIFO (&T)
queue.pop_for(sub) -> Option<T>                // T: Clone; releases borrow between iterations
queue.drain() -> Drain<'_, T>                  // single-consumer FIFO by value; events not reached stay queued
queue.stats() -> EventStats                    // capacity, pending, peak, pushed, recycled, skipped, rejected, dropped()

// Scheduler<W>: deterministic registration order.
Scheduler::<W>::new() -> Scheduler<W>                                 // empty; also Default
sched.add_system(sys) -> Result<(), AngineError>                     // E0300..E0302
sched.add_event_system(&mut world, sys) -> Result<Subscriber<E>, AngineError>
sched.apply_budgets(path: Option<&Path>) -> Result<(), AngineError>  // E0303..E0306
sched.load_budgets_str(ron_text, source) -> Result<(), AngineError>
sched.step(&mut world)                                               // zero heap allocations
sched.timings() / sched.timing_by_name(name) / sched.budget_deviations() / sched.format_report()
```

### Event Lifetime Across the Fixed Step

Each subscriber registered via `add_event_system` (or `queue.subscribe()`) gets its own cursor:
- Events pushed before `sched.step(&mut world)` or by an earlier system in step `k` are delivered in step `k` to every subscriber registered after the producer.
- Events pushed *after* a subscriber already ran in step `k` remain buffered and are delivered to that subscriber on step `k + 1`.
- Every subscriber sees each surviving event **exactly once**, in push order. Once all registered subscribers pass an event, its ring slot is retired automatically.

## Wrong vs. Right

### Pair 1: Polling State Every Step vs. `Rate::Event`

**Wrong** — scans every door 60 times per second even when nothing happened for minutes:

```rust
// WRONG: wastes CPU every step polling unchanged flags.
impl System<World> for BadDoorSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "bad_door", budget_us: 50, rate: Rate::EveryStep, capacity: 32, when_full: WhenFull::Reject,
    };
    fn run(&mut self, world: &mut World, _ctx: StepContext) {
        for door in &mut world.doors {
            if door.unlock_requested {
                door.locked = false;
                door.unlock_requested = false;
            }
        }
    }
}
```

**Right** — runs only on the exact step an event is pushed, and touches only the affected door:

```rust
// RIGHT: 0 runs on quiet frames; multiple systems can subscribe to UnlockDoor independently.
impl EventSystem<World, UnlockDoor> for DoorUnlockSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "door_unlock", budget_us: 30, rate: Rate::Event, capacity: 16, when_full: WhenFull::Reject,
    };
    fn queue(w: &World) -> &EventQueue<UnlockDoor> { &w.unlock_events }
    fn queue_mut(w: &mut World) -> &mut EventQueue<UnlockDoor> { &mut w.unlock_events }
    fn run(&mut self, world: &mut World, sub: Subscriber<UnlockDoor>, _ctx: StepContext) {
        for ev in world.unlock_events.read(sub) {
            world.doors[ev.door_id].locked = false;
        }
    }
}
```

### Pair 2: `EveryStep` Heap Scratch + Full Scan vs. `Rate::Hz(10)` + Squared Radius

**Wrong** — allocates a `Vec` inside `run` (breaks the zero-allocation rule), uses `sqrt` on every NPC at 60 Hz, and hardcodes `1.0 / 60.0`:

```rust
// WRONG: heap allocation per step, 60 Hz on background AI, unnecessary sqrt.
fn run(&mut self, world: &mut World, _ctx: StepContext) {
    let mut nearby = Vec::new(); // BUG: heap allocation inside step!
    for (i, g) in world.guards.iter().enumerate() {
        let dist = ((g.pos[0] - world.player[0]).powi(2) + (g.pos[1] - world.player[1]).powi(2)).sqrt();
        if dist <= 12.0 { nearby.push(i); }
    }
    for i in nearby { world.guards[i].alert += 0.5 * (1.0 / 60.0); }
}
```

**Right** — runs at `Rate::Hz(10)` (staggered automatically), rejects distant guards with squared distance in place, allocates 0 bytes, and scales by `ctx.dt`:

```rust
// RIGHT: 6x fewer runs, staggered across steps, zero heap allocations, no sqrt.
fn run(&mut self, world: &mut World, ctx: StepContext) {
    const NEAR_SQ: f32 = 12.0 * 12.0;
    let [px, py] = world.player;
    for guard in &mut world.guards {
        let (dx, dy) = (guard.pos[0] - px, guard.pos[1] - py);
        if dx * dx + dy * dy <= NEAR_SQ {
            guard.alert = (guard.alert + 0.5 * ctx.dt).min(1.0);
        }
    }
}
```

## Reading the Timing Report and `budgets.ron`

```text
steps: 600
system             rate           runs   over budget_us   last_us   mean_us    p99_us    max_us
gate_unlock        Event             2      0        30      0.16      0.41      0.67      0.67
guard_look         Hz(10)          100      0       100      0.06      0.07      0.16      0.23
barrier_slide      EveryStep       600      0        40      0.05      0.05      0.06      0.24
budget deviations (1):
  guard_look: declared 80 us -> effective 100 us (+20 us)
```

- `runs`: actual executions. Over 600 steps (10 s), `EveryStep` ran 600 times, `Hz(10)` ran 100 times, and `Event` ran only on the 2 steps where events arrived.
- `over`: number of runs whose duration exceeded `budget_us`. Over-budget runs never alter or skip game logic; they are reported so regressions are visible immediately.
- `last_us / mean_us / p99_us / max_us`: microseconds per execution (`p99_us` uses a fixed 256-sample ring buffer; `max_us` is the all-time peak since registration or `reset_timings()`). Measured scheduler overhead in `--release` (3 x 500,000 steps x 8 systems) is ~108 ns (`0.11 us`) per executed system and ~7.1 ns (`0.007 us`) per skipped empty-queue `Event` system.
- `budget deviations`: optional `budgets.ron` (`{ "guard_look": 100 }`) overrides `budget_us` by system name. Unknown names (`E0305`), invalid values (`E0306`), syntax/duplicate-key errors (`E0304`), and unreadable files (`E0303`) fail loudly. Every override differing from `SPEC.budget_us` appears in `budget_deviations()` and `format_report()` so budgets cannot be raised silently.

## Error codes (E0300-E0306)

| Code | Name | Cause | Fix |
|---|---|---|---|
| E0300 | system_rate_invalid | `Hz(0)`, `Hz` above 60, or `Rate::Event` used with the wrong registration method | `Rate::EveryStep` or `Rate::Hz(1..=60)` with `add_system`; `Rate::Event` with `add_event_system` |
| E0301 | system_spec_invalid | empty name, `budget_us` of 0, or an event system bound to a zero-capacity queue | non-empty name, `budget_us >= 1`, queue capacity >= 1 |
| E0302 | system_name_duplicate | two systems with the same `SystemSpec::name` | give every system a unique name |
| E0303 | budget_file_unreadable | `budgets.ron` cannot be opened or read | check path and permissions, or pass `None` |
| E0304 | budget_file_invalid | not a valid RON map of unique system names to integer microseconds | fix syntax or the duplicate key: `{ "door": 80, "patrol": 200 }` |
| E0305 | budget_unknown_system | `budgets.ron` names a system that is not registered | use a registered name (listed in the error) or delete the entry |
| E0306 | budget_value_invalid | a budget is zero, negative, or above `u32::MAX` | integer microseconds >= 1 (a 60 Hz step is 16667 us) |

`angine explain E0305` prints the same cause and fix.

## Complete Example (compiled: `cargo run -p angine-engine --example systems`)

```rust
//! Run: cargo run -p angine-engine --example systems
use angine_engine::core::event::{EventQueue, Subscriber};
use angine_engine::core::measure::{self, CountingAlloc};
use angine_engine::core::pool::{Pool, WhenFull};
use angine_engine::core::system::{EventSystem, Rate, Scheduler, StepContext, System, SystemSpec};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[derive(Clone, Copy)]
struct PassportStamped { gate_id: usize }
struct Guard { pos: [f32; 2], alert: f32 }
struct MovingBarrier { gate_id: usize, open_fraction: f32 }

struct CheckpointWorld {
    player_pos: [f32; 2],
    guards: [Guard; 4],
    gate_open: [f32; 2],
    active_barriers: Pool<MovingBarrier>,
    stamped: EventQueue<PassportStamped>,
}

struct GateUnlockSystem;
impl EventSystem<CheckpointWorld, PassportStamped> for GateUnlockSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "gate_unlock", budget_us: 30, rate: Rate::Event, capacity: 8, when_full: WhenFull::Reject,
    };
    fn queue(w: &CheckpointWorld) -> &EventQueue<PassportStamped> { &w.stamped }
    fn queue_mut(w: &mut CheckpointWorld) -> &mut EventQueue<PassportStamped> { &mut w.stamped }
    fn run(&mut self, world: &mut CheckpointWorld, sub: Subscriber<PassportStamped>, _ctx: StepContext) {
        for ev in world.stamped.read(sub) {
            let start = world.gate_open[ev.gate_id];
            let _ = world.active_barriers.spawn(MovingBarrier { gate_id: ev.gate_id, open_fraction: start });
        }
    }
}

struct GuardLookSystem;
impl System<CheckpointWorld> for GuardLookSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "guard_look", budget_us: 80, rate: Rate::Hz(10), capacity: 4, when_full: WhenFull::Reject,
    };
    fn run(&mut self, world: &mut CheckpointWorld, ctx: StepContext) {
        const NEAR_SQ: f32 = 12.0 * 12.0;
        let [px, py] = world.player_pos;
        for guard in &mut world.guards {
            let (dx, dy) = (guard.pos[0] - px, guard.pos[1] - py);
            if dx * dx + dy * dy <= NEAR_SQ {
                guard.alert = (guard.alert + 0.5 * ctx.dt).min(1.0);
            }
        }
    }
}

struct BarrierSlideSystem;
impl System<CheckpointWorld> for BarrierSlideSystem {
    const SPEC: SystemSpec = SystemSpec {
        name: "barrier_slide", budget_us: 40, rate: Rate::EveryStep, capacity: 4, when_full: WhenFull::RecycleOldest,
    };
    fn run(&mut self, world: &mut CheckpointWorld, ctx: StepContext) {
        let gate_open = &mut world.gate_open;
        world.active_barriers.retain(|_, b| {
            b.open_fraction = (b.open_fraction + 1.5 * ctx.dt).min(1.0);
            gate_open[b.gate_id] = b.open_fraction;
            b.open_fraction < 1.0
        });
    }
}

fn main() {
    let mut world = CheckpointWorld {
        player_pos: [0.0, 2.0],
        guards: [
            Guard { pos: [1.5, 3.0], alert: 0.0 },
            Guard { pos: [-2.0, 4.0], alert: 0.0 },
            Guard { pos: [45.0, 30.0], alert: 0.0 },
            Guard { pos: [-60.0, 15.0], alert: 0.0 },
        ],
        gate_open: [0.0; 2],
        active_barriers: Pool::new(BarrierSlideSystem::SPEC.capacity, BarrierSlideSystem::SPEC.when_full),
        stamped: EventQueue::from_spec(&GateUnlockSystem::SPEC),
    };
    let mut sched = Scheduler::new();
    sched.add_event_system(&mut world, GateUnlockSystem).expect("register gate_unlock");
    sched.add_system(GuardLookSystem).expect("register guard_look");
    sched.add_system(BarrierSlideSystem).expect("register barrier_slide");
    sched.load_budgets_str(r#"{ "guard_look": 100 }"#, "budgets.ron").expect("apply budgets.ron");

    measure::section_begin();
    for step in 0..600u32 {
        if step == 30 || step == 240 {
            world.stamped.push(PassportStamped { gate_id: (step == 240) as usize });
        }
        sched.step(&mut world);
    }
    let allocs = measure::section_end();
    assert_eq!(allocs, 0);
    print!("{}", sched.format_report());
    println!("allocs in 600 steps: {allocs}");
}
```
