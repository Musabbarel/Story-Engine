# Bake static light

The baker computes the light of walls, floors and fixed lamps once, on the CPU, and stores it in the level
package. It gives soft shadows and bounced light at almost no frame cost. It covers only static objects in
named zones, at most 8 zones; moving things get their light from probes.

## Where it lives

| What | File |
|---|---|
| What is baked | node extras `light_static: true` and `zone: "<name>"` in the level `.glb` (children inherit) |
| Lamps | glTF lights (KHR_lights_punctual) and emissive materials in the level |
| Settings of the test game | `packages()` in `game/src/main.rs`: sky `(0.5, 0.58, 0.75)`, 8 samples |
| Result | inside the `.pak` |
| Reference | [build](../ai/baking.md#build), [authoring](../ai/baking.md#authoring) |

## Bake a level

1. In the model tool, give the static level root the custom properties `light_static = true` and
   `zone = "yard"`, and export with custom properties included.
2. Add lights to the same zone.
3. Pack with a bake.

~~~sh
story-engine pack game/assets/test_world.glb --out target/world.pak --bake preview --json
~~~

4. Look at it in the game, or run the street demo, which builds, bakes and writes a picture to
   `target/shots/f4a-street.png`:

~~~sh
cargo run --release -p story-engine-pack --example baking
~~~

Use `--bake final` only for the finished game: it takes much longer. A second run with unchanged input reuses
the earlier light.

## Change the light

| To change | Edit | Values |
|---|---|---|
| Sharpness of shadows | `texels_per_metre` extra on an object | default 2 |
| Soft shadow edge | `light_size` extra on a light node | radius in metres |
| A lamp the story can switch | `light_layer = "lamp"` on the light or emitter | at most 2 names per zone |
| Sky light | `sky` in the bake settings | linear RGB |
| Noise | `samples` | preview 2, final 16, limit 4096 |
| Light bounces | bounce setting | preview 1, final 3 |
| Probe spacing | probe spacing setting | 3 m; less in small rooms |

Switch a baked lamp while playing with `light.set_switch("lamp", 0.0)` ([levels](../ai/render.md#levels)).
The test game has no switch. TODO(game-api)

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| Level is unlit after packing | no `--bake`, or no `light_static` and `zone` | add them |
| E0720 | bad setting, flat triangle, or the zone does not fit one 4096² atlas | fix the value, split the zone or lower `texels_per_metre` |
| Change does not show | the game reused a newer package | delete the `.pak` in `target/test-dunyasi/` |
| Speckles | too few samples | use more samples or `--bake final` |
| Dark patch beside a thin wall | probes blocked by the wall | smaller probe spacing |
| Emissive lamp glows but the room stays dark after a story switch | material emission is not switched | switch the material in code too |
