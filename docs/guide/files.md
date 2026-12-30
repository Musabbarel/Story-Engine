# Locate a change

Use the included [game](../../game/) as a working example. Paths below are relative to `game/`.
Start with the file that owns the value. Follow its consumer when adding a new name.

| Change | Author here | Follow through |
|---|---|---|
| Level or rig | `assets/test_world.glb`, `person.glb`, `hands.glb` under `assets/` | `src/main.rs` packs, `src/view.rs` draws |
| Other places | `assets/car.glb`, `boat.glb`, `road.glb`, `pool.glb` under `assets/` | `src/drive.rs`, `data/vehicles/` |
| Rules or names | `src/lib.rs`, `src/systems.rs`, `src/world.rs` | `src/content.rs` resolves data and names |
| Speech or objectives | `data/story/story.ron`, `data/story/lang/tr.ron` | `data/npcs/`, `data/characters/` |
| Equipment | `data/items/`, `data/explosives/` | hand clips, sockets, item slots |
| Feedback | `data/effects/`, `data/tables/materials.ron` | `src/sound.rs`, `src/view.rs` |
| Controls and persistence | `data/input.ron`, `src/save.rs` | `src/main.rs` and the FPS runner |

Edit source assets. Packages in `target/test-dunyasi/` are generated.
The [starter inventory](../../sample/starter/README.md) describes three separate example GLBs.
Its node names differ from the test world. Swapping only the level breaks references.

~~~sh
story-engine check game/assets game/data --json
~~~

Inspect warnings and `not_checked` even on success. Resolve game-only names during actual load.
See [file detection and cross-checks](../ai/assets.md#story-engine-check).
