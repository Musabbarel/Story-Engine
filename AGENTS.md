# AGENTS.md

Story Engine: a from-scratch Rust + Vulkan 1.3 engine for short, story-driven, low-poly first-person games.
Its main users are AI agents, so every command prints plain text (or JSON) you can read.
Making a game from a story? Start with the skill `skill/story-engine-game/SKILL.md`, then the task index `docs/guide/README.md`.
The game loop of a first-person game is `fps::run`; `test-dunyasi` (folder `game/`) is a whole game on it.
The engine is in development: names and functions can still change.

## Setup and build

Rust is installed per user via rustup (stable, minimal + clippy + rustfmt). If `cargo` is not on PATH:

    export PATH="$HOME/.cargo/bin:$PATH"

    cargo build --release      # binary: target/release/story-engine
    cargo test
    cargo clippy --all-targets -- -D warnings
    cargo fmt --check

Needs a Vulkan 1.3 GPU driver, and `glslc` at build time (package `shaderc`). Only `run` and
`bench` without `--headless` need a graphical session: they open a real window.

## Commands that exist now

    story-engine run [--scene sample|stress|night [--features LIST]]
    story-engine run --headless --frames N [--size WxH] [--screenshot out.png [--at FRAME]] [--scene sample|stress|night [--features LIST]]
    story-engine bench --frames N [--warmup W] [--headless] [--size WxH] [--scene empty|stress|night] [--json]
    story-engine shader FILE.glsl --out FILE.spv
    story-engine pack INPUT.glb --out OUT.pak [--bake preview|final] [--json]
    story-engine preview FILE.glb --out OUT.png [--clip NAME] [--node NAME] [--frames N] [--size WxH] [--json]
    story-engine check PATH... [--json]
    story-engine explain <code> [--json]
    story-engine explain --markdown > docs/ai/errors.md     # after adding an error code; a test checks it
    story-engine bench --headless --frames N [--scene ...] --save-baseline FILE | --baseline FILE   # docs/ai/bench.md
    story-engine new system NAME DIR                        # DIR/NAME.rs: working system with spec and test
    cargo run --release -p story-engine-cli --example costs # writes docs/ai/costs.md, about 10 min or more
    story-engine help

    cargo run --release -p story-engine-game                    # binary: test-dunyasi, the playable test world (window)
    test-dunyasi [--record FILE]
    test-dunyasi --headless --frames N [--input FILE] [--size WxH] [--screenshot PNG [--at FRAME]] [--record FILE] [--bench]

    cargo run --release -p story-engine-pack --example crates                 # a small whole game
    cargo run --release -p story-engine-pack --example lake_walk -- [--no-mirror] [--view X,Z,YAW,PITCH]

- `crates` is the small example of a game on the kit (`docs/ai/fps.md`); `lake_walk` is the winter lake sample on foot,
  a program that draws for itself. Both also take the flags of `test-dunyasi` (`--headless --frames N ...`, `--bench`)
  and `--render WxH|native`, `--aa`, `--smooth`.
- `test-dunyasi` runs from any directory inside the repo. Keys are on screen; Escape pauses, a click or
  "Devam" goes on. It packs `game/assets` into `target/test-dunyasi/` and bakes the sky light on first start.
- `--headless` replays recorded input, one 60 Hz step per frame, and prints a JSON report (same input, same
  report). `--bench` paces to 60 FPS and adds load, frame, CPU and GPU times. Recorded inputs for pictures and
  a 68 s walk: `cargo test --release -p story-engine-game --test tour -- --ignored`.
- `run` shows a scene in a window with a moving camera until it is closed or Escape is pressed. For people.
- `run --headless` renders a built-in scene (default: sample) without a window or display server, writes frame FRAME
  (default: the last) as PNG and prints the state as JSON. This is how you look at your work.
- `run` and `bench` take `--render WxH|native` (3D size, default 427x240), `--aa` (smooth edges), `--smooth` (blended texels);
  `--features all,mirror` adds planar reflections to the night scene.
- `bench` skips W warm-up frames (default 60), measures N frames (N >= 1) at 60 FPS and prints frame, CPU and GPU
  mean/p99/max ms, GPU ms per pass, draw counts, GPU memory, allocations per frame, device, resolution, present mode,
  monitor refresh (null when unknown). `--scene stress` takes `--triangles T` and `--draws D`; `--scene night` takes `--features LIST`. `--headless` uses no window.
- `shader` compiles a custom material shader (`docs/ai/materials.md`).
- `pack` turns a glTF into a package, `check` validates models and game data; see `docs/ai/assets.md`.
- `preview` shows a model from 4 sides, or the frames of an animation, as one PNG, and prints its numbers and names as JSON.
  Look at every model and clip you make this way; see `docs/ai/assets.md` and `docs/ai/animation.md`.
- `explain` prints cause and fix for an error code (see the catalog in `engine/src/core/error.rs`).
- Any failure prints the error format below on stderr and exits with code 1. Success exits 0.

No other commands exist. `new scene`, `new prop` and the like are planned, not built.

## Repo map

    engine/src/core/error.rs    error catalog, fixed error format
    engine/src/core/measure.rs  scope timer, percentiles, counting allocator
    engine/src/core/pacing.rs   60 FPS limiter (works on monitors faster than 60 Hz)
    engine/src/render/          Vulkan 1.3 renderer, window or headless   docs/ai/render.md
    engine/shaders/             GLSL, compiled by engine/build.rs
    engine/src/package.rs       package file format and reader      docs/ai/assets.md
    engine/src/core/pool.rs     fixed-capacity handle pool          docs/ai/pools.md
    engine/src/core/arena.rs    frame and zone bump arenas          docs/ai/core.md
    engine/src/core/step.rs     60 Hz fixed step with alpha         docs/ai/core.md
    engine/src/core/input.rs    action map (RON), sampling, record  docs/ai/input.md
    engine/src/core/event.rs    fixed-capacity typed event queues   docs/ai/systems.md
    engine/src/core/names.rs    `Names`: what data files may name   docs/ai/items.md
    engine/src/core/system.rs   system spec, scheduler, budgets.ron docs/ai/systems.md
    engine/src/physics/         rigid bodies, joints, queries, character  docs/ai/physics.md
    engine/examples/            compiled examples quoted by docs/ai (cargo run -p story-engine --example pools|core|input|systems|render|lighting|mirrors|physics|drive|fps)
    engine/src/audio/           mixer, 3D, streaming, offline render  docs/ai/audio.md
    engine/src/story/            story: flags, triggers, dialogue, saves    docs/ai/story.md
    engine/src/combat/           items, weapons, damage (RON)      docs/ai/items.md
    engine/src/combat/explosion.rs  explosives, blasts, chains      docs/ai/explosives.md
    engine/src/vehicle/          car, boat, water, endless road   docs/ai/vehicles.md
    engine/src/fracture/         breaking objects at run time     docs/ai/fracture.md
    engine/src/npc/              NPCs: routes, states, story moves docs/ai/npc.md
    engine/src/save/             save slots, player settings       docs/ai/saves.md
    engine/src/fps/             first-person kit: `Stage`, `Game` with your `Rules`, runner  docs/ai/fps.md
    engine/src/app.rs           what `bench` and `run` do, winit loop, `run_program` for a game's own loop
    cli/src/main.rs             `story-engine` binary, argument parsing
    pack/                       glTF -> package library             docs/ai/assets.md
    bench/                      comparison with Rapier (`--example rapier`)
    game/                       playable test world: simulation (`Game`), drawing and window (`test-dunyasi`), data in game/data
    skill/story-engine-game/    skill: from a story to a finished game, step by step
    docs/guide/                 how to add or change each thing, by task
    sample/                     free starter models (CC0) and a sample scene

## Error format

    E1201 check_path_unreadable  game/data/nope.ron
      ölçülen: No such file or directory (os error 2)   sınır: an existing, readable path
      düzelt: Check the path and permissions.
      bilgi: story-engine explain E1201

The four labels (`ölçülen`, `sınır`, `düzelt`, `bilgi`) are fixed, Turkish on purpose. Run
`story-engine explain <code>` for the cause. Add new errors to the catalog in `engine/src/core/error.rs`
with a unique code; never print an ad-hoc error.

In Rust, one problem is an `EngineError`. Readers of data files, `fps::run` and every `FirstPerson` method return
`Errors`: all problems found, each printed in the format above. `?` turns an `EngineError` into `Errors`, and either into a
`Box<dyn Error>`.

## Measurement notes

- Frame time is the interval between frame starts. CPU ms covers the whole frame section
  (fence wait, acquire, record, submit, present). `cpu_work_ms` leaves out waiting. GPU ms comes from timestamp queries read from the
  finished frame in flight, scaled by timestampPeriod and masked by timestampValidBits.
- The allocation counter counts Rust heap allocations on the main thread, from after winit event
  dispatch until present returns. It does not see allocations made by C code (driver, layers).
- Only binaries that measure install `CountingAlloc` as `#[global_allocator]` (currently `story-engine`).
- Dev builds enable VK_LAYER_KHRONOS_validation when installed and print a note when it is not
  (Arch/CachyOS package: vulkan-validation-layers). The report shows `validation` and `build`.
  Take performance numbers from `--release` only.

## Run with Vulkan validation

Dev (debug) binary, with the layer unpacked under `.tools/vvl`:

    VK_ADD_LAYER_PATH=$PWD/.tools/vvl/usr/share/vulkan/explicit_layer.d \
    LD_LIBRARY_PATH=$PWD/.tools/vvl/usr/lib \
    cargo run -p story-engine-cli -- bench --frames 120

The report shows `"validation": "enabled"` when the layer loaded; messages go to stderr and are counted in
`validation_messages`, which must be 0. The same variables work for `cargo test`.

## Docs for agents

- `docs/ai/bench.md`: baseline gate, what can fail it and why.
- `docs/ai/costs.md` (generated): measured cost per night-scene feature and CPU bench, share of the budget.
- `docs/ai/errors.md` (generated): every error code.
- `docs/ai/lighting.md`: `Environment`, lights, shadow, lightmap and probe data, sky, fog, measured cost.
- `docs/ai/materials.md`: material options, mirrors (ice, water, glass, wall; example `--example mirrors`), custom material shaders.
- `docs/ai/render.md`: loading meshes, textures, materials, whole levels; drawing, characters, held items, UI, particles,
  bloom, detail levels; headless screenshots; changing the renderer. Run `--example render`, `--example layers`, and `--example glass` in story-engine-pack.
- `docs/ai/pools.md`: `Pool<T>`, handles, full-pool policies.
- `docs/ai/core.md`: frame/zone arenas, fixed step.
- `docs/ai/input.md`: bindings RON, per-step sampling, record and replay.
- `docs/ai/audio.md`: 32-voice mixer, buses, 3D, streaming, offline render, device fallback.
- `docs/ai/systems.md`: `SystemSpec`, `Scheduler`, `EventQueue`, rates, `budgets.ron`, timing report.
- `docs/ai/fps.md`: read this first to write a game (`story_engine::fps`): data files, `Rules`, a whole small game;
  example `cargo run --release -p story-engine-pack --example crates`.
- `docs/ai/physics.md`: `Bodies`, joints, impacts, `StaticWorld`, `Scene` queries, `Character`, defined edge cases. Run `--example bodies_save` for checkpoints.
- `docs/ai/animation.md`: CPU skeletal animation, character actions, sockets and events. Run `--example animation`.
- `docs/ai/story.md`: story data format, dialogue, triggers, sequences, saves; example `--example passport`.
- `docs/ai/items.md`: item files, weapon states, bullets, melee, `Damage`, health; example `--example items`.
- `docs/ai/explosives.md`: explosive files, thrown and placed charges, blasts, shielding, chains; example `--example explosives`.
- `docs/ai/vehicles.md`: vehicle files, seat, cameras, gauges, waves, endless road, origin shift, own models; example `--example drive`.
- `docs/ai/npc.md`: NPC files, waypoint routes, states, story link, perception; example `--example npc`.
- `docs/ai/saves.md`: save slots, crash safety, player settings; example `--example saves`.
- `docs/ai/ui.md`: CPU text atlas, draw list, HUD, menus, PNG snapshots. Run `--example ui`.
- `docs/ai/particles.md`: CPU particles, effect files, GPU instance format. Run `--example particles`.
- `docs/ai/assets.md`: from a model to a running level (`cached`), glTF extras, budgets, package format; `story-engine pack`, `story-engine check` and its folder layout.
- `docs/ai/fracture.md`: offline cutting (`--example fracture` in story-engine-pack), runtime breaking, debris, saves (`--example break`).
- `docs/ai/baking.md`: offline static lighting, UV2, probes and switches. Run `--example baking` in story-engine-pack.

## Rules

1. Measure before optimizing. Run `story-engine bench` before and after a change and compare.
2. No heap allocation inside a frame. `allocs.per_frame_max` must stay 0.
3. No performance claim without a number from a command you ran. Do not weaken a measurement
   or threshold to make it pass; report the real figure.
4. Every `unsafe` block gets a one-line SAFETY comment. Comments say why, not what.
5. Smallest change that does the job. No new dependency without a strong reason.
6. Do not document a command here until it exists.
