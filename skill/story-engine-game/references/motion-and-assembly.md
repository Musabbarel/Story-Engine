# Animation, assembly, story wiring and light

## Animation

1. List the clips each person needs: `idle` always; `walk` if it moves; `talk` if it speaks; `react` or
   `death` if it is hurt. The person script has these six: idle walk run talk react death.
2. Add gestures with `clip(name, times, turns)` ([recipe](../../../docs/guide/animation.md#add-a-new-clip)).
3. Lengths: idle 2 s, walk 1 s per two steps, gestures 1 to 2 s.
4. For walks set `walk_clip_speed` to the `ground_speed_m_s` that `preview --clip` reports.
5. Put `foot` events at the contact times.
6. Self-check: open the clip sheet. Limbs stay attached, knees bend backwards, nothing sinks.

## Assembly

Keep one folder per game:

~~~text
mygame/
  plan/            brief, parts, map, chapters, regions, characters, assets, progress, evidence
  art/             model sources and intermediate exports
  assets/          runtime .glb files
  src/             generated runner, rules and route test
  data/story/      story.ron, lang/en.ron, play/*.ron
  data/npcs/       points.ron, one file per NPC
  data/characters/ one file per rig
  data/items/      item files
~~~

The names that must match across files:

| Name | Appears in |
|---|---|
| spawn name | level node, NPC point, game code |
| NPC file name | story actor id, speaker |
| character | NPC `character`, `characters/<name>.ron` stem |
| clip | model animation, action `clip` |
| interactable id | story and matching stage prop, item or NPC |
| item id | item file and stage slots, with level spawn `item_<model>` |
| text key | story, `lang/*.ron` |

Run `story-engine check assets data` after every change. It checks names across files and lists what it could
not check under `not checked`.

## Story wiring

1. One flag per fact that later text depends on.
2. One interactable per thing, `once: true` if it vanishes.
3. Dialogue start node: branches on flags, most advanced state first, plain `next` last.
4. A checkpoint after each chapter and before anything that can fail.
5. One play script per ending and one per refusal. Run `check` and read the transcript.
6. Area triggers: not active on the first step after loading a save.

## Light

1. Mark fixed geometry `light_static`.
2. Add point, spot or sun lights as glTF `KHR_lights_punctual` nodes; in Blender, export lights.
   An intensity of 30 with range 8 lit the worked example's room.
3. Bake: `story-engine pack art/level.gltf --out art/level.pak --bake preview`. This checks the source only. The game bakes its own copy from `assets/level.glb` using the settings in `src/main.rs`.
4. Set sky, fog and sun direction in game code ([lighting](../../../docs/guide/lighting.md)) in `Rules::loaded` on `view.env`.
5. Delete the package after changing bake settings; a newer package skips the bake.
