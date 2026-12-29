# Rendering

`angine_engine::render`. The 3D scene is drawn at 427x240 into an HDR target. A second pass of that size does
exposure, tone curve, ordered dither and color reduction. A third scales the result up, nearest, to the
output. A shadow map is drawn first when it is needed.

Lights, shadows, fog, sky, lightmaps: `docs/ai/lighting.md`. Material options and custom shaders:
`docs/ai/materials.md`.

Not built yet: transparency, particles, bloom, color LUT, UI, skinning, asset loading into the renderer.

Compiled example: `engine/examples/render.rs` (`cargo run -p angine-engine --example render`).

## See a frame

    angine run --scene night                                     # window, moving camera, live timings in the title
    angine run --headless --frames 60 --screenshot out.png --at 30 [--scene sample|stress|night]

In the window: Escape closes, Space stops the camera, 1 to 9 and 0 switch groups of features of the night scene
(the list is printed at start). A switch builds the scene again, which takes a moment.

Headless uses a fixed camera, writes frame 30 as a 1280x720 PNG and prints JSON: draw counts, GPU memory,
validation messages, allocations. It holds no timings, so two equal runs print equal reports. No display server
is needed, only a Vulkan 1.3 driver. `--features none|all|fog,sky,...` picks features of the night scene.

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
| `pipeline_cache` | `~/.cache/angine/pipelines.bin` | `None` = no file |
| `max_meshes` | 4096 | |
| `max_texture_arrays` | 64 | |
| `max_materials` | 2048 | |
| `max_vertices`, `max_indices` | 524288, 1572864 | sum over all live meshes |
| `max_instances` | 8192 | visible draw items per frame |
| `max_lightmaps` | 8 | each for lightmaps, cubemaps, sky textures |
| `shadow_size` | 512 | pixels per side of the shadow map |
| `custom_shaders` | none | compiled material shaders, at most 8 |

## Load resources

These calls allocate and wait for the GPU. Use them while loading, never per frame.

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
  0..1 to tile. `uv2` is for lightmaps, 0..1; it is stored but not used yet.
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
- `DrawItem` also has `baked` (where its baked light comes from) and `casts_shadow`; see `lighting.md`.
- Order does not matter. Items outside the view are culled by bounding sphere; items with equal mesh
  and material become one instanced draw call; draws are sorted by pipeline, then front to back.
- `draw` returns `Outcome::Skipped` when the size has a zero side or the window changed under it. Go on
  with the next frame.
- Window resized: call `renderer.mark_resized()`.
- `renderer.post` (`exposure`, `color_levels`, `dither`) may change every frame.

After a frame:

| Call | Gives |
|---|---|
| `stats()` | `submitted`, `culled`, `rejected`, `instances`, `draw_calls`, `triangles`, shadow casters, blobs |
| `take_gpu_times()` | total, shadow, forward, custom, sky and post ms of the newest finished frame, two frames late |
| `gpu_memory()` | bytes reserved from the driver, and used |
| `late_pipelines()` | must be 0 |
| `read_pixels()`, `save_png(path)` | last frame, headless only |

## Upscale

A whole-number scale is used when it fills at least 80% of the window's limiting side, otherwise the exact
aspect fit with uneven nearest pixels. The rest is black. `upscale_rect` computes it.

| Output | Image | Scale |
|---|---|---|
| 1280x720 | 1281x720, last column cut | 3 |
| 1920x1080 | 1708x960, bars on all sides | 4 |
| 960x720 | 854x480, bars on all sides | 2 |

## Measure

    angine bench --frames 600 --scene stress --triangles 100000 --draws 500 [--headless] [--json]

Every draw is a different material, so nothing is instanced: the worst case for draw calls. Reports CPU
(`cpu_work_ms` leaves out waiting), GPU per pass, draw counts and allocations. Use a release build.
Frames are paced to 60 FPS and the GPU lowers its clock when it has little to do, so a light scene
looks relatively more expensive than it is.

## Errors

| Code | When |
|---|---|
| E0400 | shared vertex/index buffer or GPU memory full |
| E0401 E0402 E0403 | bad mesh, texture or material data |
| E0404 | a pool or the draw list is full |
| E0405 | a pipeline was created after loading |
| E0406 | screenshot failed (windowed renderer, no frame yet, path not writable) |
| E0407 | `--frames`, `--screenshot` or `--at` without `--headless` |
| E0408 | bad shadow source, see `lighting.md` |
| E0410 to E0413 | custom shaders, see `materials.md` |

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
    swapchain.rs  window output
    scene.rs      sample and stress scenes        night.rs   the night street
    mod.rs        Renderer: startup, one frame, read back, teardown
    ../../shaders GLSL, compiled by build.rs with glslc (needs the `shaderc` package)

- All textures sit in one descriptor array, so materials cause no state changes. Instances and materials are
  storage buffers. Their layouts are written twice, in `common.glsl` and in Rust; the sizes are asserted.
- **New shader**: add the file to `SHADERS` in `engine/build.rs`.
- **New pipeline**: add an entry to the list in `Pipelines::load` and to `PipelineId`. Nothing may
  create one later: `Pipelines::create` refuses with E0405.
- **Bloom, color LUT**: marked places in `tone.frag`; bindings 1 and 2 of the set in `InternalTargets::new`.
- The output format is UNORM and `tone.frag` writes sRGB-encoded values, because it quantizes in that
  space. Do not switch the output to an sRGB format.
- Uploads wait for the GPU one by one. Loading many assets during play needs a batched path first.
- After a change run with validation (AGENTS.md): `validation_messages` must be 0.
