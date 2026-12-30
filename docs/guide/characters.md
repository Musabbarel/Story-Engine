# Characters: build a person

A character is one glTF file with a skinned mesh, up to 48 bones, sockets and animation clips. A matching
`characters/<name>.ron` file gives the clips action names. Humanoids use 17 fixed bone names. There is no
character editor and no ready cast: you build each person in a modelling tool or with a script.

The test game draws every NPC with one rig (`person.glb`). A second look for another NPC needs game code:
TODO(game-api).

## Where it lives

| What | File |
|---|---|
| Person model of the test game | `game/assets/person.glb` |
| First-person hands | `game/assets/hands.glb` |
| Actions and event times | `game/data/characters/person.ron`, `hands.ron` |
| Code that loads the rigs | `game/src/content.rs` (`Content::load`) |
| Bone names | `pack/data/humanoid.ron` (marked there as a placeholder list) |
| Reference | [animation](../ai/animation.md), [skeleton and budgets](../ai/assets.md#humanoid-skeleton) |

## Proportions

Person 1.75 m tall. Heights of the joints above the floor, in metres:

| Joint | Y | Sideways from centre |
|---|---|---|
| hips | 0.92 | 0 |
| spine, chest | 1.05, 1.22 | 0 |
| neck, head | 1.47, 1.53 | 0 |
| upper_arm, lower_arm, hand | 1.42, 1.14, 0.88 | 0.22, 0.25, 0.26 |
| upper_leg, lower_leg, foot | 0.90, 0.49, 0.08 | 0.10 |

Bones ending `_r` are at +X, `_l` at -X. The person faces -Z. Feet stand on Y = 0.

Triangle budget: 3000 (retro). The script below uses 216, so you have room for hair, a coat or a hat.

## Add a new person without a modelling tool

Each box follows one bone, so there is no weight painting and joints show small gaps in deep bends.

1. Save as `make_person.py` in an empty folder.

~~~python
# Writes person.gltf: a 1.75 m low-poly person, 17 humanoid bones, three sockets and six clips.
import base64, json, math, struct, zlib

SKIN, SHIRT, TROUSERS, SHOES = 0, 1, 2, 3
COLOURS = [(214, 160, 122), (70, 110, 150), (60, 55, 70), (40, 30, 25)]

# bone: parent, position of the joint in the rest pose (x, y, z). The person faces -Z; its right is +X.
BONES = {"hips": (None, 0, 0.92, 0), "spine": ("hips", 0, 1.05, 0), "chest": ("spine", 0, 1.22, 0),
         "neck": ("chest", 0, 1.47, 0), "head": ("neck", 0, 1.53, 0)}
for side, x in (("l", -1), ("r", 1)):
    BONES["upper_arm_" + side] = ("chest", 0.22 * x, 1.42, 0)
    BONES["lower_arm_" + side] = ("upper_arm_" + side, 0.25 * x, 1.14, 0)
    BONES["hand_" + side] = ("lower_arm_" + side, 0.26 * x, 0.88, 0)
    BONES["upper_leg_" + side] = ("hips", 0.10 * x, 0.90, 0)
    BONES["lower_leg_" + side] = ("upper_leg_" + side, 0.10 * x, 0.49, 0)
    BONES["foot_" + side] = ("lower_leg_" + side, 0.10 * x, 0.08, 0)
NAMES = list(BONES)

# One box per body part: bone, centre, size, colour. Every vertex of a box follows that bone.
PARTS = [("hips", (0, 0.94, 0), (0.32, 0.16, 0.19), TROUSERS), ("spine", (0, 1.12, 0), (0.30, 0.22, 0.18), SHIRT),
         ("chest", (0, 1.34, 0), (0.38, 0.24, 0.21), SHIRT), ("neck", (0, 1.49, 0), (0.09, 0.08, 0.09), SKIN),
         ("head", (0, 1.64, 0), (0.20, 0.22, 0.21), SKIN), ("head", (0, 1.63, -0.12), (0.04, 0.05, 0.04), SKIN)]
for side, x in (("l", -1), ("r", 1)):
    PARTS += [("upper_arm_" + side, (0.235 * x, 1.29, 0), (0.10, 0.30, 0.11), SHIRT),
              ("lower_arm_" + side, (0.255 * x, 1.01, 0), (0.08, 0.27, 0.09), SHIRT),
              ("hand_" + side, (0.26 * x, 0.82, 0), (0.07, 0.13, 0.05), SKIN),
              ("upper_leg_" + side, (0.10 * x, 0.69, 0), (0.14, 0.42, 0.15), TROUSERS),
              ("lower_leg_" + side, (0.10 * x, 0.29, 0), (0.11, 0.40, 0.12), TROUSERS),
              ("foot_" + side, (0.10 * x, 0.045, -0.04), (0.12, 0.09, 0.24), SHOES)]

pos, nrm, uv, joints, weights, idx = [], [], [], [], [], []
for bone, centre, size, colour in PARTS:
    for axis in range(3):
        for sign in (-1, 1):
            u, v = (axis + 1) % 3, (axis + 2) % 3
            if sign < 0: u, v = v, u
            first = len(pos)
            for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
                p, n = list(centre), [0, 0, 0]
                p[axis] += 0.5 * sign * size[axis]; p[u] += 0.5 * a * size[u]; p[v] += 0.5 * b * size[v]
                n[axis] = sign
                pos.append(p); nrm.append(n); uv.append(((colour + 0.5) / 4, 0.5))
                joints.append((NAMES.index(bone), 0, 0, 0)); weights.append((1.0, 0, 0, 0))
            idx += [first, first + 1, first + 2, first, first + 2, first + 3]

def chunk(kind, body):
    return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
rows = b"".join(b"\0" + b"".join(bytes(COLOURS[x // 4]) for x in range(16)) for _ in range(4))
png = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 16, 4, 8, 2, 0, 0, 0))
       + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))

data, views, accessors = bytearray(), [], []
def add(values, kind, code, component, bounds=False):
    flat = [x for v in values for x in (v if isinstance(v, (list, tuple)) else [v])]
    data.extend(b"\0" * (-len(data) % 4))
    raw = struct.pack("<%d%s" % (len(flat), code), *flat)
    views.append({"buffer": 0, "byteOffset": len(data), "byteLength": len(raw)})
    data.extend(raw)
    acc = {"bufferView": len(views) - 1, "componentType": component, "count": len(values), "type": kind}
    if bounds:
        width = len(flat) // len(values)
        acc["min"] = [min(flat[i::width]) for i in range(width)]
        acc["max"] = [max(flat[i::width]) for i in range(width)]
    accessors.append(acc)
    return len(accessors) - 1

attributes = {"POSITION": add(pos, "VEC3", "f", 5126, True), "NORMAL": add(nrm, "VEC3", "f", 5126),
              "TEXCOORD_0": add(uv, "VEC2", "f", 5126), "JOINTS_0": add(joints, "VEC4", "B", 5121),
              "WEIGHTS_0": add(weights, "VEC4", "f", 5126)}
indices = add(idx, "SCALAR", "H", 5123)

def local(name):
    parent, x, y, z = BONES[name]
    if parent is None: return [x, y, z]
    return [x - BONES[parent][1], y - BONES[parent][2], z - BONES[parent][3]]
nodes = [{"name": n, "translation": local(n), "children": []} for n in NAMES]
for i, name in enumerate(NAMES):
    if BONES[name][0]: nodes[NAMES.index(BONES[name][0])]["children"].append(i)
for socket, bone, at in (("socket_hand_r", "hand_r", [0, -0.07, 0]), ("socket_hand_l", "hand_l", [0, -0.07, 0]),
                         ("socket_head", "head", [0, 0.22, 0])):
    nodes[NAMES.index(bone)]["children"].append(len(nodes))
    nodes.append({"name": socket, "translation": at})
for node in nodes:
    if node.get("children") == []: del node["children"]
mesh_node = len(nodes)
nodes.append({"name": "person", "mesh": 0, "skin": 0, "extras": {"kind": "character", "skeleton": "humanoid"}})

# Inverse bind matrices, column major: move the joint back to the origin.
ibm = [[1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, -BONES[n][1], -BONES[n][2], -BONES[n][3], 1] for n in NAMES]
skin = {"joints": list(range(len(NAMES))), "inverseBindMatrices": add(ibm, "MAT4", "f", 5126)}

def rx(deg): return (math.sin(math.radians(deg) / 2), 0, 0, math.cos(math.radians(deg) / 2))
def rz(deg): return (0, 0, math.sin(math.radians(deg) / 2), math.cos(math.radians(deg) / 2))
animations = []
def clip(name, times, turns, hips_y=None, raised={}):
    """turns: bone -> one rotation per time. hips_y: height change of the hips per time, metres."""
    samplers, channels = [], []
    def channel(bone, path, values, kind):
        samplers.append({"input": add(times, "SCALAR", "f", 5126, True), "output": add(values, kind, "f", 5126)})
        channels.append({"sampler": len(samplers) - 1, "target": {"node": NAMES.index(bone), "path": path}})
    for bone, values in turns.items():
        channel(bone, "rotation", values, "VEC4")
    if hips_y:
        channel("hips", "translation", [(0, BONES["hips"][2] + y, 0) for y in hips_y], "VEC3")
    for bone, values in raised.items():
        x, y, z = local(bone)
        channel(bone, "translation", [(x, y + up, z) for up in values], "VEC3")
    animations.append({"name": name, "samplers": samplers, "channels": channels})

def gait(name, seconds, leg, knee, arm, elbow):
    keys = range(33)
    phase = [2 * math.pi * i / 32 for i in keys]
    turns, raised = {}, {}
    for side, s in (("r", 1), ("l", -1)):
        hip = [leg * s * math.cos(p) for p in phase]                      # + is leg forward
        bend = [knee * max(0.0, -s * math.sin(p)) for p in phase]         # only while the leg comes forward
        turns["upper_leg_" + side] = [rx(h) for h in hip]
        turns["lower_leg_" + side] = [rx(-b) for b in bend]
        turns["foot_" + side] = [rx(b - h) for h, b in zip(hip, bend)]    # sole stays level
        # The swinging leg moves up a little, so its foot clears the floor.
        raised["upper_leg_" + side] = [0.12 * max(0.0, -s * math.sin(p)) for p in phase]
        turns["upper_arm_" + side] = [rx(-arm * s * math.cos(p)) for p in phase]
        turns["lower_arm_" + side] = [rx(elbow)] * 33
    # The hips drop so the standing leg (0.82 m from hip to ankle) still reaches the floor.
    drop = [-0.82 * (1 - math.cos(math.radians(leg * math.cos(p)))) for p in phase]
    clip(name, [seconds * i / 32 for i in keys], turns, drop, raised)

clip("idle", [0, 1, 2], {"chest": [rx(0), rx(2), rx(0)], "head": [rx(0), rx(-2), rx(0)]})
gait("walk", 1.0, leg=22, knee=45, arm=18, elbow=10)
gait("run", 0.6, leg=36, knee=80, arm=40, elbow=75)
clip("talk", [0, 0.5, 1.0, 1.5, 2.0],
     {"head": [rx(0), rx(6), rx(-3), rx(6), rx(0)], "lower_arm_r": [rx(20), rx(65), rx(40), rx(70), rx(20)]})
clip("react", [0, 0.1, 0.4], {"spine": [rx(0), rx(14), rx(0)], "upper_arm_l": [rz(0), rz(-35), rz(0)],
                             "upper_arm_r": [rz(0), rz(35), rz(0)]})
# Falls backwards. The hips end half a torso depth above the floor.
clip("death", [0, 0.5, 1.0], {"hips": [rx(0), rx(40), rx(90)]}, [0, -0.14, -0.80])

doc = {
    "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0, mesh_node]}], "nodes": nodes,
    "meshes": [{"primitives": [{"attributes": attributes, "indices": indices, "material": 0}]}],
    "skins": [skin], "animations": animations,
    "materials": [{"name": "palette", "pbrMetallicRoughness": {
        "baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.9}}],
    "textures": [{"source": 0}],
    "images": [{"uri": "data:image/png;base64," + base64.b64encode(png).decode()}],
    "buffers": [{"byteLength": len(data),
                 "uri": "data:application/octet-stream;base64," + base64.b64encode(bytes(data)).decode()}],
    "bufferViews": views, "accessors": accessors,
}
with open("person.gltf", "w") as f:
    json.dump(doc, f)
print(len(idx) // 3, "triangles,", len(NAMES), "bones")
~~~

2. Copy the test game's actions file next to it, then check and look. Run the copy command from the folder
   of the script; `$ENGINE` is the engine checkout.

~~~sh
python3 make_person.py
mkdir -p characters && cp "$ENGINE/game/data/characters/person.ron" characters/
story-engine check person.gltf characters/person.ron
story-engine preview person.gltf --out person.png
story-engine preview person.gltf --clip walk --frames 8 --out walk.png
~~~

3. Expected: `216 triangles, 17 bones`; `checked 2 files (characters 1, models 1): 0 errors, 0 warnings`;
   `size_m` `[0.59, 1.75, 0.265]`. `not checked: character event names` is normal outside the game.
4. In `person.png` check: feet on the floor line, arms beside the body, nose towards front (-Z).
   In `walk.png` check: legs alternate, knees bend backwards, feet do not sink.

## Change the person

All edits are in `make_person.py`. Run it again, then `check` and `preview`.

| To change | Edit | Note |
|---|---|---|
| Clothes, skin, shoe colour | `COLOURS` | order: skin, shirt, trousers, shoes |
| Fatter, thinner, longer coat | size in `PARTS` (x width, y height, z depth) | keep the box covering its joint |
| Taller or shorter | multiply every number in `BONES` and `PARTS` by one factor | also scale `walk_speed` and leg lift |
| Hat or hair | add `("head", (0, 1.77, 0), (0.24, 0.06, 0.25), SHOES)` to `PARTS` | one box, 12 triangles |
| Held object position | the socket offsets (`socket_hand_r`) | metres from the hand joint |
| Walk style | the `gait(...)` numbers | [animation](animation.md) |

## Use it in the test game

1. Work on a copy of the repository.
2. Export as `game/assets/person.glb`. The script writes `.gltf`; the game reads the name `person.glb`, so
   either export `.glb` from Blender or change the two names in `game/src/content.rs`.
3. Keep the clip names `idle walk run talk react death` and the sockets. `person.ron` names them.
4. Run `story-engine check game/assets game/data`.

This replacement was not run in the game for this page.

## Build in Blender instead

1. Model at 1.75 m using the table above. Apply scale.
2. Make an armature with exactly the 17 bone names. Parent the mesh with weights; 4 weights per vertex at most.
3. Add empties named `socket_hand_r`, `socket_hand_l`, `socket_head` as children of those bones.
4. Set on the skinned object: `kind` = `character`, `skeleton` = `humanoid`.
5. Make one action per clip, export glTF binary with skin, animations and Custom Properties.

These steps were not run for this page.

## Put the person in the world

An NPC file names the character: `character: "person"` is the file stem of `characters/person.ron`.
See [NPC recipes](npc.md). Who speaks as this person is set in [story data](dialogue.md).

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0705 `bone_budget` | more than 48 bones | remove helper and finger bones |
| E0707 `skeleton_mismatch` | `skeleton=humanoid` but a bone name differs | use the names in `pack/data/humanoid.ron` |
| E0704 `triangle_budget` | over 3000 triangles (retro) | simplify, or use the [detailed profile](models.md#to-change-this-edit-that) |
| E0430 `skin_unsupported` | joints are not one plain hierarchy | put joints below joints, under one root node |
| E0655, E0656 | wrong clip or event name in the actions file | use the closest name the message shows |
| E0710 `geometry_invalid` | weights do not add up | normalise weights |
| Person sinks into the floor | feet below Y = 0; `preview --clip` shows `lowest_point` | move the mesh up |
| Held item floats | socket moved | adjust the socket offset |
