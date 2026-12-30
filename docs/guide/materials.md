# Surfaces and materials

A material decides how a surface is drawn: colour, texture, holes, see-through, glow, bumps, shine, mirror,
movement or your own shader. Level and prop materials come from the `.glb`; a game can also make materials in
code. Materials are fixed after creation, except the mirror setting.

## Where it lives

| What | File |
|---|---|
| Colours and textures | the model `.glb` ([models](models.md#change-its-colour)) |
| Glass, mirrors, custom options | `renderer.create_material` in your game code |
| What breaking or hitting a surface shows | `game/data/tables/materials.ron` |
| Custom shader | one `.glsl` file, compiled with `story-engine shader` |
| Reference | [materials](../ai/materials.md), [load resources](../ai/render.md#load-resources) |

## Change a colour or texture

Edit the model and pack again: [change its colour](models.md#change-its-colour). Materials become shiny
(`reflective`) when roughness is below 0.5, or with any metal and roughness below 1.

## Make a material in code

~~~rust
let pane = renderer.create_material(&MaterialDesc { opacity: Some(0.3), double_sided: true, ..Default::default() })?;
~~~

Use it on a `DrawItem`. This line is a fragment and needs a renderer; the complete program is
`cargo run -p story-engine-pack --example glass`.

| Option | Effect |
|---|---|
| `texture`, `base_color` | picture and linear tint; make one material per tint |
| `alpha_cutoff` | holes below this alpha; thin shapes about 0.3 |
| `opacity` | 0 clear to 1 solid |
| `double_sided` | draws back faces: leaves, cloth |
| `unlit` | no lighting: screens, signs |
| `emissive`, `emissive_texture` | glow; lights nothing else |
| `normal_map` | bumps; `+y` up, linear texture |
| `reflective` | `metallic`, `roughness` |
| `mirror` | shows the real scene ([mirrors](mirrors.md)) |
| `flow`, `wind` | scrolling water, swaying plants |
| `snap`, `affine` | retro jumping vertices and warped textures |

## Change what a hit or break shows

Edit the row of the material name in `game/data/tables/materials.ron`.

~~~ron
    glass: (effect: "dust_glass", sound: "glass"),
~~~

`effect` is a file name in `data/effects/`; `sound` is a name in `SOUNDS`. Which material a level object is
comes from its `break_material` property (`glass`, `wood`, `concrete`, `brick`, `ceramic`). `check` does not
validate this table; start the game.

## Add a custom shader

1. Write `game/shaders/stripes.glsl`.

~~~glsl
// params: 0 = stripes per metre
void material(in MaterialIn m, inout MaterialOut o) {
    float stripe = step(0.5, fract(m.world_pos.x * m.params[0]));
    o.base_color = mix(vec3(0.05), vec3(0.8, 0.6, 0.1), stripe);
}
~~~

2. Compile it. It needs `glslc`.

~~~sh
story-engine shader game/shaders/stripes.glsl --out target/stripes.spv
~~~

3. Load it in `RenderConfig::custom_shaders` and make a material with `custom:`
   ([full steps](../ai/materials.md#custom-material-shader)). TODO(game-api)

At most 8 shaders, 8 texture reads per pixel, no loops. Compile again after an engine update.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0403 | stale texture, layer out of range, normal map in an sRGB array, mirror without `mirror_scale` | the message names it |
| E0410, E0411 | shader error, or too many reads or a loop | fix the line shown |
| E0412 | missing or old `.spv` | compile again |
| E0413 | more than 8 shaders, or two with one name | rename or remove |
| Thin shape disappears far away | mips blur the alpha | lower `alpha_cutoff` to about 0.3 |
| Flat surface lit oddly with a normal map | uv triangles without area | fix the uv |
