# Physics

The engine has rigid bodies with hinge, fixed and ball joints, ray and shape queries, and a capsule character
that walks, jumps and crouches. Steps are 1/60 s and deterministic. There are no soft bodies, ragdoll presets or
cloth.

## Where it lives

| What | File |
|---|---|
| Level collision | `collider` custom property in the level `.glb` |
| Player size and movement | `CharacterConfig`; the test game sets speed in `game/src/world.rs` |
| Bodies, joints, queries | your game code, `story_engine::physics` |
| Reference | [bodies](../ai/physics.md#bodies), [queries](../ai/physics.md#shapes-world-and-queries), [character](../ai/physics.md#character) |

## Give a level object collision

1. In the model tool add the custom property `collider` to the node: `box`, `sphere`, `capsule`, `hull`, `mesh`
   or `none`. Export with custom properties.
2. Run `story-engine check game/assets`. Expected: `0 errors`.
3. Walk into it in the game.

The collider takes its size from the mesh bounds. Use `box` for walls and furniture, `mesh` for floors and
stairs. A floor made of two separate boxes can catch moving bodies at the seam.

## Change the player's movement

~~~rust
let config = CharacterConfig { walk_speed: 3.3, jump_speed: 4.5, ..CharacterConfig::default() };
~~~

Change it where the game builds its `Walker` or `Character`. TODO(game-api)

| Field | Unit | Default |
|---|---|---|
| `radius`, `height`, `crouch_height` | m | 0.35, 1.8, 1.0 |
| `walk_speed`, `crouch_speed` | m/s | 4.5, 2.25 |
| `jump_speed` | m/s | 5.5 |
| `eye_height` | m | 1.65 |
| `step_height` | m | 0.3 |
| `slope_limit` | angle | 45° |
| `mass`, `push_force` | kg, N | 75, 300 |

## Add a pushable crate or a swinging door

Follow [add a prop that can be pushed](level.md#add-a-prop-that-can-be-pushed) and
[a door that needs a key](level.md#add-a-door-that-needs-a-key). In code a body is:

~~~rust
let desc = BodyDesc::dynamic(Shape::cuboid(Vec3::splat(0.25))?, 500.0, Pose::at(at))?;
let crate_body = bodies.spawn(&desc);
~~~

`spawn` returns `None` when the pool is full. The complete compiled program is:

~~~sh
cargo run -p story-engine --example physics
~~~

## To change this, edit that

| Effect | Field | Values |
|---|---|---|
| Weight | density in `BodyDesc::dynamic` | kg/m³; wood about 500 |
| Slide and bounce | `Material { friction, bounce }` | default 0.6, 0 |
| Thrown object passes walls | `fast: true` | bool |
| Debris ignores debris | `layers`, `collides_with` | bits |
| Door holds where left | `.friction(newton_metres)` on the hinge | N·m |
| Door range | `.limits(a, b)` | contains 0, within 175° |

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0500, E0501 | shape or hull invalid | positive sizes, hull of 4 to 32 points |
| E0502 to E0504 | character, body or joint value invalid | `story-engine explain <code>` |
| Door jams | it touches floor or frame | leave 2 cm |
| Objects pass through a thin wall | they move farther than their size per step | `fast: true` |
| `dropped_contacts` above 0 | too few contact slots | raise `BodiesConfig::contacts` |
| Player cannot climb a step | higher than 0.3 m | lower it or add a jump |
