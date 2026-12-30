# Mirrors, ice, water and glass

A mirror material shows the real scene in a flat surface: ice, water, a window or a wall mirror. Only one
mirror plane per frame gets a picture; others show the sky or cubemap. A mirror does not show held items,
particles, bloom or another mirror.

## Where it lives

| What | Where |
|---|---|
| Turn mirrors on | `RenderConfig::mirror_scale` (0 = off, the default) |
| The material | `MaterialDesc::mirror` |
| Reference | [mirrors](../ai/materials.md#mirrors) |

## Add a mirror

1. In the game's `RenderConfig` set `mirror_scale: 0.5`. TODO(game-api)
2. Make the material.

~~~rust
let ice = renderer.create_material(&MaterialDesc {
    mirror: Some(Mirror { reflectance: 0.08, roughness: 0.05, distortion: 0.3 }),
    ..MaterialDesc::default()
})?;
~~~

3. Draw a flat object with it. The complete compiled program writes four pictures:

~~~sh
cargo run --release -p story-engine --example mirrors
~~~

Look at `target/shots/mirror_{ice,water,glass,wall}.png`.

For a level material from a package use `renderer.set_mirror(material, Some(..))`.

## To change this, edit that

| Surface | `reflectance` | With |
|---|---|---|
| Ice | 0.04 to 0.1 | scratches in the texture alpha, weak normal map |
| Water | 0.02 to 0.04 | dark `base_color`, normal map, `flow` |
| Glass | 0.04 to 0.25 | `opacity` |
| Wall mirror | 0.9 | dark `base_color` |

`roughness` blurs, `distortion` bends with the normal map. `renderer.mirror.max_distance` (100 m) limits the
picture; `0` turns it off.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0403 | `mirror_scale` is 0, or mirror with `alpha_cutoff` | set the scale; drop the cutoff |
| Shows only the sky | another, larger mirror plane won, or the eye is within 1 cm | turn the other off with `set_mirror(m, None)` |
| Back side empty on a flat mesh | one-sided | `double_sided: true` |
| Your own body missing in a mirror | it is not drawn | draw it with `in_mirrors: Only` |
