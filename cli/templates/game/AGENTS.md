# {title}

A first-person game on Story Engine. `data/` says what is there, `assets/` how it looks, `src/rules.rs` holds the
one rule the data cannot say. Engine and its documentation: {engine_at}

## Run, check, look, record

    cargo run --release                                                   # play (window)
    cargo test --release                                                  # plays to the end without a window
    story-engine check .                                                  # models and data; 0 errors, 0 warnings
    cargo run --release -- --record target/walk.rec                       # play and keep the input
    cargo run --release -- --headless --frames 600 --input target/walk.rec --screenshot target/shot.png
    story-engine preview assets/level.glb --out target/level.png          # a model from 4 sides

The headless run prints a JSON report: `allocs.per_frame_max` and `validation_messages` must be 0. Look at the
picture after every change that can be seen.

## The game now

Walk to the guard, fetch the coffee from the table inside, bring it back while it is hot. The end screen follows.

## To change X, edit Y

| X | Y | Guide page |
|---|---|---|
| a text, a language | `data/story/lang/*.ron` | story.md |
| what is said, when, and what it causes | `data/story/story.ron` | story.md |
| a rule, a number on screen, what a save keeps | `src/rules.rs` | game-loop.md |
| speeds, health, reach, item order, title, author, the ending event | `data/stage.ron` | settings.md |
| keys | `data/input.ron` | input.md |
| sounds | `data/sounds.ron`, recordings in `data/sounds/` | audio.md |
| items, weapons, explosives | `data/items/`, `data/explosives/` | items.md |
| people and their routes | `data/npcs/`, `data/characters/` | npc.md |
| particles, what breaking shows | `data/effects/`, `data/tables/materials.ron` | particles.md |
| the place, its things, where people start | `assets/level.glb` (nodes with a `spawn` property) | level.md |
| name in the window, save folder | `src/main.rs` | install.md |

The guide pages are in `docs/guide/` of the engine; start with its README.md. `docs/ai/fps.md` there is the kit.
`src/play.rs` steers to places of this level: update it when you move things, and keep it passing.

## Rules

- A wrong name or value stops the game with every problem at once: `ölçülen` what was found, `sınır` what is allowed,
  `düzelt` what to do. `story-engine explain <code>` says more.
- Nothing in `step`, `event` or `hud` may allocate.

## Licence

Replace "Your Name" in `data/stage.ron` with your name before shipping.
Keep "Made with Story Engine": the kit shows it on the Credits screen and at the end. Ship `licenses/` with the game.
The models in `assets/` and the files of `data/` are CC0.
