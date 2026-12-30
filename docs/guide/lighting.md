# Lights, sky and fog

A frame is lit by one `Environment` value that the game passes to the renderer: ambient light, one sun, up to
16 point or spot lights, one live shadow, sky, fog and the baked light of the level. You change it in code;
there is no lighting data file. Only one live shadow and one active lightmap set work at a time.

## Where it lives

| What | File |
|---|---|
| Daylight preset | `daylight()` in `engine/src/fps/draw.rs` |
| Test game lights, bloom, exposure | `game/src/view.rs` |
| Bake settings of the test game | `load` in `game/src/lib.rs` ([baking](baking.md)) |
| Lamps baked into the level | lights in the level `.glb` |
| Reference | [lighting](../ai/lighting.md#what-to-use) |

## Which light to use

| Light in the story | Use |
|---|---|
| fixed lamp, window light, room | bake it ([baking](baking.md)) |
| lamp that goes out | a second baked layer (`light_layer`) |
| torch, muzzle flash, headlights | a dynamic light in `env.lights` |
| moon or sun on moving things | `env.sun` |
| the lamp glass itself | material `emissive`; it lights nothing else |

## Change the sky, fog and daylight

1. In `Rules::loaded` ([game code](game-loop.md)), change the environment.

~~~rust
let env = &mut view.env;
env.fog = Some(Fog { density: 0.05, falloff: 0.1, height: 0.0 });
env.sky = Some(Sky {
    zenith: Vec3::new(0.01, 0.02, 0.05),
    horizon: Vec3::new(0.05, 0.07, 0.12),
    texture: None,
    stars: 0.5,
    moon: None,
});
env.sun = Some(Sun { direction: Vec3::new(0.45, 0.8, 0.4), color: Vec3::new(0.2, 0.25, 0.4) });
~~~

2. Import `glam::Vec3`. Add `Fog, Sky, Sun` to the `story_engine::render` import.
3. Build, then take a picture: `test-dunyasi --headless --frames 2 --screenshot target/night.png`.

The test game has a second environment, `view.other_env`, for the road and the lake. These lines type-check against the engine but were not run.

## Add a lamp that moves or switches

~~~rust
env.lights[0] = Some(Light {
    position,
    range: 6.0,
    color: Vec3::new(1.0, 0.5, 0.15) * 8.0, // brightness 1 m away
    spot: None,
});
~~~

Set the slot to `None` to switch it off. Keep a lamp at the same index while it is on. The complete compiled
program is `engine/examples/lighting.rs`:

~~~sh
cargo run -p story-engine --example lighting
~~~

To see the features live: `story-engine run --scene night` and use the number keys.

## To change this, edit that

| Effect | Field | Values |
|---|---|---|
| Overall brightness | `renderer.post.exposure` | test game 0.85 |
| Glow | `renderer.post.bloom` | `threshold`, `intensity`; test game 1.1, 0.3 |
| Unlit side of things | `ambient_sky`, `ambient_ground` | linear RGB |
| Sun | `sun.direction`, `sun.color` | direction toward the sun |
| Shadow of moving things | `shadow` | `Sun { radius, strength }` or `Light { index, strength }` (spot, outer angle up to 1.4) |
| Fog | `fog.density` | light left after d metres is exp(-density × d) |
| Lamp reach | `range` | keep it short: cost grows with it |

An object is lit by the 4 strongest lights that reach it. Costs are measured in the
[cost table](../ai/lighting.md#cost).

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0408 | a point light as shadow source | use a spot light |
| Big ground piece lit wrongly | it shares 4 lights | split it into pieces |
| No shadow | the item has `casts_shadow: false` or is out of range | set it, or shrink the distance |
| Shadow edges rough | large radius or angle | make them smaller |
| Metal is black | no reflection cubemap | bake the level, or lower `metallic` |
| Moon in the sky lights nothing | the sky disk is a picture | give `sun` the same direction |
