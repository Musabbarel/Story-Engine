# Game rules as systems

A system is a piece of game logic with a declared time budget and rate, run by a scheduler on the fixed 60 Hz
step. Try a story condition first ([triggers](triggers.md)); use [Rules](game-loop.md) for ordinary game state. Use a system for a separate rate or budget in a scheduler you own.
A system without a `name`, `budget_us` and `rate` does not compile.

## Where it lives

| What | File |
|---|---|
| Systems of the test game | `engine/src/fps/stage/step.rs` |
| Scheduler and events | `story_engine::core::system`, `core::event` |
| Budget overrides | your own `budgets.ron` |
| Reference | [which rate](../ai/systems.md#decision-order-before-writing-a-system), [API](../ai/systems.md#api-summary), [report](../ai/systems.md#reading-the-timing-report-and-budgetsron) |

## Add a system

1. Generate a working module with its test.

~~~sh
story-engine new system guard_patrol target/guide
~~~

Expected output:

~~~text
wrote target/guide/guard_patrol.rs
add:      mod guard_patrol;
register: scheduler.add_system(guard_patrol::GuardPatrolSystem)?;
world:    impl AsMut<guard_patrol::GuardPatrolState> for your world, holding a GuardPatrolState::default()
~~~

2. Move the file into your game's `src/` and add the three lines it printed.
3. Replace the timer logic in `run` with your own.
4. Run `cargo test` for your game. The file's test must pass.

Generating the file alone runs nothing.

## Choose the rate

| The rule | Rate |
|---|---|
| Reacts to a moment: door, pickup, alarm | `Rate::Event` with an event queue |
| Slow awareness, ambient behaviour | `Rate::Hz(10)`; use `ctx.dt` |
| Player, camera, motion | `Rate::EveryStep` |

## To change this, edit that

| Effect | Where | Values |
|---|---|---|
| Time budget | `budget_us` in `SPEC`, or `budgets.ron` `{ "guard_patrol": 100 }` | microseconds, at least 1 |
| Rate | `rate` in `SPEC` | `Hz(1..=60)` |
| Pool or queue size and what happens when full | `Pool::new`, `EventQueue::new` | [pools](../ai/pools.md#rules) |

A step has 16667 µs. The repository target for all game and story code is 1000 µs.
Test with no event, one event, two subscribers and a full queue. The complete compiled program is
`cargo run -p story-engine --example systems`.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0300 | `Hz(0)`, above 60, or wrong registration method | use `add_event_system` for `Rate::Event` |
| E0301, E0302 | empty name, zero budget, duplicate name | fix the `SPEC` |
| E0303 to E0306 | budget file missing, broken, unknown name or bad value | the message lists valid names |
| `over` above 0 in the report | a run took longer than its budget | make it cheaper; do not just raise the budget |
| Allocations above 0 | the system creates a `Vec` or `String` each step | reuse one made at setup |
