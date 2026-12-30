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
| Walls, floors, spawns, pickups | `assets/test_world.glb` | `src/world.rs`, `src/view.rs` |
| A person's shape and clips | `assets/person.glb`, `data/characters/person.ron` | `src/view.rs`, `src/content.rs` |
| Hands and held clips | `assets/hands.glb`, `data/characters/hands.ron` | `src/content.rs` |
| Car, boat, road, pool | `assets/car.glb`, `boat.glb`, `road.glb`, `pool.glb`, `data/vehicles/` | `src/drive.rs` |
| Flags, triggers, dialogue | `data/story/story.ron` | `src/world.rs` |
| Every text on screen | `data/story/lang/tr.ron` | `src/content.rs` |
| NPC routes and states | `data/npcs/` | `src/world.rs` |
| Items and explosives | `data/items/`, `data/explosives/` | `src/content.rs` |
| Particles | `data/effects/` | `src/content.rs` |
| Surface hit feedback | `data/tables/materials.ron` | the game itself; `check` does not validate it |
| Keys and pad buttons | `data/input.ron` | `src/main.rs` |
| Sounds | `src/sound.rs`, names in `src/content.rs` | the test game generates them; it has no sound files |
| Camera, lights, sky | `src/view.rs` | the game |
| Rules of play | `src/systems.rs`, `src/world.rs` | the game |
| What a save holds | `src/save.rs` | the game |
| Title, game id, version | `src/main.rs`, `Cargo.toml` | the FPS runner |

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
3. Run the check above, then start the game. `check` cannot verify names that only the game knows (sounds,
   models, sockets, damage kinds, events); it lists them under `not checked` and the game verifies them
   when it loads.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E1200 | a `.ron` file that no rule recognises | move it into the folder of its kind |
| Change does not show in the game | you edited a copy or a package | edit the file in the table above |
| Game fails after swapping only the level | the code looks up node names of the test world | keep the node names, or change the code too |
| `check` passes but the game stops on load | a name only the game knows is wrong | read the printed code; fix the name |

Full rules: [file detection](../ai/assets.md#story-engine-check).
