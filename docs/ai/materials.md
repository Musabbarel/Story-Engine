# Materials

```rust
let wall = renderer.create_material(&MaterialDesc {
    texture: Some(Texture { array: bricks, layer: 2 }),
    normal_map: Some(NormalMap { texture: Texture { array: normals, layer: 2 }, strength: 1.0 }),
    ..MaterialDesc::default()
})?;
```

Every option is off by default. An option that is off costs nothing on the GPU. Materials are fixed once made,
except for `mirror`.
Loading textures: `docs/ai/render.md`. Lights: `docs/ai/lighting.md`.

| Option | What it does |
|---|---|
| `texture` | base color; `None` = white |
| `base_color` | linear tint. For variants, make one material per tint |
| `alpha_cutoff` | texels with less alpha are holes. Thin shapes need about 0.3, because mips blur them |
| `opacity` | see-through: 0 = clear, 1 = solid, times the alpha of `texture`. Highlights and reflections stay bright (`render.md`) |
| `double_sided` | also draws back faces: leaves, fences, cloth |
| `unlit` | no lighting: signs, screens |
| `emissive`, `emissive_texture` | light the surface gives off, times a mask texture: windows. Does not light others |
| `normal_map` | bumps. Tangent space, +y up, array with `srgb: false`. X and Y are read, Z is rebuilt |
| `reflective` | `metallic`, `roughness` (0 = mirror): highlights and `Environment::reflection` |
| `mirror` | shows the real scene: ice, water, glass, a wall mirror (below) |
| `flow` | scrolls texture and normal map along a direction map: `map` (red, green; 0.5 = still), `speed`, `strength` |
| `wind` | sways vertices with their height above the object's origin: `strength` m per m, `speed` rad/s |
| `snap`, `affine` | PS1 look: jumping vertices, warping textures |
| `custom` | your own shader, below |

- All options combine, except `custom` with the texture options or `opacity`. Skinned and held items take every material.
- Vertices carry no tangents and no color. Tangents come from the uv, so a normal map needs a uv without
  zero-size areas.
- Trunk and crown of a tree sway together when both have their origin at the root.
- `alpha_cutoff` is cheapest alone, or with `emissive_texture` and `wind`. With other options it needs the
  expensive pipeline (below).
- Shadows follow `alpha_cutoff` and `wind`. A custom shader casts a solid shadow.

E0403 names what is wrong: a stale texture, a layer out of range, a normal or flow map in an sRGB array.

## Mirrors

```rust
let config = RenderConfig { mirror_scale: 0.5, ..RenderConfig::default() };   // 0 = no mirrors, the default
let ice = renderer.create_material(&MaterialDesc {
    texture: Some(scratches),                    // alpha = polish: 0 is matt
    normal_map: Some(NormalMap { texture: bumps, strength: 0.05 }),
    mirror: Some(Mirror { reflectance: 0.08, roughness: 0.05, distortion: 0.3 }),
    ..MaterialDesc::default() })?;
```

A flat surface that faces any way shows everything in front of it at the right place, also what moves. Example:
`cargo run --release -p story-engine --example mirrors` writes `target/shots/mirror_{ice,water,glass,wall}.png`.

| | `reflectance` | with |
|---|---|---|
| ice | 0.04 to 0.1 | `texture` with scratches in the alpha, weak normal map |
| water | 0.02 to 0.04 | dark `base_color`, normal map, `flow` for waves that move |
| glass pane | 0.04 to 0.25 | `opacity` |
| wall mirror | 0.9 | dark `base_color` |

- **Which plane**: the one of the largest triangle of the object, or the opposite side of a slab, whichever faces the
  eye. So a flat box works, also one made of a scaled cube, and a pane mirrors on both sides. Elsewhere on the mesh the
  fallback shows. A flat mesh needs `double_sided` to mirror on its back.
- **One plane per frame has a picture**: the one with the largest rectangle on screen. Surfaces in one plane count
  together and share it. The choice changes only when another plane is 1.25 times larger. All other mirrors show the
  fallback: `Environment::reflection`, or the sky without one. A mirror on a wall beside a frozen lake can lose to the
  lake: use `renderer.set_mirror(lake, None)` in that room.
- **What it shows**: solid things, glass, characters and the sky, with light, shadow and fog. Not held items, blob
  shadows, particles or bloom, and no mirror in a mirror. `DrawItem::in_mirrors`: `Yes`, `No`, or `Only`, which is for the
  body of a first-person player.
- **Cost**: no mirror in view = no pass. The pass draws only the rectangle of the surface and what can be seen in it. It
  reuses the shadow map and the light choice. `renderer.mirror` may change every frame: `max_distance` (100 m; 0 = no
  picture), `lod_pixels` (150: coarse levels early). Numbers: `render.md`.
- `renderer.set_mirror(material, Some(..) | None)` makes any material a mirror, also one from a package:
  `level.package` names them in the order of `level.materials`.
- An eye closer than 1 cm to the plane sees the fallback.
- E0403: `mirror` with `mirror_scale` 0, or together with `alpha_cutoff`.

## Custom material shader

One file, one function. Example: `engine/shaders/materials/wet_asphalt.glsl`.

```glsl
// params: 0 = stripes per meter
void material(in MaterialIn m, inout MaterialOut o) {
    float stripe = step(0.5, fract(m.world_pos.x * m.params[0]));
    o.base_color = mix(tex(0, m.uv).rgb, tex(1, m.uv).rgb, stripe);
}
```

| Input `m.` | | Output `o.` | starts as |
|---|---|---|---|
| `vec2 uv` | mesh uv | `vec3 base_color` | white, linear; multiplied by the material's `base_color` |
| `vec3 world_pos` | meters | `vec3 emissive` | 0; added after lighting |
| `vec3 normal` | world space, unit | `float alpha` | 1; below `alpha_cutoff` = hole |
| `float time` | seconds | `vec3 normal` | the mesh normal, world space |
| `float params[8]` | from `Custom` | | |

`vec4 tex(int i, vec2 uv)` reads texture 0 to 3 of `Custom::textures`; `None` is white. Lighting, fog, shadows and
`reflective` are applied by the engine afterwards.

Limits, checked when compiling: at most 8 texture reads per pixel, counted through helper functions, and no
loops (write the steps out). At most 8 custom shaders per renderer. Mention `alpha` only when you need holes:
it makes the shader slower.

Compile ahead of time, never in the game:

    story-engine shader game/shaders/stripes.glsl --out stripes.spv

or `CustomShader::compile(path)?.save(out)?` in a build tool. Needs `glslc`. Then:

```rust
let config = RenderConfig { custom_shaders: vec![CustomShader::load("stripes.spv".as_ref())?], ..Default::default() };
let mut renderer = Renderer::new(&window, &config)?;
let custom = Some(Custom {
    shader: renderer.custom_shader("stripes").expect("loaded above"),    // the file name
    textures: [Some(a), Some(b), None, None],
    params: [2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
});
let road = renderer.create_material(&MaterialDesc { custom, ..Default::default() })?;
```

Compile again after every engine update; an old file is refused with E0412.

| Code | When |
|---|---|
| E0410 | GLSL error. The first line shows your file and line |
| E0411 | too many texture reads, or a loop |
| E0412 | missing, damaged or outdated `.spv` |
| E0413 | more than 8 shaders, or two with one name |

`story-engine bench` reports GPU time per custom shader under `gpu_pass_ms.custom`. The parts of the 3D pass overlap on
the GPU, so `custom` and `sky` are estimates; compare totals with and without for the true cost.

## Pipelines and why there are seven

One shader source, `forward.frag`, with a feature mask as specialization constant: the mask removes code at
load, and a flag test at run time skips what one material does not use. A material gets the first entry of
`FORWARD_VARIANTS` (`engine/src/render/material.rs`) that has all its features. Measured on Iris Xe, night scene
with everything on, GPU p99 of the 3D pass:

| Choice | ms |
|---|---|
| one pipeline with all features | 4.5 |
| 3 pipelines (unlit, all, all + alpha test) | 4.4 to 4.5 |
| one pipeline for each of the 10 combinations in use | 4.3 to 4.4 |
| 4, alpha test as cheap depth draw first, then equal-depth shading | 3.85 |
| 6, the above + plain and normal-mapped without the rest | 3.7 |

The seventh, everything with `mirror`, exists only with `mirror_scale` above 0.

So branches on flags are nearly free here. What pays off is keeping `discard` out of the large shader and
giving the two most common materials a small one. Mirrored and double-sided objects need no pipelines; both
are dynamic state.

New option: a flag in `material.rs` and `common.glsl`, a field in `MaterialDesc` and `GpuMaterial`, a branch in
`forward.frag`. It lands in the "everything" variants by itself.
