# Models: make and check a low-poly object

A model is a glTF file. You make it in a modelling tool (Blender) or with a script. The engine draws it,
and reads colliders, names and budgets from node properties. There is no model editor in the engine.
`story-engine preview` shows you the result as a picture; look at every model you make.

## Where it lives

| What | File |
|---|---|
| Models of the test game | `game/assets/*.glb`, [list and sizes](../../game/assets/README.md) |
| Sample house, person, hands | `sample/starter/` |
| Script that generates the test game's models | `pack/examples/test_assets.rs` |
| Properties, budgets, textures, package | [assets reference](../ai/assets.md) |

Characters with bones have their own page: [characters](characters.md).

## Add a new prop without a modelling tool

This script writes an 8-sided cup with a handle and a 4-colour palette texture.

1. Save it as `make_cup.py` in an empty folder.

~~~python
# Writes cup.gltf: an 8-sided cup with a handle, 0.14 m high, origin at the bottom centre.
import base64, json, math, struct, zlib

SIDES, HEIGHT, R_BOTTOM, R_TOP, WALL = 8, 0.14, 0.04, 0.05, 0.006
ORIGIN_Y = 0.0  # height of the origin above the bottom. 0 = on a table. HEIGHT / 2 = body centre, for a held item.
COLOURS = [(178, 74, 52), (233, 220, 196), (64, 40, 28), (233, 220, 196)]  # body, rim, coffee, spare

pos, nrm, uv, idx = [], [], [], []
def quad(a, b, c, d, colour):
    """Corners counter-clockwise seen from outside. One flat normal, one palette colour."""
    e, f = [b[i] - a[i] for i in range(3)], [d[i] - a[i] for i in range(3)]
    if e == [0, 0, 0]: e = [c[i] - a[i] for i in range(3)]
    n = [e[1] * f[2] - e[2] * f[1], e[2] * f[0] - e[0] * f[2], e[0] * f[1] - e[1] * f[0]]
    length = math.sqrt(sum(x * x for x in n))
    n = [x / length for x in n]
    first = len(pos)
    for p in (a, b, c, d):
        pos.append([p[0], p[1] - ORIGIN_Y, p[2]]); nrm.append(n); uv.append(((colour + 0.5) / 4, 0.5))
    idx.extend([first, first + 1, first + 2, first, first + 2, first + 3])

def ring(r, y):
    return [[r * math.cos(2 * math.pi * i / SIDES), y, -r * math.sin(2 * math.pi * i / SIDES)] for i in range(SIDES)]

outer0, outer1 = ring(R_BOTTOM, 0.0), ring(R_TOP, HEIGHT)
inner1, drink = ring(R_TOP - WALL, HEIGHT), ring(R_TOP - WALL - 0.002, HEIGHT - 0.02)
for i in range(SIDES):
    j = (i + 1) % SIDES
    quad(outer0[i], outer0[j], outer1[j], outer1[i], 0)        # outer wall
    quad(outer1[i], outer1[j], inner1[j], inner1[i], 1)        # rim
    quad(inner1[i], inner1[j], drink[j], drink[i], 1)          # inner wall
    quad(drink[i], drink[j], [0, HEIGHT - 0.02, 0], [0, HEIGHT - 0.02, 0], 2)  # coffee
    quad([0, 0, 0], [0, 0, 0], outer0[j], outer0[i], 0)        # bottom

def box(x0, y0, x1, y1, t=0.008):
    z0, z1 = -t, t
    p = lambda x, y, z: [x, y, z]
    quad(p(x0, y0, z1), p(x1, y0, z1), p(x1, y1, z1), p(x0, y1, z1), 0)
    quad(p(x1, y0, z0), p(x0, y0, z0), p(x0, y1, z0), p(x1, y1, z0), 0)
    quad(p(x1, y0, z1), p(x1, y0, z0), p(x1, y1, z0), p(x1, y1, z1), 0)
    quad(p(x0, y0, z0), p(x0, y0, z1), p(x0, y1, z1), p(x0, y1, z0), 0)
    quad(p(x0, y1, z1), p(x1, y1, z1), p(x1, y1, z0), p(x0, y1, z0), 0)
    quad(p(x0, y0, z0), p(x1, y0, z0), p(x1, y0, z1), p(x0, y0, z1), 0)

box(0.044, 0.100, 0.075, 0.112)   # handle, top bar
box(0.040, 0.035, 0.075, 0.047)   # handle, bottom bar
box(0.063, 0.047, 0.075, 0.100)   # handle, grip

def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
width, height = 16, 4   # four 4x4 swatches: one texture block each
rows = b"".join(b"\0" + b"".join(bytes(COLOURS[x // 4]) for x in range(width)) for _ in range(height))
png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
       + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))

parts = [b"".join(struct.pack("<3f", *p) for p in pos), b"".join(struct.pack("<3f", *n) for n in nrm),
         b"".join(struct.pack("<2f", *t) for t in uv), struct.pack("<%dH" % len(idx), *idx)]
data, views = b"", []
for part in parts:
    views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(part)})
    data += part + b"\0" * (-len(part) % 4)
b64 = lambda mime, raw: "data:%s;base64,%s" % (mime, base64.b64encode(raw).decode())
doc = {
    "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
    "nodes": [{"name": "cup", "mesh": 0, "extras": {"kind": "prop", "spawn": "item_cup"}}],
    "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
                                "indices": 3, "material": 0}]}],
    "materials": [{"name": "palette", "pbrMetallicRoughness": {
        "baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.8}}],
    "textures": [{"source": 0}], "images": [{"uri": b64("image/png", png)}],
    "buffers": [{"byteLength": len(data), "uri": b64("application/octet-stream", data)}],
    "bufferViews": views,
    "accessors": [
        {"bufferView": 0, "componentType": 5126, "count": len(pos), "type": "VEC3",
         "min": [min(p[i] for p in pos) for i in range(3)], "max": [max(p[i] for p in pos) for i in range(3)]},
        {"bufferView": 1, "componentType": 5126, "count": len(nrm), "type": "VEC3"},
        {"bufferView": 2, "componentType": 5126, "count": len(uv), "type": "VEC2"},
        {"bufferView": 3, "componentType": 5123, "count": len(idx), "type": "SCALAR"}],
}
with open("cup.gltf", "w") as f:
    json.dump(doc, f)
print(len(idx) // 3, "triangles")
~~~

2. Run, check, look.

~~~sh
python3 make_cup.py
story-engine check cup.gltf
story-engine preview cup.gltf --out cup.png
~~~

3. Expected: `116 triangles`, `0 errors, 0 warnings`, and in the `preview` JSON
   `min` `[-0.05, 0.0, -0.05]`, `max` `[0.075, 0.14, 0.05]`.
4. Open `cup.png`. It shows front, right, back and top on a grid whose square size is in the title.
   Check: the handle is visible from the front, the coffee is visible from above, no face is missing.
   A missing face means its corners are clockwise; reverse the order in that `quad` call.

For your own object, keep `quad`, the PNG and the glTF parts. Replace only the shapes.

## Build a model in Blender

1. Model in metres. Keep the object at scale 1: apply scale (Ctrl+A) before export.
2. Put the origin where code uses it: bottom centre for furniture, grip for a held item.
3. Forward is Blender's +Y, which becomes -Z in glTF with the default "+Y Up" export.
4. UV unwrap onto one small texture. Paint colours as flat swatches; 128 × 128 is enough for a set of props.
5. Set object properties `kind` and, if needed, `collider` and `spawn` ([list](level.md#to-change-this-edit-that)).
6. Export glTF 2.0 binary (`.glb`) with **Custom Properties**, normals and UVs on.
7. Run `check` and `preview` as above.

These Blender steps were not run for this page.

## Change an existing model

### Change its colour

Script: edit `COLOURS` (RGB, 0 to 255; order body, rim, coffee). Blender: paint the texture, or change the
material's base colour.

### Change its size

Script: edit `HEIGHT`, `R_BOTTOM`, `R_TOP`, `WALL` (metres). Move the `box` handle numbers with the radius.
Blender: scale, then apply scale. Confirm with `size_m` in `preview`.

### Change its origin

Script: `ORIGIN_Y`. The test game's cup has its origin at the body centre, so set `HEIGHT / 2` there.

### Make it solid or pickable

Add to the node's `extras`: `"collider": "box"` for a fixed object. A movable or held object has `spawn`
and no `collider` ([level](level.md#add-a-prop-that-can-be-pushed)).

### Replace a model in the test game

1. Find the mesh name in [the asset list](../../game/assets/README.md), for example `cup` at spawn `item_cup`.
2. Keep the node name, `spawn`, origin and axis direction. Code finds models by these names.
3. Keep the size close: pickup and drop use the bounds.
4. The test game reads `.glb` files by fixed name (`MODELS` in `game/src/main.rs`). Edit the source model
   or generator `pack/examples/test_assets.rs`, then run
   `cargo run -p story-engine-pack --example test_assets`. That overwrites `game/assets/`; work on a copy.

### Look at one node inside a big file

~~~sh
story-engine preview sample/starter/level.glb --node door --out door.png
~~~

A wrong name gives E0011 and lists the closest one.

## To change this, edit that

| Effect | Where | Unit, range | Default |
|---|---|---|---|
| Triangle budget | node extras `kind` | prop 800, plant 1000, building 3000, hands 3000, character 3000, vehicle 5000 (retro) | `prop` |
| Higher budgets | file `asset-profile.ron` containing `"detailed"` | prop 2500, building 8000, character 8000 | `"retro"` |
| Materials per object | glTF materials | at most 2 | |
| Texture side | image | power of two, up to 256 retro, 512 detailed | |
| Large surface texture | extras `detail_texture` | bool, up to 512 retro | false |
| See-through surface | material alpha mode BLEND | | opaque |
| Glow | material emissive | | none |

Metal/roughness and occlusion textures are ignored. Factors are kept. Missing normals are generated smooth,
so write flat normals yourself for a faceted look. More: [materials](materials.md).

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0704 `triangle_budget` | over the budget of its kind | fewer sides, no bevels, or the true `kind` |
| E0703 `texture_size` | not a power of two, or too big | resize, for example to 128 × 128 |
| E0706 `material_budget` | more than 2 materials on one object | merge into one palette texture |
| E0700 `pack_input_unreadable` | a texture or `.bin` outside the model's folder | export one `.glb` |
| E0710 `geometry_invalid` | negative scale or bad UV | apply scale; keep UVs in 0..1 |
| E0011 `preview_name` | wrong `--node` or `--clip` name | use a listed name |
| Object 100 times too big or small | export units | model in metres, apply scale |
| Faces invisible from one side | wrong winding | recalculate normals outward |
| Held item sits beside the hand | origin moved | set the origin to the grip |

`preview` output shows neutral light. It does not show the object in the level; for that, see
[testing](testing.md).
