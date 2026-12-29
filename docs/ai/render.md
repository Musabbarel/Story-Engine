# Rendering

`angine_engine::render`. The 3D scene is drawn at 427x240 into an HDR target, then one fullscreen pass
does exposure, tone curve, ordered dither, color reduction and nearest upscale to the output.

Not built yet: lighting (a fixed shade stands in), shadows, fog, sky, alpha test, transparency,
particles, bloom, color LUT, normal maps, glTF import, UI, skinning.

Compiled example: `engine/examples/render.rs` (`cargo run -p angine-engine --example render`).

## See a frame without a window

    angine run --headless --frames 60 --screenshot out.png --at 30

Renders the built-in sample scene, writes frame 30 as a 1280x720 PNG and prints JSON: draw counts, GPU
memory, validation messages, allocations. It holds no timings, so two equal runs print equal reports.
No display server is needed, only a Vulkan 1.3 driver.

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

## Load resources

These calls allocate and wait for the GPU. Use them while loading, never per frame.

```rust
let mesh = renderer.create_mesh(&vertices, &indices)?;
let texture = renderer.create_texture_array(&TextureArrayDesc {
    width: 64, height: 64, layers: 4, rgba8: &bytes, generate_mips: true })?;
let material = renderer.create_material(MaterialDesc {
    texture_array: texture, layer: 0, base_color: [1.0; 4], unlit: false })?;
```

- **Mesh**: triangle list, counter-clockwise front faces, back faces are not drawn. All meshes share
  one vertex and one index buffer.
- **Vertex**: `Vertex::new(pos, normal, uv, uv2)`, 24 bytes. `uv` is stored as half floats and may leave
  0..1 to tile. `uv2` is for lightmaps, 0..1; it is stored but not used yet.
- **Texture array**: sRGB RGBA8, layer after layer, rows top to bottom. uv (0, 0) is the top left texel.
  Nearest filter, repeats. Put textures of one size into one array: switching arrays is the only state
  change between draws.
- **Material**: one layer of one array, times a linear `base_color` (alpha is not used yet).
  `unlit: true` skips shading, for signs and lamps.
- **Destroy**: `destroy_mesh`, `destroy_texture_array`, `destroy_material`. Return `false` for a stale
  handle.

Handles are generational (`docs/ai/pools.md`). Drawing with a stale handle draws nothing and counts in
`FrameStats::rejected`. A material whose texture array was destroyed counts too.

## Draw

```rust
let mut draws = DrawList::with_capacity(500);   // once
let mut scopes = Scopes::default();             // once; CPU timings

draws.clear();                                  // every frame
draws.push(DrawItem { mesh, material, transform })?;
renderer.draw((width, height), &camera, &draws, &mut scopes)?;
```

- `Camera::perspective(eye, target, up, fov_y_radians, aspect, z_near, z_far)`: right-handed, Y up,
  meters. Pass `renderer.aspect()`, not the window's aspect: the image is letterboxed into the window.
- `transform` is translation, rotation and positive scale. A negative scale turns a mesh inside out.
- Order does not matter. Items outside the view are culled by bounding sphere; items with equal mesh
  and material become one instanced draw call; draws are sorted by texture array, then front to back.
- `draw` returns `Outcome::Skipped` when the size has a zero side or the window changed under it. Go on
  with the next frame.
- Window resized: call `renderer.mark_resized()`.
- `renderer.post` (`exposure`, `color_levels`, `dither`) may change every frame.

After a frame:

| Call | Gives |
|---|---|
| `stats()` | `submitted`, `culled`, `rejected`, `instances`, `draw_calls`, `triangles` |
| `take_gpu_times()` | total, forward and post ms of the newest finished frame, two frames late |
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
| E0407 | `angine run` without `--headless` |

## Change the renderer

    context.rs    instance, device, queue, one-shot commands, validation message counter
    alloc.rs      memory slabs + free list, staging uploads
    resource.rs   Vertex, meshes, texture arrays, materials
    submit.rs     Camera, DrawList, cull + sort + instance
    pipeline.rs   the fixed pipeline list, pipeline cache file
    pass.rs       internal targets, upscale rectangle, recording of both passes
    swapchain.rs  window output
    scene.rs      sample and stress scenes
    mod.rs        Renderer: startup, one frame, read back, teardown
    ../../shaders GLSL, compiled by build.rs with glslc (needs the `shaderc` package)

- **New shader**: add the file to `SHADERS` in `engine/build.rs`.
- **New pipeline**: add an entry to the list in `Pipelines::load` and to `PipelineId`. Nothing may
  create one later: `Pipelines::create` refuses with E0405.
- **Bloom, color LUT**: marked places in `post.frag`; bindings 1 and 2 of the set in `InternalTargets::new`.
- **Lighting**: replaces the marked block in `forward.frag`. `uv2` is at byte 20 of `Vertex`; add it as
  attribute location 3 in `Pipelines::load`.
- The output format is UNORM and `post.frag` writes sRGB-encoded values, because it quantizes in that
  space. Do not switch the output to an sRGB format.
- Uploads wait for the GPU one by one. Loading many assets during play needs a batched path first.
- After a change run with validation (AGENTS.md): `validation_messages` must be 0.
