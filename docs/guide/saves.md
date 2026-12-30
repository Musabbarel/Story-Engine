# Save and load progress

The engine writes save slots: the story state plus your game's own data. A write runs on a background
thread and keeps the previous good save as a backup. You decide what your game stores and when. There is no
save menu, slot list screen, cloud sync or slot deletion.

## Where it lives

| What | File or folder |
|---|---|
| Save store | `story_engine::save::SaveStore` ([reference](../ai/saves.md#api)) |
| What the test game stores | `engine/src/fps/stage/save.rs` and `game/src/lib.rs` |
| Story checkpoints | `Checkpoint("name")` in `story.ron` ([triggers](triggers.md#save-a-checkpoint)) |
| Player's files | Linux `~/.local/share/<game id>/`, Windows `%APPDATA%\<game id>\` |
| Slots | `saves/<slot>.sav`, the one before it `.bak` |

The test game's id is `story-engine-test-world`, set in `game/src/main.rs`. In the test game the yard saves
to slot `auto`, the road and the lake to `road` and `lake`. F6 saves in those two places, F9 loads, F5
resets. The yard saves when the story raises a checkpoint.

## Add a checkpoint

1. In `story.ron` add the action to the trigger or interactable where progress must be kept.

~~~ron
        (id: "inside", on: Enter(Box(min: (-2, 0, -8), max: (2, 3, -4))), do: [Checkpoint("inside")]),
~~~

2. Run `story-engine check game/assets game/data`. Expected: `0 errors, 0 warnings`.
3. Walk into the box. The HUD shows the saved notice. Press F9: you return to that moment.

Put the box past the event it protects, so that loading does not replay a long scene.

## Add a value to the save

1. In the [generated game](game-loop.md), add `lamps_lit: u8` to `State` in `src/rules.rs`.
2. Update `State` literals to preserve the count. The existing `out.set(self.state)` and
   `self.state = saved.get()?` already carry the whole struct.
3. Save, change the count, reload and compare. Test old saves separately after schema changes.

Values that belong to the story (flags, items) are saved without any code: declare them in `story.ron`.

## Change the story without breaking saves

A renamed flag or node makes an old save fail with E0615. Declare it in the story with `renamed` or
`removed` ([story reference](../ai/story.md)).

## Save from your own program

The complete program is `engine/examples/saves.rs` (checkpoint, list, load, restore, settings).

~~~sh
cargo run -p story-engine --example saves
~~~

## To change this, edit that

| Effect | Where | Values |
|---|---|---|
| Save folder | game id | 1 to 32 of `a-z 0-9 _ -`, starting with a letter or digit |
| Slot name | first argument of `checkpoint` | same rule |
| Checkpoint label | second argument of `checkpoint` | text |
| Test folder | `SaveStore::open_in(dir, version)` | any directory; one game process per directory |

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| "save failed" on screen | the folder cannot be written, or a value is NaN (E0955) | check the folder and the value |
| Load gives an older state | the newest file was damaged and the backup was used | tell the player; `damaged` says why |
| A `*.damaged-N` file appears | a file failed its checks and was set aside | keep it for diagnosis; it is never deleted |
| Old save refused after an update | new field without `#[serde(default)]`, or story names changed | add the default or `renamed` |
| E0950 to E0960 | other save and settings errors | `story-engine explain E0955` and so on |
