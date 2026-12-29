# Assets (`angine_pack`)

One glTF 2.0 file (`.glb` or `.gltf`) in, one binary package out. Use the `angine pack` and
`angine check` commands, or call the library.

```rust
let report = angine_pack::check(Path::new("street.glb"));             // writes nothing
let report = angine_pack::pack(Path::new("street.glb"), Path::new("street.pak"));
if !report.ok() { eprintln!("{report}"); }                           // or report.to_json()
let package = angine_pack::Package::load(Path::new("street.pak"))?;
```

`report.errors` holds every problem of the run; nothing is written when it is not empty.
`report.warnings` never block. `report.stats` has counts, quantisation error, PSNR and size.

## `angine pack`

    angine pack INPUT.glb --out OUT.pak [--bake preview|final] [--json]

Prints triangles, textures, package size, warnings and time. `--json` puts the same on stdout,
also when it fails. On any error nothing is written, the old OUT.pak stays, exit code 1.
`--bake` adds [static lighting](baking.md); unchanged zones are copied from the old OUT.pak.
Without `--bake` the new package has no lighting.

## `angine check`

    angine check PATH... [--json]

PATH is a file or a folder (searched recursively; hidden and `target` folders are skipped).
Every file goes through the engine's own reader and all errors are printed at once.

| Recognised by (first match) | Checked as |
|---|---|
| `*.glb`, `*.gltf` | model, same checks as pack |
| `budgets.ron` | budgets |
| `input.ron`, `bindings.ron`, `menu.ron`, `*.input.ron` | input bindings |
| file in `lang/` or `play/`, a folder with `lang/`, or `story.ron` | story folder; `play/*.ron` scripts are played |
| file in `items/`, `npcs/`, or next to `points.ron` | items / npcs folder |
| file in `effects/`, `characters/`, `input/` | particle effect / character / input bindings |

A file of a folder kind loads its whole folder. Any other `.ron` gives warning E1200 (an error
when you name the file itself). Vehicle files are not recognised yet.

Names across files: the character name is the file stem of `characters/<name>.ron`. NPC
`character` and actions, and item clips, are checked against those files. Character clip names
and event times are checked against the animations of the models in the same run. A missing
source means those names are not checked. Never checked, because only the game has the lists:
noises, item models, sockets, sounds, damage kinds and events, character event names, and budget
system names and values (only the syntax of `budgets.ron`). The report lists these under
`not checked` (`not_checked` in JSON).

## Custom properties (glTF `extras`)

In Blender: object or material custom properties, exported with "Custom Properties" on.
`true` may also be written as 1.

| Name | On | Value | Effect |
|---|---|---|---|
| `kind` | node, inherited | `prop` `plant` `building` `hands` `character` `vehicle` `vehicle_interior` | triangle budget |
| `zone` | node, inherited | name | merge and streaming group, default `main` |
| `light_static` | node, inherited | bool | never moves: may be merged |
| `detail_texture` | node (inherited) or material | bool | textures up to 512 |
| `collider` | node | `box` `sphere` `capsule` `hull` `mesh` `none` | collision record |
| `trigger` | node | name or true (node name) | world box; the mesh is not drawn |
| `spawn` | node | name or true | position record |
| `breakable` | node | bool | stays a separate object |
| `break_material` | node | `glass` `wood` `concrete` `brick` `ceramic` | stored |
| `break_threshold`, `break_pieces` | node | number >= 0, 2..=32 | stored |
| `break_anchor`, `break_event` | node | bool or name, name | stored |
| `skeleton` | skinned node | `humanoid` | bone names are checked |

Other names give warning E0709 with the closest known name. See [offline fracture](fracture.md) for defaults, break_grain and package records.

Colliders take their size from the mesh bounds; a node without a mesh counts as a 2 m cube
before scaling. `capsule` stands along Y. `hull` needs 4..=32 distinct points.

## Budgets (refused)

| What | Limit |
|---|---|
| triangles per object: `prop` (default), `plant`, `building` | 800, 1000, 3000 |
| `hands`, `character` (default when skinned) | 3000 |
| `vehicle`, `vehicle_interior` | 5000, 10000 |
| materials per object | 2 |
| bones per skin | 48 |
| texture | power of two, 256x256; 512x512 with `detail_texture` |

More than 100000 triangles in the whole file is a warning (split into zones).

## Geometry

- Meshes must be triangle lists. Missing normals are generated (smooth).
- A mesh used by several nodes is stored once and instanced.
- A `light_static` mesh used once, not animated, skinned or breakable, is moved to world space
  and merged with others of the same zone and material.
- Negative or zero scale is refused on unmerged objects.
- Lightmap UVs (second UV set) must lie in 0..1.
- Vertices are deduplicated and triangles ordered for the vertex cache.
- Vertex = `angine_engine::render::Vertex` (24 bytes). Skinned meshes have a second stream:
  4 joint ids (u8) and 4 weights (u8, sum 255). Tangents are not stored.

## Textures

PNG or JPEG. Base colour: BC1, or BC3 when it has alpha or the material is alpha tested.
Emissive: BC1. Normal: BC5 (X and Y; rebuild Z). Mips are averaged in linear light; alpha-tested
textures keep their coverage. Metal/roughness and occlusion textures are ignored (factors are
kept). `tex::decode_bc(data, format, w, h)` gives RGBA8 back, which the current renderer needs
because `create_texture_array` takes no BC data yet.

## Package file

Little endian. 32-byte header (`ANGPAK01`, version 3, section count, file length, table CRC),
22 entries of (CRC32, count, offset, length), then the sections on 64-byte boundaries:
names, vertices, skin vertices, indices, meshes, textures, texture data, materials, nodes,
instances, colliders, points, collider indices, volumes, breakables, skins, clips, anim floats, pieces, hull points, lighting, light data. See [static lighting](baking.md).

`Package` mirrors them field by field. `vertices`, `skin_vertices`, `indices` and `texture_data`
are GPU-ready bytes; `mesh_vertices(m)` and `mesh_indices(m)` give one mesh for
`Renderer::create_mesh`. Indices are relative to the mesh's first vertex. Record layouts:
`pack/src/package.rs`. Nodes are parent-first with local TRS; animation channels and skin joints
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
| E1200 / E1201 | `check`: unrecognised `.ron` / unreadable path |

`angine explain <code>` prints cause and fix.

## Measure

    cargo run --release -p angine-pack --example town

100068 triangles, 50 textures of 256x256 (i7 laptop, other builds running): pack 1.4-1.9 s,
load 10-12 ms from the page cache, package 4.7 MB, PSNR 40.6-44.1 dB.

## Not built

Tangents, morph targets, sparse accessors, displacement, scattering,
streaming thread, GPU upload of BC data.
