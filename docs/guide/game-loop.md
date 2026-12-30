# Write the game code

## Create a game

[Install](install.md) the CLI and Rust toolchain. From the engine checkout, choose a new or empty
directory. The second argument is the game directory itself. Use a short lowercase Rust name
starting with a letter, with digits or underscores between words.

~~~sh
story-engine new game night_shift ../night_shift
cd ../night_shift
story-engine check .
cargo test --release
cargo run --release -- --headless --frames 2 --screenshot target/start.png
~~~

Open the picture. The test plays the coffee delivery to the end. The two-frame run checks startup.
For a window use `cargo run --release`. The generator uses local engine paths when it finds the
checkout from the current directory or executable. Otherwise Cargo fetches the engine from Git.
Check the generated manifest before moving the project.

## Follow one interaction

Read the generated files alongside the [kit reference](../ai/fps.md).

1. [main.rs](../../cli/templates/game/src/main.rs) sets the window title and save folder in
   `About`. The runner calls `load`, which packs changed models into `target/paks`, bakes
   `level`, loads the stage and creates `Game<Coffee>`.
2. [stage.ron](../../cli/templates/game/data/stage.ron) selects the level, item order and ending.
   Keep the level name in sync with the bake call. Set the author before shipping.
3. [rules.rs](../../cli/templates/game/src/rules.rs) implements `fps::Rules`. At start and reset,
   clear state and resolve names once with `stage.prop` and `stage.event`. Propagate errors with `?`.
4. Picking up the cup calls `interacted`. The rule starts a timer, raises `got_cup` and moves
   the crate. Each `step` subtracts one tick, 60 per second. When dialogue raises `served`,
   `event` raises the hot or cold outcome. Follow the names in
   [story.ron](../../cli/templates/game/data/story/story.ron) through to the end event.
5. `hud` draws the remaining seconds with `format_args!` and returns false to keep the standard HUD.
   Keep frame callbacks allocation-free. Save the timer and pickup state in `save` and restore
   them in `load`. The stage already saves the prop position.

## Replace the delivery

Change one beat at a time. Keep the menu and HUD language keys when replacing dialogue.
Before removing a spawn or event, remove its lookup from the rules and update
[play.rs](../../cli/templates/game/src/play.rs). Change its route and assertions with the level.
For a story that needs no Rust rules, use `Game<()>` and pass `()` to `Game::new`. Replace
the coffee-specific test and remove the unused rules module too.

For each change run the checks above. Record a complete route with
`cargo run --release -- --record target/walk.rec`. Replay with the recorded frame count, for example
`cargo run --release -- --headless --frames 600 --input target/walk.rec --screenshot target/end.png`.
Check the ending, `allocs.per_frame_max` and `validation_messages` (both counters must be zero).
See [testing](testing.md) and [shipping](shipping.md).
