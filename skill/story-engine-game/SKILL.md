---
name: story-engine-game
description: Use when someone wants a game from a story with Story Engine, edits its low-poly first-person levels or assets, or reports low FPS, stutter or budget failures in a Story Engine game.
---

# Make a Story Engine game

Work in the downloaded repository. Read `AGENTS.md` and [the task index](../../docs/guide/README.md).
If the skill is installed elsewhere, open guide links from `docs/guide/` in that checkout.
For one specific edit, go to the guide page and skip the stages.

## Rules

- Resume first. If `plan/progress.md` exists, read it, rerun its last passing command, then continue at the
  first open row. If the command fails, reopen the step that made that file and write down why.
- After every step update `plan/progress.md`: files changed, command, result, next action.
- The `plan/` files are the memory. Write IDs (beat B1, chapter C1, region R1) once and keep them.
- Make original models and sounds. Use `sample/starter/` for scale and style.
- “Ask” below means stop and wait. Everywhere else, decide, record the assumption and go on.
- Start from `story-engine new game NAME DIR`. Keep its headless test passing as the story changes.

Read [the worked example](references/example-last-cup.md) once: it shows every plan file filled in.
Copy blank templates from [plans](references/plans.md).

## Stages

Each stage lists goal, input, actions, output, check, failure and whether to ask.

### 1. Get the story
- Goal: fixed facts written down. Input: the user's words.
- Do: copy the story verbatim. List what they fixed and what you assume.
- Output: `plan/brief.md`. Check: every sentence of the story appears in it.
- On failure: add the missing sentence. Ask only if there is no story, or two facts contradict and change
  the ending.

### 2. Split into beats
- Goal: a chain of player actions. Input: brief. Method: [planning](references/planning-method.md#split-the-story).
- Output: `plan/parts.md`. Check: each beat has an action, a visible result and a state change.
- On failure: add an action or drop the beat into a line of speech. Go on.

### 3. Map the game
- Goal: every path reaches an ending. Input: parts. Output: `plan/map.md`.
- Check: trace every branch from the start with all flags unset. No path stops without an ending or retry.
- On failure: add a clue, a second source for a key, or a return. Go on.

### 4. Make chapters
- Goal: groups with one goal. Output: `plan/chapters.md` (entry, regions, beats, checkpoint, exit).
- Check: every beat in exactly one chapter; each exit matches the next entry.
- On failure: move the beat. Go on.

### 5. Map each region
- Goal: a layout with numbers. Input: chapters. Method: [region layout](references/planning-method.md#lay-out-a-region).
- Output: `plan/regions/R1.md`, one per region. Check: the player can walk to every interaction; doorways
  are 1.2 m or wider; all coordinates are stated.
- On failure: enlarge or move. Show the user the map and the route. Ask if you changed their premise,
  otherwise go on.

### 6. List cast and assets
- Output: `plan/characters.md`, `plan/assets.md`. Check: every beat's people, things and sounds are listed.
- On failure: add them. Go on.

### 7. Set up the game
- [Install](../../docs/guide/install.md), then [generate the game](../../docs/guide/game-loop.md) and test it unchanged.
- Move the existing plan into that project and work there. Keep modelling sources in `art/`, runtime models in `assets/` and plans in `plan/`.
- Output: paths in `plan/progress.md`. Check: `story-engine check .` and `cargo test --release` pass.
- On failure: fix toolchain or driver from the install page. Go on.

### 8. Grey boxes first
- Goal: a small playable slice before art. Method: [modelling](references/modelling.md#region-models).
- Do: build one region from boxes, one interaction, one visible consequence, one checkpoint.
- Output: `assets/level.glb`, `data/story/`, updated `src/rules.rs` and `src/play.rs`. Check: `story-engine check assets data`, `preview` of the level,
  and a play script that reaches the consequence.
- On failure: read the error code (`story-engine explain CODE`). Show the user the preview picture and the
  transcript. Ask if they asked to review, otherwise go on.

### 9. Model characters
- Method: [modelling](references/modelling.md#characters). Output: `art/<name>.gltf`, `data/characters/<name>.ron`.
- Check: `check` 0 errors; four-view picture: feet on the floor, arms by the side, silhouette readable.
- On failure: fix proportions or names. Go on.

### 10. Model regions and other assets
- Method: [modelling](references/modelling.md#assets). Output: models, item files, sound and particle files.
- Check: `preview` each; sizes match `plan/assets.md`; triangles within budget.
- On failure: simplify or fix scale. Go on.

### 11. Animate
- Method: [motion and assembly](references/motion-and-assembly.md#animation). Output: clips and actions.
- Check: `preview --clip`; `lowest_point` near 0; loop seam near 0 for loops.
- On failure: change key values. Go on.

### 12. Assemble and wire the story
- Method: [motion and assembly](references/motion-and-assembly.md#assembly). Output: all data in `data/`.
- Check: export models to `assets/`, then `story-engine check assets data` returns 0 errors; one play script per ending passes.
- On failure: compare the name in the error across model, data and script. Go on.

### 13. Light and bake
- Method: [motion and assembly](references/motion-and-assembly.md#light). Output: `.pak` with baked light.
- Check: `pack --bake preview` succeeds. Inspect a headless screenshot of the packed level in the game.
- On failure: fix E0720 (zone or light). Go on.

### 14. Play test and performance
- Method: [verify and ship](references/verify-and-ship.md). Output: `plan/evidence/`.
- Check: every ending walked and recorded; `allocs.per_frame_max` 0; frame times reported with load.
- On failure: [diagnose](references/performance.md). Ask before cutting anything the author asked for.

### 15. Package
- Method: [verify and ship](references/verify-and-ship.md#package). Output: a release folder.
- Check: a copy outside the checkout starts and finishes.
- Ask before publishing or sending anything outside. Report play instructions, tested routes,
  measurements, credits and gaps.
