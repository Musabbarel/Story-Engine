# Modelling characters, regions and assets

The guide pages have complete scripts that need only Python: [person](../../../docs/guide/characters.md),
[cup](../../../docs/guide/models.md), [room](../../../docs/guide/level.md). Copy a script into `art/`, change
its numbers and shapes, run it inside `art/`. Use Blender instead if the user has it and prefers it.

Rules for every model: metres; Y up; front faces -Z; apply scale; one palette texture of flat swatches
(16 × 4 for four colours); at most 2 materials per object; origin where code holds or places it.

## Characters

1. Start from the person script (1.75 m, 17 bones). Keep the bone names.
2. Make each person readable at 427 × 240 from 5 m: one strong colour, one shape that differs (hat, long coat,
   wide shoulders, short height).
3. Build order: legs and hips, torso, head, arms, then the one distinguishing part. Each box follows one bone.
4. Budget, retro profile, 3000 triangles: body about 200, head detail 100 to 300, clothes up to 1000.
5. Height: change `BONES` and `PARTS` by one factor. A child is about 0.75 of an adult.
6. Keep the sockets `socket_hand_r`, `socket_hand_l`, `socket_head`.
7. Self-check: `story-engine check`, `story-engine preview art/name.gltf --out name.png`. Open the picture:
   feet on the floor, no limb inside the body, front marked by the nose, colours distinct.

## Region models

1. Grey box first: one box per floor, wall and lintel, each with `collider: "box"` and `light_static`.
2. Split a wall at every opening. One box over a doorway seals it.
3. Add spawns: `player`, one per NPC, one per movable or item, one per camera or walk point.
4. Then add detail in this order: large shapes (roof, furniture), then colour, then small props.
5. Budget: 800 triangles per prop, 3000 per building, 100000 visible in total (warning E0716 above).
6. Give doors and movable things their own node with `spawn` and no collider.
7. Self-check: `preview` the level, then `--node` on each important part. Compare `size_m` with the region plan.

## Assets

| Asset | Make | Size | Check |
|---|---|---|---|
| held item | box and cylinder shapes, origin at the grip | pistol 0.24 long, cup 0.14 high | `preview`; [items](../../../docs/guide/items.md) |
| furniture | boxes: top, legs | table 0.9 high, seat 0.45 | `preview --node` |
| trees, plants | crossed flat shapes or low cones | 2 to 5 m | under 1000 triangles |
| sound | see [audio](../../../docs/guide/audio.md) | under 2 s for effects | play it once in the game |
| particles | effect file, see [particles](../../../docs/guide/particles.md) | | run the particle example |

Record for each asset: source file, size, triangles, who owns it, preview picture.
