# Levels: rooms, doors, spawns

A level is one glTF file (`.glb` or `.gltf`) made of boxes and meshes. It holds what the player sees,
what stops the player (colliders) and named points (spawns). `story-engine pack` turns it into a `.pak`
package. There is no level editor and no `new scene` command. You write the glTF with a modelling tool
or a script. Triggers are not in the level file; they are written in [story data](triggers.md).

Units are metres. Y is up. Forward is -Z.

## Where it lives

| What | File (test game) |
|---|---|
| Level model | `game/assets/test_world.glb` |
| Sample house and garden | `sample/starter/level.glb`, [node list](../../sample/starter/README.md) |
| Code that reads spawns, doors, props | `engine/src/fps/stage/mod.rs` |
| Code that packs and bakes it | `game/src/lib.rs`, function `load` |
| Node properties (`extras`) | [assets reference](../ai/assets.md#custom-properties-gltf-extras) |
| Level loading and drawing | [render reference](../ai/render.md#levels) |

## Sizes that work

The player is 1.8 m tall and 0.7 m wide (a capsule of radius 0.35 m). The eye is at 1.65 m. The player
climbs steps up to 0.3 m and slopes up to 45 degrees.

| Part | Size in metres |
|---|---|
| Doorway | 1.2 to 1.6 wide, 2.2 high |
| Corridor | 1.6 to 2.4 wide |
| Small room | 4 × 4 to 6 × 8, 3 high |
| Wall, floor | 0.2 thick |
| Stair | 0.18 to 0.25 rise, 0.3 tread |
| Table | 0.9 high |

## Add a new level

This script writes a complete room: floor, a wall with a doorway, a door and the player start.

1. Save it as `make_room.py` in an empty folder.

~~~python
# Writes room.gltf: a floor, two walls with a 1.6 m doorway, a hinged door and the player start.
import base64, json, struct

# One unit cube, centred on 0: 24 vertices, 12 triangles. Every box below is this cube, scaled.
pos, nrm, idx = [], [], []
for axis in range(3):
    for sign in (-1, 1):
        n = [0, 0, 0]; n[axis] = sign
        u, v = (axis + 1) % 3, (axis + 2) % 3
        if sign < 0: u, v = v, u
        first = len(pos)
        for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
            p = [0.0, 0.0, 0.0]
            p[axis], p[u], p[v] = 0.5 * sign, 0.5 * a, 0.5 * b
            pos.append(p); nrm.append(n)
        idx += [first, first + 1, first + 2, first, first + 2, first + 3]
data = b"".join(struct.pack("<3f", *p) for p in pos)
data += b"".join(struct.pack("<3f", *n) for n in nrm)
data += struct.pack("<%dH" % len(idx), *idx)

# name: (centre x, y, z), (size x, y, z), extras
FIXED = {"kind": "building", "light_static": True, "collider": "box"}
BOXES = {
    "floor":      ((0.0, -0.1, 0.0), (8.0, 0.2, 10.0), FIXED),
    "wall_left":  ((-2.4, 1.5, 0.0), (3.2, 3.0, 0.2), FIXED),
    "wall_right": ((2.4, 1.5, 0.0), (3.2, 3.0, 0.2), FIXED),
    "lintel":     ((0.0, 2.6, 0.0), (1.6, 0.8, 0.2), FIXED),
    # The door has a spawn and no collider: the game gives it a moving body.
    "door":       ((0.0, 1.11, 0.0), (1.58, 2.18, 0.08), {"kind": "prop", "spawn": "door"}),
}
nodes = [{"name": n, "mesh": 0, "translation": list(c), "scale": list(s), "extras": e}
         for n, (c, s, e) in BOXES.items()]
# A point is a node without a mesh. -Z is forward, so the player looks at the door.
nodes.append({"name": "player", "translation": [0.0, 0.02, 4.0], "extras": {"spawn": "player"}})

doc = {
    "asset": {"version": "2.0"},
    "scene": 0, "scenes": [{"nodes": list(range(len(nodes)))}], "nodes": nodes,
    "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2, "material": 0}]}],
    "materials": [{"name": "plaster", "pbrMetallicRoughness": {
        "baseColorFactor": [0.55, 0.45, 0.35, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9}}],
    "buffers": [{"byteLength": len(data),
                 "uri": "data:application/octet-stream;base64," + base64.b64encode(data).decode()}],
    "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 288},
                    {"buffer": 0, "byteOffset": 288, "byteLength": 288},
                    {"buffer": 0, "byteOffset": 576, "byteLength": 72}],
    "accessors": [
        {"bufferView": 0, "componentType": 5126, "count": 24, "type": "VEC3",
         "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5]},
        {"bufferView": 1, "componentType": 5126, "count": 24, "type": "VEC3"},
        {"bufferView": 2, "componentType": 5123, "count": 36, "type": "SCALAR"}],
}
with open("room.gltf", "w") as f:
    json.dump(doc, f, indent=1)
~~~

2. Run it and check the result.

~~~sh
python3 make_room.py
story-engine check room.gltf
story-engine preview room.gltf --out room.png
story-engine pack room.gltf --out room.pak
~~~

3. Open `room.png`. It shows the front, the right side, the back and the top. `preview` also prints
   `size_m` as `[8.0, 3.2, 10.0]` (the floor is 0.2 m below the walls' 3.0 m).
4. Load the package. This reads the spawns, builds the colliders and hangs the door. It was compiled
   and run as a workspace example of `story-engine-pack`:

~~~rust
use std::path::Path;
use story_engine::fps::level;
use story_engine::physics::{Bodies, BodiesConfig, Layers, Radians};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Packs only when room.gltf is newer than room.pak. None = no baked light.
    let package = story_engine_pack::cached(Path::new("room.gltf"), Path::new("room.pak"), None)?;
    for (name, at) in level::spawns(&package) {
        println!("spawn {name} at {:.2} {:.2} {:.2}", at.x, at.y, at.z);
    }
    let (feet, yaw) = level::spawn_pose(&package, "player")?;
    let _statics = level::statics(&package, Layers::DEFAULT)?;
    let mut bodies = Bodies::new(BodiesConfig::default());
    let (_door, hinge) = level::door(&package, &mut bodies, "door", Radians::from_degrees(100.0))?;
    level::drive_door(&mut bodies, hinge, true);
    println!("player feet {feet} yaw {yaw:.2}; colliders and door ok");
    Ok(())
}
~~~

Expected output:

~~~text
spawn door at 0.00 1.11 0.00
spawn player at 0.00 0.02 4.00
player feet [0, 0.02, 4] yaw 0.00; colliders and door ok
~~~

Export as `assets/level.glb` in a [generated game](game-loop.md). Match spawns to its story and rules.

## Change the room

All steps edit `BOXES` in `make_room.py`. Run the three commands again after each change.

### Move or resize a wall

Change the first two tuples: centre, then size. A box covers centre ± half the size. Keep floor top at
Y = 0: centre Y = -0.1 with height 0.2.

### Add a doorway to a wall

Do not cut a hole in one box. Its collider is one box and would seal the hole. Split the wall into a left
box, a right box and a lintel above the opening, as `wall_left`, `wall_right` and `lintel` do.

### Add a second room

Add these entries to `BOXES`. It puts a side room behind the door.

~~~python
    "back_floor": ((0.0, -0.1, -8.0), (8.0, 0.2, 6.0), FIXED),
    "back_wall":  ((0.0, 1.5, -11.0), (8.0, 3.0, 0.2), FIXED),
~~~

### Add a spawn point

Add a node without a mesh. Its name and `spawn` value are what code and data use.

~~~python
nodes.append({"name": "npc_guard", "translation": [2.0, 0.0, -3.0], "extras": {"spawn": "npc_guard"}})
~~~

A spawn faces the node's -Z. To turn it 180 degrees add `"rotation": [0.0, 1.0, 0.0, 0.0]` to the node.
That is a quaternion x, y, z, w. For 90 degrees left use `[0.0, 0.7071, 0.0, 0.7071]`.

### Add a door that needs a key

The door is a hinged body. The game opens it with `level::drive_door(bodies, hinge, open)` every step.
"Needs a key" is a rule, not level data: keep `open` false until a story flag is set.

1. Level: the node needs `spawn` and no `collider`. The hinge is the low-X edge. It opens up to the
   angle in `stage.ron`, for example `(name: "door", as: Door(100.0))` in `props`.
2. Story: set a flag when the key is picked up. See [story flags](story.md).
3. Resolve the door index with `stage.prop` in `Rules::start`. The stage toggles the door before
   `Rules::interacted`. If the player lacks the key, set `stage.props[index].open = false`
   there and show a translated notice with `stage.show`.

### Add a prop that can be pushed

~~~python
    "crate": ((2.0, 0.3, 2.0), (0.6, 0.6, 0.6), {"kind": "prop", "spawn": "crate"}),
~~~

Omit `collider`. Add `(name: "crate", as: Carry, density: 100.0)` to `props` in `stage.ron`.
The name also matches `crate_01`, so replace any existing entry for that spawn.
Density is kg per cubic metre; wood is about 650. A fixed box in the same place would block it.

### Add a second level or a loading zone

Each level is its own glTF and package. The renderer loads one in the background with
`load_level(path)`, hands it over with `take_level()` and frees one with `unload_level`
([code](../ai/render.md#levels)). Build the new `StaticWorld` with `level::statics` before you move the
player. For a separate place that pauses the stage, see `TestWorld::away` in `game/src/lib.rs`.

Inside one file, the `zone` property groups meshes for merging, lighting and streaming
([bake zones](baking.md)). A node inherits it from its parent. The default is `main`.

## To change this, edit that

| Effect | Where | Unit, values | Default |
|---|---|---|---|
| Wall or floor size, position | node `scale`, `translation` | metres | none |
| Turn a node | node `rotation` | quaternion x,y,z,w | none |
| Colour of a box | material `baseColorFactor` | 0 to 1, RGBA | white |
| Player blocked by it | extras `collider` | `box` `sphere` `capsule` `hull` `mesh` `none` | none |
| Named point | extras `spawn` | a name, or `true` for the node name | none |
| Never moves, may be merged and baked | extras `light_static` | true or false | false |
| Triangle budget | extras `kind` | `prop` `plant` `building` `hands` `character` `vehicle` `vehicle_interior` | `prop` |
| Streaming and light group | extras `zone` | a name | `main` |
| Breakable pane or crate | extras `breakable`, `break_material` | see [fracture](fracture.md) | off |
| Door open angle | `Door(angle)` in `stage.ron` | degrees | test game: 100° |
| Player walk and run speed (test game) | `walk_speed`, `run_speed` in `game/data/stage.ron` | m/s | 3.3, 5.5 |
| Player body (radius, height, jump, step) | `CharacterConfig` in Rust | see [physics](physics.md) | radius 0.35, step 0.3 |

`trigger` is not a level property (E0708). Triggers are in `story.ron`.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| Player cannot pass a visible doorway | one collider spans the opening, or a fixed collider remains on the door | split the wall; remove `collider` from the door |
| Player falls through the floor | floor has no `collider` | add `"collider": "box"` |
| Door does not move | it has a fixed collider, or `drive_door` is not called each step | remove the collider; call it every step |
| `level: no spawn 'x'` | code or data names a spawn the file does not have | add the node with `spawn`, or fix the name |
| E0708 `extras_invalid` | a property value the packer refuses, or `trigger` | use a listed value |
| E0709 `extras_unknown` (warning) | misspelt property name; it is ignored | fix the spelling |
| E0704 `triangle_budget` | object over the budget of its kind | simplify, or set the true `kind` |
| E0710 `geometry_invalid` | negative scale, bad UV or collision mesh | apply scale before export |
| E0716 (warning) | over 100000 triangles in the file | split into zones or simplify |

`story-engine explain E0708` prints cause and fix for any code.
