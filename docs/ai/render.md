# Rendering

`story_engine::render`. The 3D scene is drawn into an HDR target, 427x240 unless you choose [another size](#picture-size),
with particles in a second pass. A
pass of that size does bloom, exposure, tone curve, color table, ordered dither and color reduction. The next one
scales the result up, nearest, to the output and draws the UI over it in full resolution. A shadow map is drawn
first when it is needed.

Lights, shadows, fog, sky, lightmaps: `docs/ai/lighting.md`. Material options and custom shaders:
`docs/ai/materials.md`.

Compiled examples: `render` for the basics, `layers` for characters, held items, UI, bloom and color table
(`cargo run -p story-engine --example layers`), `glass` for see-through surfaces and loaded models
(`cargo run --release -p story-engine-pack --example glass`), `mirrors` for ice, water, panes and wall mirrors.

## See a frame

    story-engine run --scene night                                     # window, moving camera, live timings in the title
    story-engine run --headless --frames 60 --screenshot out.png --at 30 [--scene sample|stress|night]

In the window: Escape closes, Space stops the camera, number and letter keys switch groups of features of the
night scene (the list is printed at start). A switch builds the scene again, which takes a moment.

Headless uses a fixed camera, writes frame 30 as a 1280x720 PNG (`--size 1920x1080` for another size) and prints JSON: draw counts, GPU memory,
validation messages, allocations. It holds no timings, so two equal runs print equal reports. No display server
is needed, only a Vulkan 1.3 driver. `--features none|all|fog,sky,...` picks features of the night scene;
`all,mirror` adds a wet road that mirrors. `--render WxH|native`, `--aa` and `--smooth` set the picture, here and in `bench`.

## Start

```rust
let config = RenderConfig::default();
let mut renderer = Renderer::headless((1280, 720), &config)?; // offscreen
let mut renderer = Renderer::new(&window, &config)?;          // winit window; drop the renderer first
```

`RenderConfig` is fixed at startup. The limits are allocated up front:

| Field | Default | Meaning |
|---|---|---|
| `internal_size` | (427, 240) | 3D resolution |
| `native` | false | 3D resolution = output size, below |
| `anti_alias` | false | smooths edges, below |
| `smooth_textures` | false | blends texels and mips instead of square texels |
| `mirror_scale` | 0 | side of the mirror picture relative to the 3D image, at most 1; 0 = no mirrors (`materials.md`) |
| `pipeline_cache` | `~/.cache/story-engine/pipelines.bin` | `None` = no file |
| `max_meshes` | 4096 | |
| `max_texture_arrays` | 64 | |
| `max_materials` | 2048 | |
| `max_vertices`, `max_indices` | 524288, 1572864 | sum over all live meshes |
| `max_skin_vertices` | 65536 | sum over all live skinned meshes |
| `max_instances` | 8192 | visible draw items per frame |
| `max_lightmaps` | 8 | each for lightmaps, cubemaps, sky textures, color tables |
| `shadow_size` | 512 | pixels per side of the shadow map |
| `max_ui_quads` | 4096 | per frame |
| `upload_bytes_per_frame` | 1 MiB | of a loading level |
| `custom_shaders` | none | compiled material shaders, at most 8 |

## Picture size

Retro: the default. Sharp:

```rust
let config = RenderConfig { native: true, anti_alias: true, smooth_textures: true, shadow_size: 2048, ..Default::default() };
```

- `native` draws at the size of the output and follows it. There is no upscale pass then, and no bars. A new size waits
  for the GPU and makes the targets again, in that frame only. The aspect of the camera is corrected for you.
- `internal_size` with any size works as before: scaled up, nearest.
- What changes with a larger picture: `post.color_levels` starts at 256 when `native`, because 32 levels with dither are
  a retro look. Bloom adds a level per doubling of the height and keeps its size on screen. `lod_pixels` counts pixels of
  the 3D image, so more objects get their full detail: raise it to save time. The material option `snap` jumps by such
  pixels too and is hardly visible. UI, screenshots and particles do not change.
- `anti_alias` is FXAA: one pass over the finished picture before the UI, and none of the others changes. MSAA was not
  tried: it needs HDR and depth targets with several samples and does not smooth `alpha_cutoff` edges. FXAA works
  per frame, so thin things such as far branches can still flicker when the camera moves.

## Load resources

These calls allocate and wait for the GPU. Use them while loading, never per frame. Whole packages load during play:
see [levels](#levels).

```rust
let mesh = renderer.create_mesh(&vertices, &indices)?;
let texture = renderer.create_texture_array(&TextureArrayDesc {
    width: 64, height: 64, srgb: true,
    data: TextureData::Rgba8 { layers: 4, pixels: &bytes, generate_mips: true } })?;
let material = renderer.create_material(&MaterialDesc {
    texture: Some(Texture { array: texture, layer: 0 }), ..MaterialDesc::default() })?;
```

- **Mesh**: triangle list, counter-clockwise front faces, back faces are not drawn. All meshes share
  one vertex and one index buffer.
- **Vertex**: `Vertex::new(pos, normal, uv, uv2)`, 24 bytes. `uv` is stored as half floats and may leave
  0..1 to tile. `uv2` is for lightmaps, 0..1.
- **More than a plain mesh**: `create_mesh_with(&MeshDesc { vertices, indices, low_indices, skin })`.
- **Coarse level**: `low_indices: &coarse_indices(&vertices, &indices)`. It is drawn when the object is smaller on
  screen than `renderer.lod_pixels` (50 internal pixels; 0 = never). `coarse_indices` returns an empty list when a
  coarse version is not worth it, and that means none. The choice depends on distance only, and is made again when
  the eye has moved 25 cm, so neither turning nor a swaying head makes objects flicker. Leave it out for objects made
  of several touching meshes, such as lamps in a car body: a coarse body can cover the lamp.
- **Skin**: one `SkinVertex` (4 bones, 4 weights that sum to 255) per vertex.
- **Texture array**: layers of one size. uv (0, 0) is the top left texel, nearest filter, repeats.
  `srgb: true` for colors, `false` for normal and flow maps.
  - `Rgba8`: layer after layer, rows top to bottom; mips can be built for you.
  - `Blocks { format, mips, layers }`: BC1, BC3 or BC5 as stored by `pack` (`docs/ai/assets.md`). Each entry of
    `layers` is one layer with all its mips, largest first. BC5 is for normal maps and needs `srgb: false`.
    A wrong size is refused with E0402 and names layer and mip.
- **Destroy**: `destroy_mesh`, `destroy_texture_array`, `destroy_material`, `destroy_lightmap`, ... return
  `false` for a stale handle.

Handles are generational (`docs/ai/pools.md`). Drawing with a stale handle draws nothing and counts in
`FrameStats::rejected`. A material whose texture array was destroyed counts too.

## Draw

```rust
let mut draws = DrawList::with_capacity(500);   // once
let mut scopes = Scopes::default();             // once; CPU timings

draws.clear();                                  // every frame
draws.push(DrawItem::new(mesh, material, transform))?;
renderer.draw((width, height), &camera, &env, &draws, &mut scopes)?;
```

- `Camera::perspective(eye, target, up, fov_y_radians, aspect, z_near, z_far)`: right-handed, Y up,
  meters. Pass `renderer.aspect()`, not the window's aspect: the image is letterboxed into the window.
- `env` is the lighting, `Environment::default()` to begin with.
- `transform` is translation, rotation and scale. A negative scale mirrors the mesh. No shear.
- `DrawItem` also has `baked` (where its baked light comes from) and `casts_shadow`; see `lighting.md`. `in_mirrors`:
  `materials.md`.
- Order does not matter. Items outside the view are culled by bounding sphere; items with equal mesh
  and material become one instanced draw call; draws are sorted by pipeline, then front to back.
- `draw` returns `Outcome::Skipped` when the size has a zero side or the window changed under it. Go on
  with the next frame.
- Window resized: call `renderer.mark_resized()`.
- `renderer.post` (`exposure`, `color_levels`, `dither`) may change every frame.

After a frame:

| Call | Gives |
|---|---|
| `stats()` | `submitted`, `culled`, `rejected`, `instances`, `draw_calls`, `triangles`, `low_detail`, `poses`, `particles`, shadow casters, blobs, `mirror_instances` (0 = no mirror pass), `mirror_draw_calls`, `mirror_triangles` |
| `take_gpu_times()` | total, shadow, mirror, forward, custom, sky (with blobs and particles), post (with bloom) and UI ms of the newest finished frame, two frames late |
| `gpu_memory()` | bytes reserved from the driver, and used |
| `late_pipelines()` | must be 0 |
| `read_pixels()`, `save_png(path)` | last frame, headless only |

## See-through surfaces

Glass, water, plastic: a material with `opacity`, or glTF alpha mode BLEND in a package.

- Drawn after everything solid, together with the particles, far to near by the center of each item. Push them in any
  order. Held glass comes last.
- One draw call per item: they are never instanced. `FrameStats::glass` counts them. Without any, nothing runs.
- Two that cut through each other, or a small one inside a large one, can come out in the wrong order: split large
  panes. The faces of one mesh are not sorted either: single sided glass avoids that.
- They cast no shadow, and the baker lets light through without color.
- A breakable object with a BLEND material breaks into see-through pieces.

## Characters

```rust
player.render(alpha, &mut palette);                  // docs/ai/animation.md
let pose = Some(draws.push_pose(&palette)?);         // at most 24 per frame
draws.push(DrawItem { pose, casts_shadow: true, ..DrawItem::new(body, clothes, world) })?;
draws.push(DrawItem { pose, casts_shadow: true, ..DrawItem::new(hat, felt, world) })?;
```

- A `PoseId` is valid for the list it came from, until `clear`.
- Culling, light picking and shadows follow the pose. Skinned meshes combine with every material.
- Bones must turn and scale evenly, or normals are wrong.
- A mesh that uses more bones than the palette has, or a pose on a rigid mesh, counts in `rejected`. A skinned mesh
  without a pose is drawn as it was modelled.
- `render::models` has a person with `idle` and `walk`, hands and a car, built in code. Use them until real ones exist.

## Hands and held items

`DrawItem { held: true, .. }` draws in front of the whole scene, so the item never sticks in a wall.
`transform` stays in world space: place it relative to the camera. It gets the light and the shadow of that place
and never casts a shadow itself.

`camera.with_held_fov(0.9)` gives held items a field of view of their own. Then a held item is not on screen exactly
where its world position is: particles from the muzzle of a gun start beside it. Leave the field of view alone when
that matters. Things closer than 2 cm or farther than 5 m are cut off.

## UI and particles

```rust
renderer.set_ui_textures(&ui.font, &[image])?;       // once, and after loading the font for another height
let layers = Layers { ui: Some(&ui), particles: Some(ParticleLayer { batches: &batches, sprites }) };
renderer.draw_layers(size, &camera, &env, &draws, &layers, &mut scopes)?;   // instead of `draw`
```

- UI: `docs/ai/ui.md`. Build it for the output size. Same picture as `Ui::raster`, within 1/255.
- Particles: `docs/ai/particles.md`. `sprites` is a texture array; `Instance::layer` picks the layer. They fade where they cut into a surface and
  close to the eye. Fog applies. Held items cover them.
- Alpha particles are lit: give them the color of the stuff, not of the night. They take ambient light, sun and lamps,
  per half meter and without shadows. With `renderer.set_particle_probes(Some(grid))` baked light replaces the ambient
  light. It copies the grid and allocates: call it after loading and when a switch changed. Additive ones glow by
  themselves.

## Bloom and color table

```rust
renderer.post.bloom = Some(Bloom { threshold: 1.0, intensity: 0.35 });
let table = renderer.create_color_table(|c| c * Vec3::new(0.9, 1.0, 1.1))?;   // load time
renderer.post.color_table = Some(table);
```

Both are `None` at first and cost nothing then. Bloom starts where a color times `exposure` is above `threshold`. The
function of a color table gets the color as on screen (0..1, sRGB encoded) and returns the wanted one.

## Levels

```rust
renderer.load_level("game/levels/street.pak")?;      // returns at once
// every frame, before drawing:
if let Some(level) = renderer.take_level() { self.street = Some(level?); }
for item in &street.items { draws.push(DrawItem { baked, ..*item })?; }
renderer.unload_level(street);                       // the memory is free some frames later
```

- A thread reads, checks and prepares the package. Each `draw` copies up to `upload_bytes_per_frame`. No frame
  waits or allocates, except in `load_level` itself (the path).
- Levels arrive only while you draw. For a loading screen, draw an empty list with a UI.
- `Level`: `items` in the order of `package.instances`, `meshes`, `materials`, `skins`, and `package` with
  everything else (colliders, volumes, clips), without geometry and textures.
- Animate: `let clip = level.package.clip(0, &level.skins[0])?`, then as in `docs/ai/animation.md`.
- Meshes from 64 triangles on get a coarse level by themselves.
- Textures of equal size and format share an array: use few sizes. Materials become `reflective` with roughness
  below 0.5, or with any metal and roughness below 1.
- Baked light comes along when the package has it (`docs/ai/baking.md`): lightmap, sky, one cubemap per zone, probes.
  All zones share one lightmap; `items` that are in it have `baked` set already. Everything takes one place each of
  `max_lightmaps`, cubemaps one per zone. At most 8 zones.

```rust
let light = level.light.as_mut().expect("baked");
light.set_switch("lamp", 0.0);                       // on a change: 0 = off, 1 = as baked
renderer.set_particle_probes(Some(light.probes(eye)));   // after loading and after a switch
light.apply(&mut env, eye);                          // every frame: lightmap, sky, reflection
let baked = light.sample(center);                    // for what moves
```

- Measured by `cargo run --release -p story-engine-pack --example stream` (100k triangles, 50 textures, 4.7 MB, into the
  running night street, i7-1165G7):
  150 to 217 ms from request to `Level` (median of 20, load 10 to 12); CPU work of a frame at most 6.2 ms while loading
  against 3.5 ms without. Under load of other programs some frames are late, with and without loading alike. Slices of
  256 KiB did not change that: CPU work at most 4.5 ms, but 400 to 433 ms per level.

## Upscale

For a fixed `internal_size`. A whole-number scale is used when it fills at least 80% of the window's limiting side, otherwise the exact
aspect fit with uneven nearest pixels. The rest is black. `upscale_rect` computes it.

| Output | Image | Scale |
|---|---|---|
| 1280x720 | 1281x720, last column cut | 3 |
| 1920x1080 | 1708x960, bars on all sides | 4 |
| 960x720 | 854x480, bars on all sides | 2 |

## Measure

    story-engine bench --frames 600 --scene stress --triangles 100000 --draws 500 [--headless] [--json]

Every draw is a different material, so nothing is instanced: the worst case for draw calls. Reports CPU
(`cpu_work_ms` leaves out waiting), GPU per pass, draw counts and allocations. Use a release build.
Frames are paced to 60 FPS and the GPU lowers its clock when it has little to do, so a light scene
looks relatively more expensive than it is.

GPU p99 in ms, Iris Xe, night street, each feature added to the 16 of `lighting.md`. Highest of 3 runs of 300 frames:
the p99 is the cost at the lowest clock, which not every run reaches. Load of the machine 6 to 20.

| Feature | 1280x720 | 1920x1080 |
|---|---|---|
| the 16 features, 100k triangles | 4.81 | 5.40 |
| with `lod` (coarse levels, 53k triangles) | 4.34 | 4.92 |
| `walk` (6 skinned people of 1352 triangles) | +0.12 | +0.13 |
| `held` | +0.01 | 0 |
| `particles` (1059) | +0.20 | +0.20 |
| `bloom` | +0.21 | +0.17 |
| `table` | +0.06 | +0.01 |
| `ui` (key list, subtitle, prompt) | +0.14 | +0.24 |
| all of it | 4.87 | 5.56 |
| all of it, with the present shaders | 4.39 | 5.01 |

The last row is the highest of 5 runs, alternating with the version before (4.86 and 5.58 in the same minutes, load 13 to
20); the other rows were not measured again. The gain comes from the forward pass: the vertex shader reads instance and
material and hands them on, instead of every pixel reading them. The upscale to 1080p takes about 0.5 ms more than to
720p; it is bound by memory, not by its shader. 1080p with everything on is at the 5 ms budget, without reserve.

Larger pictures, GPU ms, Iris Xe, `bench --headless --frames 240 --scene night --features all[,mirror] --render native
--size S`, median of 3 runs, machine load 4 to 23. The wet road covers the lower half; its picture (`mirror_scale` 0.5)
holds 397 objects, each a draw call of its own:

| Size | mean | p99 | mean with mirror | p99 with mirror | mirror pass, mean |
|---|---|---|---|---|---|
| 427x240 | 1.80 | 3.84 | 1.66 | 4.56 | 0.37 |
| 854x480 | 2.54 | 6.97 | 2.98 | 7.29 | 0.52 |
| 1280x720 | 4.71 | 11.38 | 5.13 | 9.93 | 0.78 |
| 1920x1080 | 7.23 | 12.51 | 7.55 | 13.10 | 1.08 |

The clock of the GPU moves with the load, so the runs differ by up to 1 ms in the mean and more in the p99: where the mirror
seems to make a frame faster, that is noise. CPU time of the main thread was 2.1 to 2.5 ms in all rows. `--aa` raised the post passes
from 0.56 to 1.43 ms at 1280x720 and from 0.95 to 2.16 ms at 1920x1080. The full night street at native 720p and above misses
the 5 ms budget at p99: use a smaller `internal_size` or fewer features there.

## Errors

| Code | When |
|---|---|
| E0400 | shared vertex/index buffer or GPU memory full |
| E0401 E0402 E0403 | bad mesh, texture or material data |
| E0404 | a pool, the draw list, the poses, the UI quads or the queue of levels is full |
| E0405 | a pipeline was created after loading |
| E0406 | screenshot failed (windowed renderer, no frame yet, path not writable) |
| E0407 | `--frames`, `--screenshot` or `--at` without `--headless` |
| E0408 | bad shadow source, see `lighting.md` |
| E0410 to E0413 | custom shaders, see `materials.md` |
| E0430 | the joints of a skin in a package are no plain hierarchy |
| E0431 | the loader thread did not start |
| E0700, E0711, E0712, E0715 | package unreadable, damaged, of another version, too large |

## Change the renderer

    context.rs    instance, device, queue, one-shot commands, validation message counter
    alloc.rs      memory slabs + free list, staging uploads
    resource.rs   Vertex, meshes, texture arrays, lightmaps, cubemaps, sky textures, mips
    material.rs   MaterialDesc, its GPU form, choice of pipeline
    custom.rs     compiling, checking and loading material shaders
    light.rs      Environment, light picking, shadow view, probes, frame uniforms
    submit.rs     Camera, DrawList, cull + sort + instance
    bindings.rs   the one descriptor set of the scene shaders, one copy per frame in flight
    pipeline.rs   the fixed pipeline list, pipeline cache file
    pass.rs       targets, upscale rectangle, recording of all passes
    mirror.rs     which mirror gets the picture, the view behind it
    grade.rs      bloom images, color table, inputs of the tone pass
    overlay.rs    UI pass
    level.rs      loader thread, upload per frame, `Level`
    baked.rs      baked light of a level: unpacking, switches, probes
    smoke.rs      light of particles, their order among the glass
    lod.rs        `coarse_indices`
    models.rs     person, hands and car built in code
    swapchain.rs  window output
    scene.rs      sample and stress scenes        night.rs   the night street
    mod.rs        Renderer: startup, one frame, read back, teardown
    ../../shaders GLSL, compiled by build.rs with glslc (needs the `shaderc` package)

- All textures sit in one descriptor array, so materials cause no state changes. Instances and materials are
  storage buffers. Their layouts are written twice, in `common.glsl` and in Rust; the sizes are asserted.
- **New shader**: add the file to `SHADERS` in `engine/build.rs`.
- **New pipeline**: add a field to `Pipelines` and create it in `Pipelines::load`, both in `pipeline.rs`. Nothing may
  create one later: `Pipelines::create` refuses with E0405.
- Skin vertices and bones are read from storage buffers in `vertex.glsl`, so skinned meshes need no pipelines of their
  own.
- The stored depth is split: 0 to 0.02 for held items, the rest for the scene (`HELD_DEPTH`).
- An image may only be destroyed when no frame in flight has a descriptor set that names it, used or not. That is why
  `unload_level` takes textures out of the list first and frees them later.
- The output format is UNORM and `tone.frag` writes sRGB-encoded values, because it quantizes in that
  space. Do not switch the output to an sRGB format.
- `create_*` uploads wait for the GPU one by one. During play use a package.
- After a change run with validation (AGENTS.md): `validation_messages` must be 0.
