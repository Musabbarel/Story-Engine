# Particles

Particles are small sprites for smoke, sparks, dust, rain and snow, simulated on the CPU in fixed pools. Each
effect is one data file. Particles do not collide with the level (only an optional floor height) and cast no
shadow.

## Where it lives

| What | File |
|---|---|
| Effects of the test game | `game/data/effects/*.ron` |
| More examples | `engine/examples/particles/effects/*.ron` |
| Who spawns them | explosives, materials table, game code |
| Reference | [effect files](../ai/particles.md#effect-files) |

## Change an effect

1. Open `spark.ron`.

~~~ron
(emission: Burst(10), shape: Sphere(0.03), life: (0.1,0.35), speed: (1.0,3.0), gravity: -9.81,
 size: [(0.,0.04),(1.,0.01)], colour: [(0.,(1.,0.9,0.5,1.)),(1.,(1.,0.4,0.,0.))], blend: Additive, layer: 1)
~~~

2. For more and longer sparks write `Burst(30)` and `life: (0.3,0.8)`.
3. Run `story-engine check game/data`. Expected: `0 errors, 0 warnings`.
4. Trigger it in the game (shoot a wall) and look. `cargo run -p story-engine --example particles` shows the
   examples.

## Add an effect

Save a new `.ron` in `data/effects/`, then add its name to the game's effect list in `game/src/content.rs`
and use it where needed (an explosive's `effect:`, `tables/materials.ron`, or code). TODO(game-api)

## To change this, edit that

| Effect | Field | Values |
|---|---|---|
| Amount | `emission` | `Burst(n)` or `Rate(n per second)` |
| Start area | `shape` | `Point`, `Sphere(r)`, `Box`, `Cone(angle)`, `Weather` |
| Lifetime | `life` | seconds, at most 3600 |
| Speed, direction | `speed`, `direction` | m/s |
| Fall or rise | `gravity` | negative falls |
| Drift | `wind`, `drag`, `curl` | |
| Size and colour over life | `size`, `colour` | 1 to 4 keys, age 0 to 1 |
| Glow | `blend: Additive` | or `Alpha` |
| Picture | `layer`, `frames` | 0 puff, 1 point, 2 rain streak, 3 fragment |
| Visible distance | `fade` | default (40, 60) m |
| Which effects survive | `priority` | 0 to 255 |

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E1100 to E1105 | effect or pool error | `story-engine explain <code>` |
| Effect cut off at screen edge | `radius` too small | raise it to the travel distance |
| Nothing visible | lifetime too short, alpha 0, or too far | check `life`, `colour`, `fade` |
| Rain stays in one place | `Weather` requires `Burst` | use `Burst` for weather |
