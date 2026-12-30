# NPCs: people who stand, walk, look and react

An NPC is a person with a capsule body that stands, walks a route along points you draw, turns to the player,
talks, and reacts to noise, sight or damage. There is no navigation mesh: walking follows the links between
points. At most 16 NPCs, 128 points and 256 stops per route. The module draws nothing; the game draws the model.

## Where it lives

| What | File |
|---|---|
| Points and links | `game/data/npcs/points.ron` |
| One file per NPC; file name = NPC name = story actor id | `game/data/npcs/<name>.ron` |
| Animation actions | `game/data/characters/person.ron` |
| Start spawns in the level | spawn `npc_guard` etc. in `game/assets/test_world.glb` |
| Code that runs NPCs | `game/src/world.rs`, `game/src/systems.rs` |
| Reference | [NPC files](../ai/npc.md#folder), [states](../ai/npc.md#states), [story link](../ai/npc.md#story) |

## Add a new NPC

A porter who walks between a gate and a shed. This folder passed `check`.

`npcs/points.ron`:

~~~ron
// Positions are feet positions in metres. Links are walkable straight lines.
(points: [(name: "gate", at: (0.0, 0.0, 0.0)), (name: "yard", at: (4.0, 0.0, 0.0)), (name: "shed", at: (4.0, 0.0, -5.0))],
 links: [("gate", "yard"), ("yard", "shed")])
~~~

`npcs/porter.ron`:

~~~ron
(
    character: "person",
    start: "gate",
    face: 3.14,
    walk_speed: 1.3, walk_clip_speed: 1.3,
    route: (mode: PingPong, stops: [(point: "gate", wait: 3.0), (point: "shed", wait: 5.0, face: 1.57)]),
    look: (distance: 5.0, angle: 1.4),
    sight: (distance: 12.0, angle: 0.8),
    health: 100.0,
    reactions: [(on: Hurt, do: Flee)],
)
~~~

1. Put the two files in `npcs/` and copy `characters/person.ron` next to it, then run
   `story-engine check <folder>`. Expected: `0 errors`.
2. To add it to the test game, put `porter.ron` in `game/data/npcs/`, add its points and links to the existing
   `points.ron`, and add an actor to the story: `(id: "porter", name: "name.porter")` plus the text.
3. Run `story-engine check game/assets game/data`. Start the game and walk to the porter.

Steps 2 and 3 were not run for this page. The test game looks up `npc_guard` and `npc_walker` by name in places;
a new name may need code: TODO(game-api).

## Change an NPC

### Change where it stands and faces

`start` names a point. `face` is the heading in radians: 0 looks along -Z, positive turns left, 3.14 looks +Z.
A point without `at` uses the level spawn of the same name.

### Make an NPC walk a route

1. Add the points to `points.ron`, with `at` or a level spawn.
2. Add `links` between neighbours. A link is a straight line; keep it clear of walls, `check` cannot see them.
3. In the NPC file: `route: (mode: Loop, stops: [(point: "a", wait: 2.0), (point: "b")])`. `Loop` returns to the
   first stop, `PingPong` walks back, `Once` stops at the end.

### Change speed

`walk_speed` in m/s. Keep `walk_clip_speed` equal to the clip's real ground speed ([animation](animation.md)).

### Make it react

`reactions: [(on: Noise("shot"), do: React("react")), (on: Hurt, do: Flee)]`. `on`: `Noise("name")`, `Seen`,
`Hurt`. `do`: `React("action")`, `Flee`, `Follow`, `Attack`. The first match wins. Noise names come from the game;
the test game's walker uses `shot`.

### Turn its head to the player

`look: (distance: 6.0, angle: 1.6)`. `angle` is half the cone in radians.

### Make it attack

Add `sight`, `attack: (range: 1.5, every: 1.2)` and a reaction `(on: Seen, do: Attack)`. The attack is one
press; game code passes it to a weapon.

### Control it from the story

Name the file as the story actor. `Move("porter", "shed", 0.0)` sends it to a point, `Anim("porter", "wave")`
plays an action, and speaking in a dialogue makes it face the player. To wait for arrival, declare event
`porter_arrived` and use `[Move("porter", "shed", 0.0), WaitEvent("porter_arrived")]`.

## To change this, edit that

| Effect | Field | Unit, range | Default |
|---|---|---|---|
| Model and actions | `character` | file stem in `characters/` | required |
| Walk, run speed | `walk_speed`, `run_speed` | 0.1 to 10, up to 12 m/s | see reference |
| Body size | `radius`, `height` | 0.1 to 1, up to 3 m | 0.35, 1.8 |
| Heading at start | `face` | -7 to 7 rad | 0 |
| Wait at a stop | `wait` | 0 to 3600 s | 0 |
| Health | `health` | 1 to 1e6 | none |
| Follow distance | `follow_distance` | up to 30 m | 2.0 |
| Which action for walking | `actions: (idle:, walk:, run:, talk:, turn:)` | action names | same names |

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E1052 | unknown point, character, action or noise | use the name shown |
| E1053 | value out of range | see table |
| E1055 | no chain of links between two stops | add links |
| E1057 | starts inside a wall | move the point |
| E1060 on stderr | stuck: a link goes through something | move a point, split the link |
| NPC does not move | no `route`, or stuck, or `Disabled` | check the file and links |
| Feet slide | clip speed differs from walk speed | set `walk_clip_speed` |
