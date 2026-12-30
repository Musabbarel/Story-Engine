# Where each value lives

A game is data files, `.glb` models and a little Rust code. Each value has one owning file. Edit that file,
never a generated one. `story-engine check` reads the data and models; it does not read your Rust code.

The included test game is the working example. Paths in the tables are relative to `game/`.

## The repository

| Folder | What it holds |
|---|---|
| `engine/` | the engine library; change it only if the engine must change |
| `cli/` | the `story-engine` command |
| `pack/` | the glTF to package library |
| `game/` | the test game: `assets/`, `data/`, `src/` |
| `sample/starter/` | three free example models: level, person, hands ([inventory](../../sample/starter/README.md)) |
| `skill/`, `docs/guide/`, `docs/ai/` | how to make a game, how to change one thing, exact reference |
| `target/` | build output and generated packages |

## Change this, edit that

| To change | File | Read by |
|---|---|---|
| Level, prop kinds, movement, credits, ending | `data/stage.ron`, `assets/test_world.glb` | `Stage::load` |
| People, hands and clips | `assets/*.glb`, `data/characters/` | stage |
| Dialogue, triggers, translations | `data/story/` | stage |
| NPCs, items, explosives | `data/npcs/`, `data/items/`, `data/explosives/` | stage |
| Effects and surfaces | `data/effects/`, `data/tables/materials.ron` | stage |
| Sounds and keys | `data/sounds.ron`, `data/sounds/`, `data/input.ron` | stage |
| Vehicles and extra locations | `data/vehicles/`, `src/drive.rs`, `src/view.rs` | test world |
| Rules, HUD, extra save data | `src/lib.rs` (generated game uses `src/rules.rs`) | [Rules](game-loop.md) |
| Title, game id, version | `src/main.rs`, `Cargo.toml` | runner |

## Generated files and player files

| What | Where | Note |
|---|---|---|
| Packed models | `target/test-dunyasi/*.pak` | made on start from `assets/*.glb`, remade when the source changed |
| Saves and settings | Linux `~/.local/share/story-engine-test-world/`, Windows `%APPDATA%\story-engine-test-world\` | the folder is the game id; `$XDG_DATA_HOME` replaces `~/.local/share` |

Do not edit a `.pak` file. Delete it to force a rebuild.

## Add a new data file

`check` decides what a `.ron` file is by its name and folder.

| Name or folder | Checked as |
|---|---|
| `stage.ron`, `sounds.ron` | stage settings and sounds |
| `story.ron`, or a folder with `lang/` | story; scripts in `play/` are played |
| `items/`, `explosives/`, `vehicles/`, `npcs/` | that kind |
| `effects/` | particle effect |
| `characters/` | character; the file stem is the character's name |
| `input.ron`, `bindings.ron`, `menu.ron`, `*.input.ron` | key bindings |
| `budgets.ron`, `asset-profile.ron` | budgets, asset profile |
| `tables/` | your own table, listed as `not checked` |

1. Put the file in the folder of its kind.
2. Run it from the repository root.

~~~sh
story-engine check game/assets game/data
~~~

Expected last line: `0 errors, 0 warnings`. A `.ron` that matches no row gives warning E1200.

## Find who uses a name

1. Search the data and code for the name, for example the sound `door`.

~~~sh
grep -rn '"door"' game/data game/src
~~~

2. Change the name in every file the search shows.
3. Run the check above, then start the game to exercise the names looked up by Rust rules.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E1200 | a `.ron` file that no rule recognises | move it into the folder of its kind |
| Change does not show in the game | you edited a copy or a package | edit the file in the table above |
| Game fails after swapping only the level | the code looks up node names of the test world | keep the node names, or change the code too |
| `check` passes but the game stops on load | a name only the game knows is wrong | read the printed code; fix the name |

Full rules: [file detection](../ai/assets.md#story-engine-check).
