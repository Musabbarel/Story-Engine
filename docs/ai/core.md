# Core: arenas and fixed step

Files: `engine/src/core/arena.rs`, `engine/src/core/step.rs`. Pools: see `pools.md`. Input: see `input.md`.

## Arenas

Bump allocators with a fixed capacity. They never grow and never run destructors.

```rust
FrameArena::new(capacity_bytes)      ZoneArena::new(capacity_bytes)
arena.alloc(value: T) -> Result<&mut T, ArenaFull>
arena.alloc_slice_copy(&[T]) -> Result<&mut [T], ArenaFull>      // T: Copy
frame_arena.reset()                  zone_arena.free_all()       // both take &mut self
arena.used(), arena.capacity(), arena.high_water()
EngineError::from(ArenaFull)         // E0200 in the fixed error format
```

- `FrameArena`: scratch for one frame. Call `reset()` once per frame. `reset` needs `&mut self`, so the
  compiler rejects it while any reference from `alloc` is alive. Using a frame reference after reset does
  not compile.
- `ZoneArena`: for data that lives as long as a level or zone; freed as a whole by `free_all()` or drop.
- Alignment is correct for any `T` (the real address is aligned, not just the offset).
- Types that need `Drop` (`String`, `Vec`, `Box`, ...) are rejected at compile time with
  `arena types must not need Drop`. Copy plain data in, or keep the owner elsewhere.
- Exhaustion returns `ArenaFull { requested, align, used, capacity }` (no heap use to build it). A failed
  request consumes nothing. Use `high_water()` to choose a capacity from a real run.
- Memory is not zeroed or cleared on reset; only values you wrote are meaningful.

## Fixed step

```rust
FixedStep::new()
step.advance(frame_time: Duration) -> StepPlan { steps: u32, alpha: f32 }
step.total_steps(), step.dropped_steps(), FixedStep::dt_seconds()   // constants: STEP_HZ = 60, MAX_STEPS_PER_FRAME = 4
```

- Call `advance` once per rendered frame with the real frame time, run `plan.steps` simulation steps,
  then render with `plan.alpha` (0..1, position between the previous and next step) for interpolation.
- At most 4 steps per frame. If more are due (a hitch), the extra whole steps are dropped, not simulated
  later, and counted in `dropped_steps()`. Report that counter; non-zero means the game fell behind.
- Time is integer (ns x 60 per step): exactly 60 steps per second, no float drift.

## Example (compiled: `cargo run -p story-engine --example core`)

```rust
//! Frame arena and fixed step example. Run: cargo run -p story-engine --example core
use std::time::Duration;

use story_engine::core::arena::FrameArena;
use story_engine::core::error::EngineError;
use story_engine::core::step::FixedStep;

fn main() {
    let mut arena = FrameArena::new(4096);
    let mut step = FixedStep::new();

    // Frame times: normal, fast, and one 200 ms hitch.
    for frame_ms in [16u64, 8, 8, 200] {
        let plan = step.advance(Duration::from_millis(frame_ms));
        for i in 0..plan.steps {
            // Per-step scratch lives until `reset`. References cannot survive the reset.
            let scratch = arena.alloc_slice_copy(&[i, i + 1]).expect("fits");
            assert_eq!(scratch.len(), 2);
        }
        println!(
            "frame {frame_ms:>3} ms: {} steps, alpha {:.2}, arena used {} B",
            plan.steps,
            plan.alpha,
            arena.used()
        );
        arena.reset();
    }
    println!(
        "total steps {}, dropped steps {}, arena high water {} B",
        step.total_steps(),
        step.dropped_steps(),
        arena.high_water()
    );

    // Exhaustion is an error, never a silent grow.
    let tiny = FrameArena::new(8);
    tiny.alloc(1u64).unwrap();
    let err: EngineError = tiny.alloc(1u64).unwrap_err().into();
    println!("{err}");
}
```

Output:

```
frame  16 ms: 0 steps, alpha 0.96, arena used 0 B
frame   8 ms: 1 steps, alpha 0.44, arena used 8 B
frame   8 ms: 0 steps, alpha 0.92, arena used 0 B
frame 200 ms: 4 steps, alpha 0.92, arena used 32 B
total steps 5, dropped steps 8, arena high water 32 B
E0200 arena_exhausted  8 bytes (align 8)
  ölçülen: used 8 + request 8   sınır: capacity 8
  düzelt: Raise the arena capacity at construction, or allocate less per frame. `high_water()` shows the real peak.
  bilgi: story-engine explain E0200
```

## Measuring allocations

`engine/src/core/measure.rs`. Counts heap allocations so "no allocation inside a frame" can be checked.

```rust
#[global_allocator]
static ALLOC: story_engine::core::measure::CountingAlloc = story_engine::core::measure::CountingAlloc;

measure::section_begin();           // start counting on this thread, counter = 0
/* ... code under test ... */
let allocs: u64 = measure::section_end();   // stop counting, return allocations since section_begin
```

- Install `CountingAlloc` only in binaries and tests that measure (`story-engine` does; the engine test build does).
  Without it installed, `section_end()` always returns 0, which proves nothing.
- Counts `alloc`, `alloc_zeroed` and `realloc` (a growing `Vec` counts each regrow). Frees are not counted.
- Scope limits: Rust heap allocations on the thread that called `section_begin`, only. Other threads and
  allocations made by C code (GPU driver, validation layer) are not seen. Sections do not nest: a second
  `section_begin` resets the counter.
- `story-engine bench` wraps `render_frame` in a section and reports `allocs.per_frame_max` and `allocs.total`.
