# Add a game rule

Try a story condition first. For a rule needing its own state, generate a module in an empty location.

~~~sh
story-engine new system bell target/guide
~~~

Open `target/guide/bell.rs`. Move it into your game source and declare `mod bell;`
in the parent module. Adapt its world and test. Register the system as in
[the systems example](../../engine/examples/systems.rs). Generating the file alone schedules nothing.

For a doorbell use an event. For distant awareness try 10 Hz. Use every step for motion.
Set `name`, `budget_us` and `rate` in `SystemSpec`. Choose capacity and full behavior
on the queue or [pool](../ai/pools.md#rules). Resolve names during loading.
Test no event, one press, two subscribers and overflow. Inspect the timing report.
See [rate selection](../ai/systems.md#decision-order-before-writing-a-system) and [API](../ai/systems.md#api-summary).
