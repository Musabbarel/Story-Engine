# Fix a failed check

Every engine error has the same shape and a code. Read all of them: the engine reports every problem of one
run.

~~~text
E0205 input_binding_conflict  i/input.ron: action "whistle"
  ölçülen: Pad(DPadDown) also bound to "drop"   sınır: one action per binding
  düzelt: Keep the binding on one action only, or choose another key for one of them.
  bilgi: story-engine explain E0205
~~~

The labels are Turkish and fixed: `ölçülen` = measured, `sınır` = limit, `düzelt` = fix, `bilgi` = more.

## Steps

1. Read the file and object in the first line.
2. Read `ölçülen` and `sınır`. For an unknown name, `sınır` shows the closest existing one.
3. Apply `düzelt`.
4. For the cause run `story-engine explain <code>`.
5. Run the same command again, then the whole folder.

A failed command exits with code 1. An old output file may still be there: do not count it as success.

## Code ranges

| Codes | Area | Page |
|---|---|---|
| E0001 to E0011 | command line, bench, preview | [testing](testing.md) |
| E0100 to E0104 | Vulkan device | [install](install.md) |
| E0200 to E0210 | input | [input](input.md) |
| E0300 to E0306 | systems | [systems](systems.md) |
| E0400 to E0431 | rendering, materials | [materials](materials.md), [lighting](lighting.md) |
| E0500 to E0504 | physics | [physics](physics.md) |
| E0550 to E0563 | items, explosives | [items](items.md), [explosives](explosives.md) |
| E0600 to E0618 | story | [story](story.md) |
| E0700 to E0721 | models, packing, baking | [models](models.md), [baking](baking.md) |
| E0900 to E0908 | audio | [audio](audio.md) |
| E0950 to E0960 | saves, settings | [saves](saves.md), [settings](settings.md) |
| E1050 to E1060 | NPCs | [npc](npc.md) |
| E1100 to E1105 | particles, vehicles | [particles](particles.md), [vehicles](vehicles.md) |
| E1200 and above | checking, run time | [files](files.md) |

The full list is [docs/ai/errors.md](../ai/errors.md). Ranges group by area; a code can belong to a
neighbouring page, so read its `explain` text.

## Common ones

| Code | First repair |
|---|---|
| E0704 triangle budget | check the node's `kind`, remove hidden faces, then `story-engine preview` |
| E0708 trigger extra | move the trigger into `story.ron` |
| E0709 unknown node property | compare the spelling ([properties](../ai/assets.md#custom-properties-gltf-extras)) |
| E1052 missing NPC point | give coordinates or a spawn; check level and NPC files together |
| E1200 unknown data file | move it to a [recognized folder](files.md#add-a-new-data-file) |
| E1300 loading timeout | keep drawing while loading; check `ready` |
