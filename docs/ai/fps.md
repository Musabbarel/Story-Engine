# First-person games: `story_engine::fps`

What `test-dunyasi` has that any first-person game needs in the same form. Plain structs and functions,
called in order from the game's step; one trait, `FirstPerson`, for the runner. Example:
`cargo run -p story-engine --example fps`. The test world (`game/src`) is the full use.

| Module | What |
|---|---|
| `walk` | `Walker` (character + look): `look`, `walk` (true on a footstep), `eye`, `eye_between`, `view`. `Pad` reads a `StepInput` by name. |
| `camera` | `Booms` (fixed count of blasts: flashes, shake), `eye` with landing dip and shake, `camera`. |
| `hands` | `slot_key`, `wheel`, `next_owned`, `switch`, `markers`, `enter` (clip and sound of a weapon state), `Throw::step` with `Toss`, `carry`, `reach` (dropping), `matrix`, `socket`. |
| `level` | From a level package: `statics`, `prop`, `door` + `drive_door`, `breakables`, `rig`, `spawn`, `node_pose`. |
| `people` | `people`, `remember` (before `Npcs::step`), `animate`, `poses`. |
| `sound` | `SoundBank::synth`, `Cues` (64 per step), `listen`, `keep_loop`. |
| `draw` | `daylight`, `LevelView`: fixed level, moving nodes and pieces, people, hands and held item. |
| `hud` | `line`, `dialogue`, `timings`, `keys`, `counter`, `notice`. |
| `run` | `run(About, load)`: window, pause and settings menu, frame limit, player settings, `--record`, `--headless --input FILE --screenshot PNG --bench` and its JSON report. `run_with` takes the arguments, for a game with flags of its own (`cargo run -p story-engine-pack --example lake_walk`). `About::render` is the `RenderConfig`: picture size, smooth edges, mirrors (`render.md`). |

## Names the engine reads

- Actions: `run`, `jump`, `crouch` (`walk`); `next_item`, `previous_item` (`wheel`); `pause`, `reset`,
  `load` (`run`). Axes: `move_x`, `move_y`, `look_x`, `look_y`, `stick_x`, `stick_y`.
- Story lines: `keys.title`; `menu.title`, `continue`, `reset`, `volume`, `sensitivity`, `invert`,
  `dither`, `fullscreen`, `quit`, `frame_limit`, `crouch_toggle`, `camera_dip`, `loading` (all `menu.*`).
- Hands model: socket `hand_r`, action `idle`. Level: the collider node `barrier` gets the layers given to
  `statics`. People: action `idle`; `death`, bones `neck` and `head` if present.

## A step, in order

`walker.look` → `hands::carry`, `drive_door` → `bodies.step` → `walker.walk` → `people::remember`, NPCs →
weapons (`markers`, `switch`, `enter`, `Throw::step`) → damage, blasts (`booms.add`) → story → particles →
`people::animate`.

## Limits

No saves: `Walker`'s fields and `Toss` are public and serializable state, the game picks what to keep.
No project generator yet (`story-engine new game` is not built).
