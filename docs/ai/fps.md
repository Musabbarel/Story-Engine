# First-person games: `story_engine::fps`

What `test-dunyasi` has that any first-person game needs in the same form. Plain structs and functions,
called in order from the game's step; one trait, `FirstPerson`, for the runner. Example:
`cargo run -p story-engine --example fps`. The test world (`game/src`) is the full use.

| Module | What |
|---|---|
| `walk` | `Walker` (character + look): `look`, `walk` (true on a footstep), `eye`, `view`. `Pad` reads a `StepInput` by name. |
| `camera` | `Booms` (fixed count of blasts: flashes, shake), `eye(&walker, alpha, Some((&booms, step)))` between two steps, with landing dip and shake (`None`: without), `camera`. |
| `hands` | `slot_key`, `wheel`, `next_owned`, `switch`, `markers`, `enter` (clip and sound of a weapon state), `Throw::step` with `Toss`, `carry`, `reach` (dropping), `matrix`, `socket`. |
| `level` | From a level package: `statics`, `prop`, `door` + `drive_door`, `breakables`, `rig`, `spawn`, `spawn_pose` (feet and yaw for a `Walker`), `spawns` (all of them, for `NpcSet::load_dir`), `node_pose` (pose and scale). The package comes from `story_engine_pack::cached` (`assets.md`). |
| `people` | `people`, `remember` (before `Npcs::step`), `animate`, `poses`. |
| `sound` | `SoundBank::synth`, `Cues` (64 places: `push`, `drain`, `clear`), `listen`, `keep_loop`. |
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

## What the game must do itself

- Point the player: `let (feet, yaw) = level::spawn_pose(&package, "player")?;`, `Walker::new(feet, ..)`, then
  `walker.yaw = yaw`. The -Z of the spawn node is forward.
- Drain `Npcs::events` every step; `people::animate` leaves them alone. Undrained, the oldest are lost after 64.
- Act on the story: after `Story::step` give each event to `Npcs::handle`, which covers moves, animations, dialogue
  and subtitles for NPCs. Voice, sound, camera, fade, inspect, `Game` and `Error` reach nobody else. Read
  `control_locked()` before `walker.walk`, and print `warnings()`.
- Call `Audio::update` at the end of `FirstPerson::sounds`.
- Settings: the runner applies only those named in `saves.md`.
- Draw in `present` while loading too: levels arrive only while frames are drawn. A headless run gives up with E1300
  when `ready` is still false after 30 s.

## Limits

No saves: the game picks what to keep. `Toss` is serializable. `Walker` is not: keep `walker.player.save()` and its
other public fields.
No project generator yet (`story-engine new game` is not built).
