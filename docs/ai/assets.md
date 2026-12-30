# Assets (`story_engine_pack`)

One glTF 2.0 file (`.glb` or `.gltf`) in, one binary package out. Use the `story-engine pack` and
`story-engine check` commands, or call the library.

```rust
let report = story_engine_pack::check(Path::new("street.glb"));             // writes nothing
let report = story_engine_pack::pack(Path::new("street.glb"), Path::new("street.pak"), None);   // None = no baked light
if !report.ok() { eprintln!("{report}"); }                           // or report.to_json()
let package = story_engine_pack::Package::load(Path::new("street.pak"))?;
```

From a model to a running level in one program: `cached` packs only when the model, a `.png`, `.jpg`, `.jpeg` or `.bin`
beside it or its `asset-profile.ron` is newer than the package file. Files in subfolders are not looked at.

```rust
use story_engine_pack::{bake, cached};
let pak = Path::new("target/street.pak");
let light = Some(bake::Settings::preview());                         // None = no baked light: persons, hands, props
let package = cached(Path::new("assets/street.glb"), pak, light)?;   // Err has every problem; the old pak stays
let statics = level::statics(&package, Layers::DEFAULT)?;            // story_engine::fps::level: colliders, spawns, ...
renderer.load_level(pak)?;                                           // drawn: take_level() some frames later, render.md
```

Delete the package file after changing the bake settings.

`report.errors` holds every problem of the run; nothing is written when it is not empty.
`report.warnings` never block. `report.stats` has counts, quantisation error, PSNR and size.

## `story-engine pack`

    story-engine pack INPUT.glb --out OUT.pak [--bake preview|final] [--json]

Prints triangles, textures, package size, warnings and time. `--json` puts the same on stdout,
also when it fails. On any error nothing is written, the old OUT.pak stays, exit code 1.
`--bake` adds [static lighting](baking.md); unchanged zones are copied from the old OUT.pak.
Without `--bake` the new package has no lighting.

## `story-engine check`

    story-engine check PATH... [--json]

PATH is a file or a folder (searched recursively; hidden and `target` folders are skipped).
Every file goes through the engine's own reader and all errors are printed at once.

| Recognised by (first match) | Checked as |
|---|---|
| `*.glb`, `*.gltf` | model, same checks as pack |
| `asset-profile.ron` | asset profile |
| `budgets.ron` | budgets |
| `stage.ron` | stage of `fps.md`: fields and numbers |
| `sounds.ron` | generated sounds, and the files in `sounds/` beside it |
| `input.ron`, `bindings.ron`, `menu.ron`, `*.input.ron` | input bindings |
| file in `lang/` or `play/`, a folder with `lang/`, or `story.ron` | story folder; `play/*.ron` scripts are played |
| file in `items/`, `explosives/`, `vehicles/`, `npcs/`, or next to `points.ron` | items / explosives / vehicles / npcs folder |
| file in `tables/` | the game's own data table: listed under `not checked` |
| file in `effects/`, `characters/`, `input/` | particle effect / character / input bindings |

A file of a folder kind loads its whole folder. Any other `.ron` gives warning E1200 (an error
when you name the file itself).

Names across files: the character name is the file stem of `characters/<name>.ron`. NPC
`character` and actions, and item clips, are checked against those files. Character clip names
and event times are checked against the animations of the models in the same run. A missing
source means those names are not checked. Never checked, because only the game has the lists:
noises, item models, sockets, sounds, damage kinds and events (also of explosives), models, sounds and parts of
vehicles, character event names, and budget
system names and values (only the syntax of `budgets.ron`). The report lists these under
`not checked` (`not_checked` in JSON).

## `story-engine preview`

    story-engine preview FILE.glb --out OUT.png [--node NAME] [--clip NAME] [--frames N] [--size WxH] [--json]

Shows a model without a scene or a window: one PNG with the front (-Z), the right (+X), the back and a view from
above, all from the same distance, on a floor of squares whose size is in the title. OUT.png is 1600x900 unless
`--size` says otherwise. `--clip` shows an animation instead: `docs/ai/animation.md`.

Prints JSON (with or without `--json`): `size_m`, `min` and `max` in the pose of the file, `triangles`, `materials`, `nodes`
(with something to draw), `nodes_without_mesh`, `skins` with `bones` and `sockets`, `clips` with their length, the warnings
of the packer.

- `--node` shows the first node of that name with everything below it, at its place in the file. Size, triangles
  and materials are then those of the node. Every node has its own mesh here: nothing is merged and nothing broken into
  pieces. Only static nodes with a mirroring scale stay merged and cannot be chosen.
- A wrong name is E0011 and shows the closest one. Whatever `pack` refuses, `preview` refuses with the same errors.
- Characters stand on y = 0, so feet above or below the floor show. Other models stand on their lowest point.
- Lighting is neutral and moves with the camera. It does not show how the model looks in a level.

## Custom properties (glTF `extras`)

In Blender: object or material custom properties, exported with "Custom Properties" on.
`true` may also be written as 1.

| Name | On | Value | Effect |
|---|---|---|---|
| `kind` | node, inherited | `prop` `plant` `building` `hands` `character` `vehicle` `vehicle_interior` | triangle budget |
| `zone` | node, inherited | name | merge and streaming group, default `main` |
| `light_static` | node, inherited | bool | never moves: may be merged |
| `detail_texture` | node (inherited) or material | bool | large-surface texture limit in the active profile |
| `collider` | node | `box` `sphere` `capsule` `hull` `mesh` `none` | collision record |
| `spawn` | node | name or true | position record |
| `breakable` | node | bool | stays a separate object |
| `break_material` | node | `glass` `wood` `concrete` `brick` `ceramic` | stored |
| `break_threshold`, `break_pieces` | node | number >= 0 (N s), 2..=32 | stored; without them the material decides |
| `break_anchor`, `break_event` | node | bool or name, name | stored |
| `skeleton` | skinned node | `humanoid` | bone names are checked |

`trigger` is refused (E0708): triggers are written in `story.ron`, see [story](story.md).
Other names give warning E0709 with the closest known name. See [offline fracture](fracture.md) for defaults, break_grain and package records.

Colliders take their size from the mesh bounds; a node without a mesh counts as a 2 m cube
before scaling. `capsule` stands along Y. `hull` needs 4..=32 distinct points.

## Offline displacement and scatter

In Blender apply scale, unwrap UV0 and export with **Custom Properties** enabled.
Put a grayscale power-of-two PNG beside the GLB. On the wall object or its
material set `height_map="stone.png"` (also accepts a glTF image name),
`displace_mode="geometry"`, `displace_scale=0.1` and `subdivisions=1`.
These are the defaults except the image. Black moves zero, white moves the
scale in local metres. UVs repeat. Each level makes four triangles per face.
Object settings override the entire material setup. Use one setup across all
primitives. Geometry requires a rigid, non-breakable mesh. UV2, collision and
light baking use the new surface. For distant faces choose `displace_mode="normal"`
to replace the normal slot with BC5 slopes per UV tile and keep the mesh intact.

For grass, put the tuft origin at its base, apply rotation and scale, and name
its **mesh data** `Tuft`. Export it with the lawn. Its original object remains
visible. Set these object properties on the stationary, non-breakable lawn.

| Property | Value (default) |
|---|---|
| `scatter_mesh` | unique other rigid mesh name, e.g. `Tuft`, without height modifiers |
| `scatter_density`, `scatter_seed` | candidates per eligible world m² (1), unsigned integer (0) |
| `scatter_scale_min`, `scatter_scale_max` | positive uniform scale range (1, 1) |
| `scatter_turn`, `scatter_align` | random turn from zero to this many degrees (360), tilt Y to face normal (false) |
| `scatter_slope`, `scatter_spacing` | maximum degrees from +Y (90, up to 180), minimum distance in metres within this surface (0) |

The packer rounds candidate count up, charges the surface kind and scene
before spacing rejection, and skips close points without retries. Instances
share the prototype and inherit the zone. They have no individual lightmap,
collider or fracture data. Run `cargo run --release -p story-engine-pack --example dressing`
for a CPU preview in `target/shots/dressing.png` and median pack times.

## Asset budgets

Place one file named `asset-profile.ron` at the root of an asset tree. Its complete contents can be

```ron
"detailed"
```

`pack` (including baking), `check` and `preview` use the closest such file starting in the
model's own directory and walking upwards after resolving symlinks. A nested folder can opt
back into `"retro"`, the default when the file is absent. E0721 reports unreadable files and
unknown names. Budget errors name the profile. The choice is offline only. Package format and
runtime settings stay unchanged.

| Refused above | retro | detailed |
|---|---:|---:|
| triangles per object, `prop` (default) | 800 | 2500 |
| `plant` | 1000 | 2500 |
| `building` | 3000 | 8000 |
| `hands` | 3000 | 6000 |
| `character` (default when skinned) | 3000 | 8000 |
| `vehicle`, `vehicle_interior` | 5000, 10000 | 5000, 10000 |
| materials per object | 2 | 2 |
| bones per skin | 48 | 48 |
| texture side, power of two | 256 | 512 |
| character or building texture side | 256 | 1024 |
| `detail_texture=true` on a node or material | 512 | 1024 |

A shared texture gets the largest allowance of its users for that role. Use atlases to keep
material switches low. The animation palette holds 48 bones per pose, up to 16 poses per
draw list. The [renderer defaults](render.md) reserve 65,536 skinned vertices, 524,288 total
vertices, 1,572,864 indices, 2,048 materials and 64 texture arrays. A level needs an extra
default material. Equal formats and dimensions share arrays subject to the GPU layer limit.
Count vertices after UV and normal splits. An 8,000-triangle mesh with no shared vertices
can use 24,000 vertices, so three such skins can exceed the default pool.

Source files are limited to 256 MiB and packages to 512 MiB. There is no separate aggregate
texture byte quota. With all mips a square 1024 BC1 image uses 699,064 bytes, BC3 or BC5
1,398,128 bytes, before GPU alignment. Check available device memory and allow for other
resident levels. A package fitting on disk can still exceed renderer capacity.

Both profiles target 100,000 visible triangles. Ordinary files above that total get a warning
because visibility depends on camera, culling and zones. Displacement and scatter exceeding
that budget fail with E0719.

## Geometry

- Meshes must be triangle lists. Missing normals are generated (smooth).
- A mesh used by several nodes is stored once and instanced.
- A `light_static` mesh used once, not animated, skinned or breakable, is moved to world space
  and merged with others of the same zone and material.
- Negative or zero scale is refused on unmerged objects.
- Lightmap UVs (second UV set) must lie in 0..1.
- Vertices are deduplicated and triangles ordered for the vertex cache.
- Vertex = `story_engine::render::Vertex` (24 bytes). Skinned meshes have a second stream:
  4 joint ids (u8) and 4 weights (u8, sum 255). Tangents are not stored.

## Textures

PNG or JPEG. Base colour: BC1, or BC3 when it has alpha or the material is alpha tested.
Alpha mode BLEND makes see-through surfaces, opacity = alpha of factor times image.
Emissive: BC1. Normal: BC5 (X and Y; rebuild Z). Mips are averaged in linear light; alpha-tested
textures keep their coverage. Metal/roughness and occlusion textures are ignored (factors are
kept). `tex::decode_bc(data, format, w, h)` gives RGBA8 back, for checking.

## Package file

Little endian. 32-byte header (`ANGPAK01`, version 4, section count, file length, table CRC),
22 entries of (CRC32, count, offset, length), then the sections on 64-byte boundaries:
names, vertices, skin vertices, indices, meshes, textures, texture data, materials, nodes,
instances, colliders, points, collider indices, volumes, breakables, skins, clips, anim floats, pieces, hull points, lighting, light data. See [static lighting](baking.md).

`Package` mirrors them field by field. `vertices`, `skin_vertices`, `indices` and `texture_data`
are GPU-ready bytes; `mesh_vertices(m)` and `mesh_indices(m)` give one mesh. Indices are relative to the mesh's first
vertex. Load a package into the renderer, also during play, with `Renderer::load_level` (`docs/ai/render.md`).
`skin(i)` and `clip(i, &skin)` give `anim` types. A plain node `socket_NAME` directly below a joint becomes the
socket `NAME`.

The format and its reader are in the engine, `engine/src/package.rs`, because the game reads packages without glTF
and image code. `story_engine_pack::package` is the same module. Nodes are parent-first with local TRS; animation channels and skin joints
refer to nodes.

Loading checks every checksum, offset, size and reference: a damaged file gives E0711, E0712 or
E0715. Writing goes through a temporary file and a rename. The same input gives the same bytes.

## Humanoid skeleton

`pack/data/humanoid.ron` lists the required bone names. **The list is a placeholder** until the
character source is chosen.

## Errors

| Code | Meaning |
|---|---|
| E0700 | input, buffer or image unreadable, over 256 MB, or outside the asset folder |
| E0701 | malformed or unsupported glTF |
| E0702 / E0703 | bad image / texture size |
| E0704 / E0705 / E0706 | triangle / bone / material budget |
| E0707 | humanoid bones missing |
| E0708 / E0709 | bad extras value / unknown extras name (warning) |
| E0710 | bad weights, scale, UV or collision mesh |
| E0711 / E0712 / E0715 | corrupt package / other version / over 512 MB |
| E0713 | package not writable |
| E0714 / E0716 | feature ignored / scene over 100000 triangles (warnings) |
| E0717 / E0718 / E0719 | invalid displacement / invalid scatter / generated triangle budget |
| E1200 / E1201 | `check`: unrecognised `.ron` / unreadable path |

`story-engine explain <code>` prints cause and fix.

## Measure

    cargo run --release -p story-engine-pack --example town

100068 triangles, 50 textures of 256x256 (i7 laptop, other builds running): pack 1.4-1.9 s,
load 10-12 ms from the page cache, package 4.7 MB, PSNR 40.6-44.1 dB.

## Not built

Tangents, morph targets, sparse accessors, several levels uploading at once.

## Detailed profile examples

[Last light at the lake](../../sample/winter_lake/README.md) uses three skinned figures,
alpha-tested spruce trees and a 1024² scratched ice surface. Regenerate the scene with
`cargo run --release -p story-engine-pack --example winter_lake`.

Headless release measurements on Intel Iris Xe (TGL GT2), 427×240 internal, 1280×720 output,
8 logical CPUs. These are separate workloads, not a frame-time guarantee for a game.

- `story-engine bench --headless --scene stress --triangles 100000 --draws 100 --frames 180`
  drew 100,000 triangles, 100 draws, zero rejected instances, zero main-thread allocations
  per frame. At load 7.47, GPU mean/p99 was 2.55/3.29 ms and frame p99 was 18.99 ms.
  The stress patches use 32² textures. This measures geometry, not skinned actors or reflections.
- `cargo run --release -p story-engine-pack --example stream -- --detailed` streamed 12
  1024² and 38 512² BC1 textures with mips (15,030,256 bytes), 100,068 triangles and 50
  materials into the running night scene. The 17,524,608-byte package loaded 20 times,
  median 350 ms, maximum 432 ms, load 9.16. Loading frame p99 was 17.45 ms with zero
  measured main-thread allocations per frame. The example unloads the package immediately,
  so these triangles are resident, never added to the night scene's visible count.
