# Worked example: Last Cup

One short story through every stage. All data below was run: `check`, `pack --bake preview`, `preview` and both
play scripts passed. This example covers story data only.

The story as given: “Give the watchman his last cup before sunrise.”

## Stage 1 to 3: plan files

`plan/brief.md`:

~~~markdown
# Brief
- Story, verbatim: "Give the watchman his last cup before sunrise."
- Fixed by the author: a watchman, a cup, giving it, before sunrise.
- Assumed by the agent: sunrise is a picture at the end, not a timer. A yard and a one-room cottage.
  Language English. Keyboard and mouse. One ending. 3 minutes of play. No combat.
- Target: 60 FPS at the engine's default 427x240. Art: flat colours, low poly, as sample/starter.
- Ask the author only if they want a real time limit.
~~~

`plan/parts.md`:

~~~markdown
| Beat | Source words | Player does | Feedback | State change |
|---|---|---|---|---|
| B1 | watchman | walks near him | "Cold night. There is coffee inside." | none |
| B2 | his last cup | takes the cup from the table | cup leaves the table, "item + cup" | has cup |
| B3 | give | talks, chooses "Here, drink it." | thanks | delivered true, cup gone |
| B4 | before sunrise | watches | shutter event, fade out | checkpoint end |
~~~

`plan/map.md`:

~~~markdown
start (yard) -> [B1 near watchman] -> cottage -> [B2 take cup] -> yard -> [B3 give] -> [B4 end]
branch: talk without cup -> "Bring me a cup" -> continue
branch: "Not yet." -> keep cup -> talk again
return: after delivery, talking gives "Go home. I will manage now."
No lock and no death, so no dead end. B1 is optional.
~~~

## Stage 4 and 5: chapters and regions

`plan/chapters.md`:

~~~markdown
| ID | Goal | Entry | Regions in order | Beats | Checkpoint | Exit |
|---|---|---|---|---|---|---|
| C1 | deliver the cup | empty hands, yard | R1 R2 R1 | B1 B2 B3 B4 | end | delivered, fade out |
~~~

`plan/regions/R1.md`:

~~~markdown
# R1 yard
- Size 12 x 14 m, floor top Y=0, centre (0,0,0). Fence 1.2 m high on all four sides.
- Player start (0, 0.02, 5), faces -Z, sees the cottage door 7 m ahead and the watchman to the right.
- Watchman feet (3, 0, 2), faces +Z (toward the start).
- Area "wake": sphere centre (3,0,2) radius 3. Fires once if the player has no cup.
- Connects to R2 through a 1.6 m doorway at (0,0,-2).
- Walk: start to door 7 m, about 2 s at 3.3 m/s.
- Sounds: night ambience (not made yet). Lights: sky only.
~~~

`plan/regions/R2.md`:

~~~markdown
# R2 cottage
- Inside 3.8 x 3.8 m, x -1.9..1.9, z -5.9..-2.1. Walls 3 m, no roof yet.
- Door: 1.6 m wide, 2.2 m high, in the south wall. No door leaf.
- Table (0, 0.45, -5.2), 1.2 x 0.9 x 0.7. Cup spawn item_cup (0, 0.97, -5.2).
- Interactable "cup": 2.0 m.
- Warm point lamp at (0, 2.6, -4).
~~~

## Stage 6: cast and assets

`plan/characters.md`:

~~~markdown
| ID | Role | Place | Height | Rig | Clips | Interaction | Evidence |
|---|---|---|---|---|---|---|---|
| watchman | receives the cup | R1 (3,0,2) | 1.8 m with cap | person, 17 bones | idle, talk | talk, 2.5 m | evidence/person.png |
~~~

`plan/assets.md`:

~~~markdown
| ID | Beat | Source and export | Size | Pivot | Budget | Rights | Proof |
|---|---|---|---|---|---|---|---|
| level | all | art/make_level.py -> art/level.gltf | 12 x 14 m | floor at 0 | 144 tris | own | level.png |
| person | B1 B3 | art/make_person.py -> art/person.gltf | 1.805 m | feet | 228 tris | own | person.png |
| cup | B2 | art/make_cup.py -> art/cup.gltf | 0.14 m | body centre | 116 tris | own | cup.png |
| coffee sound | B3 | to make | 1 s | at watchman | | own | none yet |
~~~

## Stage 7 and 8: models

- Watchman: save [make_person.py](../../../docs/guide/characters.md#add-a-new-person-without-a-modelling-tool)
  as `art/make_person.py`. Set `COLOURS` to skin `(200,150,115)`, coat `(40,55,80)`, trousers `(35,35,40)`,
  shoes `(30,22,18)`. Add the cap box `("head", (0, 1.77, 0), (0.24, 0.07, 0.25), SHOES)` to `PARTS`.
  Run it inside `art/`. Expected: `228 triangles, 17 bones`; `preview` shows 1.805 m tall with a dark cap.
- Cup: save [make_cup.py](../../../docs/guide/models.md#add-a-new-prop-without-a-modelling-tool) as
  `art/make_cup.py`, set `ORIGIN_Y = HEIGHT / 2` (held by the body), run it inside `art/`.
- Level: the script below, run from the game folder.

`art/make_level.py`:

~~~python
# Writes art/level.gltf: the yard and cottage of Last Cup. Run from the game folder.
import base64, json, math, struct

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

# name: (centre x, y, z), (size x, y, z), material, extras. See plan/regions/R1.md and R2.md.
FIXED = {"kind": "building", "light_static": True, "collider": "box"}
BOXES = {
    "ground":      ((0.0, -0.1, 0.0), (12.0, 0.2, 14.0), 0, FIXED),
    "north_fence": ((0.0, 0.6, -7.0), (12.0, 1.2, 0.2), 1, FIXED),
    "south_fence": ((0.0, 0.6, 7.0), (12.0, 1.2, 0.2), 1, FIXED),
    "west_fence":  ((-6.0, 0.6, 0.0), (0.2, 1.2, 14.0), 1, FIXED),
    "east_fence":  ((6.0, 0.6, 0.0), (0.2, 1.2, 14.0), 1, FIXED),
    # Cottage: 4 x 4 m room, doorway 1.6 m wide in its south wall at z = -2.
    "wall_front_l": ((-1.4, 1.5, -2.0), (1.2, 3.0, 0.2), 2, FIXED),
    "wall_front_r": ((1.4, 1.5, -2.0), (1.2, 3.0, 0.2), 2, FIXED),
    "lintel":       ((0.0, 2.6, -2.0), (1.6, 0.8, 0.2), 2, FIXED),
    "wall_back":    ((0.0, 1.5, -6.0), (4.0, 3.0, 0.2), 2, FIXED),
    "wall_west":    ((-2.0, 1.5, -4.0), (0.2, 3.0, 3.8), 2, FIXED),
    "wall_east":    ((2.0, 1.5, -4.0), (0.2, 3.0, 3.8), 2, FIXED),
    "table":        ((0.0, 0.45, -5.2), (1.2, 0.9, 0.7), 1, FIXED),
}
COLOURS = [(0.20, 0.28, 0.16), (0.30, 0.18, 0.10), (0.62, 0.52, 0.40)]  # grass, wood, plaster
nodes = [{"name": n, "mesh": m, "translation": list(c), "scale": list(s), "extras": e}
         for n, (c, s, m, e) in BOXES.items()]
def point(name, at, yaw=0.0):
    """A spawn without a mesh. yaw 0 faces -Z, positive turns left."""
    nodes.append({"name": name, "translation": at, "extras": {"spawn": name},
                  "rotation": [0.0, math.sin(yaw / 2), 0.0, math.cos(yaw / 2)]})
point("player", [0.0, 0.02, 5.0])
point("watchman", [3.0, 0.0, 2.0], math.pi)
point("item_cup", [0.0, 0.97, -5.2])
# A lamp: glTF punctual light, used by the bake.
nodes.append({"name": "room_lamp", "translation": [0.0, 2.6, -4.0],
              "extensions": {"KHR_lights_punctual": {"light": 0}}})

doc = {
    "asset": {"version": "2.0"},
    "scene": 0, "scenes": [{"nodes": list(range(len(nodes)))}], "nodes": nodes,
    "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2, "material": i}]} for i in range(3)],
    "materials": [{"name": n, "pbrMetallicRoughness": {
        "baseColorFactor": list(c) + [1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9}}
        for n, c in zip(("grass", "wood", "plaster"), COLOURS)],
    "extensionsUsed": ["KHR_lights_punctual"],
    "extensions": {"KHR_lights_punctual": {"lights": [
        {"type": "point", "color": [1.0, 0.8, 0.55], "intensity": 30.0, "range": 8.0}]}},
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
with open("art/level.gltf", "w") as f:
    json.dump(doc, f, indent=1)
~~~

~~~sh
python3 art/make_level.py
story-engine preview art/level.gltf --out art/level.png
~~~

Expected: `12.200 x 3.200 x 14.200 m`, 144 triangles.

## Stage 9 to 11: story, NPC

`data/story/story.ron`:

~~~ron
// Last Cup: take the cup inside the cottage and give it to the watchman before sunrise.
(
    flags: [Bool("delivered", false)],
    items: [(id: "cup", name: "item.cup")],
    actors: [(id: "watchman", name: "name.watchman")],
    events: ["cup_taken", "open_shutter"],
    interactables: [
        (id: "cup", prompt: "prompt.take", distance: 2.0, kind: Press, once: true,
         do: [GiveItem("cup"), Emit("cup_taken")]),
        (id: "watchman", prompt: "prompt.talk", distance: 2.5, kind: Press, do: [StartDialogue("watchman")]),
    ],
    triggers: [
        (id: "wake", on: Enter(Sphere(center: (3.0, 0.0, 2.0), radius: 3.0)),
         when: Not(HasItem("cup")), do: [Bark("watchman", "watch.cold")]),
    ],
    dialogues: [(id: "watchman", nodes: [
        (id: "start", branches: [
            (when: Flag("delivered"), next: "done"),
            (when: HasItem("cup"), next: "offer"),
        ], next: "ask"),
        (id: "ask", speaker: "watchman", line: "watch.ask"),
        (id: "offer", speaker: "watchman", line: "watch.smell",
         choices: [(line: "choice.give", next: "thanks"), (line: "choice.wait")]),
        (id: "thanks", speaker: "watchman", line: "watch.thanks",
         do: [TakeItem("cup"), Set("delivered", true), StartSequence("sunrise")]),
        (id: "done", speaker: "watchman", line: "watch.go_home"),
    ])],
    sequences: [(id: "sunrise", tracks: [
        [Lock, WaitDialogue("watchman"), Do([Emit("open_shutter")]), FadeOut(2.0), Unlock, Do([Checkpoint("end")])],
    ])],
)
~~~

`data/story/lang/en.ron`:

~~~ron
{
    "name.watchman": "Watchman",
    "item.cup": "Cup of coffee",
    "prompt.take": "[E] Take the cup",
    "prompt.talk": "[E] Talk",
    "watch.cold": "Cold night. There is coffee inside.",
    "watch.ask": "Bring me a cup before the sun is up, would you?",
    "watch.smell": "Is that for me?",
    "watch.thanks": "Just in time. Look, the sun.",
    "watch.go_home": "Go home. I will manage now.",
    "choice.give": "Here, drink it.",
    "choice.wait": "Not yet.",
}
~~~

`data/story/play/finish.ron`:

~~~ron
// The whole route: ask, fetch, give, look again.
[At((3, 0, 2)), Settle, Look("watchman", 1.5), Press, Settle, LookAway,
 At((0, 0, -4)), Look("cup", 1.0), Press, Settle, LookAway,
 At((3, 0, 2)), Look("watchman", 1.5), Press, Settle, Choose("choice.give"), Settle, Wait(3.0),
 Press, Settle]
~~~

`data/story/play/refuse.ron`:

~~~ron
// Fetch first, refuse once, then give.
[At((0, 0, -4)), Look("cup", 1.0), Press, Settle, LookAway,
 At((3, 0, 2)), Look("watchman", 1.5), Press, Settle, Choose("choice.wait"), Settle,
 Press, Settle, Choose("choice.give"), Settle, Wait(3.0)]
~~~

`data/npcs/points.ron`:

~~~ron
(points: [(name: "watchman")], links: [])
~~~

`data/npcs/watchman.ron`:

~~~ron
(
    character: "person",
    start: "watchman",
    face: 0.0,
    look: (distance: 5.0, angle: 1.4),
)
~~~

Copy `game/data/characters/person.ron` to `data/characters/person.ron`.

~~~sh
story-engine check data art
~~~

Expected: `0 errors, 0 warnings`. The `check` run reads `art/level.gltf`, so the NPC point `watchman` and its
spawn are matched. The [transcript](../../../docs/guide/story.md#add-a-new-story) of `finish.ron` ends with:

~~~text
[   7.43] item - cup
[   7.52]   Just in time. Look, the sun.
[   9.67] event open_shutter
[   9.67] fade out 2.0s
[  11.65] checkpoint end
[  14.67]   Go home. I will manage now.
flags: delivered=1
~~~

## Stage 12: light

~~~sh
story-engine pack art/level.gltf --out art/level.pak --bake preview
~~~

Expected: `bake main 128x128, 50 probes, 2 samples`, `0 errors, 0 warnings`.

## Stage 13 to 15: play, budget, package

The data and models are ready. For a playable version, adapt the [generated game](../../../docs/guide/game-loop.md), including its route test and required language keys.
Then walk the route of `plan/map.md` in the game, record it, and follow [verify and ship](verify-and-ship.md).

`plan/progress.md`:

~~~markdown
# Progress
- Engine revision: <git rev>. Game folder: <path>. Build: cargo build --release.
| Chapter | Region | Step | State | Proof |
|---|---|---|---|---|
| C1 | R1 | plan, map | done | plan/regions/R1.md |
| C1 | R1 R2 | level | done | art/level.png |
| C1 | - | story and scripts | done | check: 0 errors |
| C1 | - | light | done | art/level.pak |
| C1 | - | game program | open | adapt the generated game |
Next action: adapt the generated rules and route test. Last failed command: none.
~~~
