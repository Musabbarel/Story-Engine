# Lighting

Everything that lights a frame is in one `Copy` struct, `Environment`, passed to `Renderer::draw`. Change it
freely every frame. A part that is `None` costs nothing. Colors are linear RGB (`Vec3`), distances meters,
angles radians.

Compiled example: `engine/examples/lighting.rs` (`cargo run -p story-engine --example lighting`).
See it live: `story-engine run --scene night`; number keys switch the features.

Lightmaps come from the baker in `docs/ai/baking.md`. Bloom, color table and particles: `docs/ai/render.md`.
Not built yet: more than one live shadow.

| Field | Meaning |
|---|---|
| `time` | seconds; drives wind, flow maps, custom shaders |
| `background` | color where nothing is drawn, when there is no sky |
| `ambient_sky`, `ambient_ground` | light from above and below, for items without baked light |
| `sun` | one directional light, moon or sun |
| `lights` | 16 places for point and spot lights |
| `shadow` | which one light casts a live shadow |
| `lightmap`, `lightmap_intensity` | baked light, brightness of its first two layers |
| `lightmap_zones` | brightness by page and layer instead, at most 8 pages with 3 layers |
| `reflection` | cubemap that `reflective` materials mirror |
| `sky`, `fog` | |

`Environment::default()` is neutral light for looking at assets, not a game look.

## What to use

| Light | Use |
|---|---|
| fixed lamp, street light, room | lightmap; probes for what moves through it |
| fixed lamp that goes off or flickers | second lightmap layer |
| match, headlights, torch, muzzle flash | `lights` |
| moonlight on what moves | `sun` |
| window, sign, lamp glass itself | material `emissive` (does not light other objects) |

## Dynamic lights

```rust
env.lights[3] = Some(Light {
    position, range: 6.0,
    color: Vec3::new(1.0, 0.5, 0.15) * 8.0,      // brightness on a surface 1 m away
    spot: Some(Spot { direction, inner: 0.3, outer: 0.5 }),   // None = point light
});
```

- Light falls off with the square of the distance and is exactly 0 at `range`. Keep `range` short.
- An object is lit by the 4 strongest lights that reach its bounding box. A light fades out before another
  takes its place, so nothing pops. Split large ground into pieces, or the whole piece shares 4 lights.
- The index is the identity of a light. Keep a lamp at its index while it is on.

## Live shadow

```rust
env.shadow = Some(Shadow::Light { index: 3, strength: 1.0 });   // a spot light, outer angle up to 1.4
env.shadow = Some(Shadow::Sun { radius: 12.0, strength: 0.8 }); // a ball in front of the camera
```

- One per frame, in a map of `RenderConfig::shadow_size` (512) pixels per side.
- Only items with `casts_shadow: true` appear in it, and only those in range. Without any, the pass does not
  run. Leave it off for ground and buildings: their shadow belongs in the lightmap.
- Edges do not crawl when the camera moves. A smaller `radius` or spot angle gives a sharper shadow.
- A point light as shadow source is an error, E0408. An empty light place just means no shadow.
- Everything else that moves: `draws.push_blob(BlobShadow { position, normal, radius, strength })`, a soft
  dark disk on the ground.

## Lightmaps

```rust
let lightmap = renderer.create_lightmap(&LightmapDesc {
    width: 512, height: 512, pages: 2, layers: 2, color: &texels, direction: Some(&directions) })?;
env.lightmap = Some(lightmap);
env.lightmap_intensity = [1.0, if lamp_on { 1.0 } else { 0.0 }];
draws.push(DrawItem { baked: Baked::Lightmap { page: 0, scale, offset }, ..item })?;
```

One lightmap set is active per frame; use pages for the parts of a zone. Packages with baked light need none of this:
`Level::light` in `render.md`.

Data layout, the contract for the baker:

- `color`: one `u32` per texel from `rgb9e5(light)`: the light the surface receives, so that texture color x
  lightmap is what the camera sees. It contains the ambient light.
- Order: all pages of layer 0, then all pages of layer 1. Rows top to bottom.
- `direction`: same order and size, texels from `light_direction(towards_light, amount)`. `amount` is the
  length of the mean light direction: 1 = all from one lamp, 0 = from everywhere. Only read by materials with
  a normal map; without it normal maps ignore baked light.
- Texel position = `uv2 * scale + offset`, all in 0..=1. Filtering is linear without mips: let `uv2` 0..1 span
  texel centers and leave a border of one filled texel around each object.

## Probes

Baked light for moving objects. The caller owns the grid and samples it on the CPU:

```rust
let grid = ProbeGrid { origin, spacing, counts: UVec3::new(9, 3, 32), probes: &probes };
let baked = Baked::Probe(grid.sample(object_center));
```

A `Probe` is 24 bytes: the light received by a surface facing +x, -x, +y, -y, +z, -z, each `rgb9e5`. Order: x
fastest, then y, then z. Positions outside use the border. One probe lights the whole object. Probes know no
walls: keep them out of solid objects, and use one grid per room.

## Sky and fog

```rust
env.sky = Some(Sky { zenith, horizon, texture: None, stars: 0.5,
    moon: Some(Moon { direction, color, radius: 0.03 }) });
env.fog = Some(Fog { density: 0.016, falloff: 0.12, height: 0.0 });
```

- `texture` replaces the gradient: `create_sky_texture((w, h), &texels)`, a 2:1 panorama of `rgb9e5` texels. Top
  row = straight up, middle row = horizon, middle column = -z. Stars and moon are drawn over it.
- Below the horizon the sky keeps the horizon color.
- Fog takes the color of the sky behind each point, so far things melt into the sky without an edge.
  Remaining light after d meters is exp(-density x d); `falloff` thins the fog out upwards from `height`.
- The fog color is computed per vertex. A triangle that spans a large part of the view upwards shows it as a
  plain gradient.
- Moon and sun in the sky do not light anything. Give `sun` the same direction.

## Reflections

`create_cubemap(size, &texels)`: 6 square faces in the order +x, -x, +y, -y, +z, -z, `rgb9e5`, mips are built at
load. One static cubemap per zone. Without it, a `metallic: 1.0` material shows only highlights and is mostly
black.

## Cost

Iris Xe, night street (100k triangles, 500 draws, 1280x720 output), GPU ms, each feature added alone to the
bare scene. 60 FPS pacing lets the GPU run at a fraction of its clock, so p99 is the cost at a low clock.

| Feature | p99 | added |
|---|---|---|
| nothing, ambient light only | 2.41 |  |
| lightmap, 2 layers | 2.52 | +0.11 |
| probes | 2.54 | +0.13 |
| 16 dynamic lights | 3.14 | +0.73 |
| 1 spot light with live shadow, 31 casters | 2.81 | +0.40 |
| blob shadows | 2.42 | +0.01 |
| moon light | 2.42 | +0.01 |
| fog | 2.43 | +0.02 |
| sky | 2.44 | +0.03 |
| sky with texture | 2.46 | +0.05 |
| alpha test (84 trees and fences) | 2.87 | +0.46 |
| emissive windows and lamps | 2.44 | +0.03 |
| normal maps | 2.63 | +0.22 |
| reflective materials | 2.51 | +0.10 |
| flow map | 2.48 | +0.07 |
| wind | 2.49 | +0.08 |
| custom road shader | 2.44 | +0.03 |
| snap + affine on everything | 2.41 | +0.00 |
| **all but snap + affine** | 4.88 | +2.48 |

Median of 3 runs, 400 frames each. The mean is 0.7 to 2.3 ms and follows the clock, so do not compare means. At
1920x1080 output, everything on costs 5.0 to 5.25 (the upscale has 2.25 times the pixels).

Measure your scene: `story-engine bench --scene night --features fog,sky --frames 600`.
