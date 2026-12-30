# Breaking things

Glass, wood, concrete, brick and ceramic objects can be cut into pieces when the level is packed and fall
apart when hit. Pieces that lose support fall. The pieces are cut offline; nothing is cut while playing.

## Where it lives

| What | Where |
|---|---|
| Which object breaks | node custom properties `breakable`, `break_material` in the level `.glb` |
| Dust and sound per material | `game/data/tables/materials.ron` ([materials](materials.md)) |
| Runtime | `story_engine::fracture` |
| Reference | [offline cutting and records](../ai/fracture.md) |

## Make an object breakable

1. In the model tool add to the node: `breakable = true`, `break_material = "glass"`.
2. Optional: `break_threshold` (N·s needed to break), `break_pieces` (2 to 32), `break_anchor = true` to
   hold the pieces touching the floor, `break_event = "name"` to break it from the story.
3. Export with custom properties and pack.

~~~sh
story-engine check game/assets
~~~

Expected: `0 errors`.

4. Shoot it in the game. To see breaking alone run `cargo run --release -p story-engine --example break`, which
   writes pictures to `target/shots/break-*.png`.

## To change this, edit that

| Effect | Property | Values |
|---|---|---|
| Strength | `break_threshold` | N·s, 0 or more; default from material |
| Number of pieces | `break_pieces` | 2 to 32 |
| What holds it up | `break_anchor` | bool or a node name whose box marks the held part |
| Story break | `break_event` | an event name |
| Behaviour | `break_material` | ceramic shatters completely |

A breakable stays a separate object, so each costs draw calls.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0802 | a piece record is wrong | the message lists all; pack again |
| Object never breaks | impulse below the threshold | lower `break_threshold` |
| Whole thing falls after one hit | no anchor, or a thin footing | add `break_anchor` |
| Pieces float | they are fixed by an anchor | move the anchor |
| Debris disappears | the pool holds 512 loose pieces | reserve more body slots |
