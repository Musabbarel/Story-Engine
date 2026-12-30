# Sound

The engine plays WAV and Ogg Vorbis files or generated samples through 32 voices and 5 volume buses, with 3D
position, loops and streaming. It has no reverb and no HRTF. The test game has no sound files: it generates
every cue from four numbers.

## Where it lives

| What | File |
|---|---|
| Cue names | `SOUNDS` in `game/src/content.rs` |
| Cue shapes | `SHAPES` in `game/src/sound.rs`, same order |
| When a cue plays | game code, for example `w.sound(DOOR, ..)` in `game/src/systems.rs` |
| Item and explosive sounds | `sounds:` in `game/data/items/`, `explosives/` |
| Surface hit sounds | `game/data/tables/materials.ron` |
| Reference | [API](../ai/audio.md#api), [3D](../ai/audio.md#3d) |

## Change how a cue sounds

A shape is `(seconds, decay per second, tone in Hz, noise share 0 to 1)`.

1. In `game/src/sound.rs` find the row by its comment, for example `// door`: `(0.40, 6.0, 140.0, 0.2)`.
2. Lower the tone: `(0.40, 6.0, 100.0, 0.2)`.
3. Build and open the door in the game.

| Number | Higher means |
|---|---|
| seconds | longer |
| decay | shorter ring; 0 is a loop |
| tone | higher pitch |
| noise share | more hiss, less tone |

## Add a new cue

1. Add the name to the end of `SOUNDS` in `content.rs` and raise the number in `[&str; 19]` to 20.
2. Add one row at the end of `SHAPES`. The order must match.
3. Use the name in an item file, or play it in code: `w.sound(19, position)` (the index in `SOUNDS`).
4. Run `cargo test -p story-engine-game`, then play it once. TODO(game-api)

Story `PlaySound` events are not played by the test game. Play story sounds in your own code. TODO(game-api)

## Play a sound file

Load it once, then play it where it happens.

~~~rust
let bell = audio.load(std::path::Path::new("game/assets/bell.wav"))?;
let options = PlayOptions { volume: 0.8, ..Default::default() }.at(position, 1.5, 40.0);
audio.play(&bell, options)?;
~~~

These lines are a fragment; the complete compiled program is `engine/examples/audio.rs`:

~~~sh
cargo run -p story-engine --example audio
~~~

It renders without a sound device and prints the peak of the left and right channel. For music and speech use
`stream_file` with an Ogg file. Use mono files for 3D: stereo is not panned.

## To change this, edit that

| Effect | Where | Range |
|---|---|---|
| Loudness of one sound | `PlayOptions.volume` | 0 to 16 |
| Pitch | `PlayOptions.pitch` (not on streams) | 0.05 to 8 |
| Loop | `PlayOptions.looping` | bool; keep the handle and `stop` it |
| Which sound survives when all voices are busy | `priority` | higher stays |
| Full volume within / silent beyond | `.at(position, min, max)` | metres, min below max |
| Muffled behind a wall | `set_occlusion` | 0 to 1, your own ray test |
| All sounds | `set_bus_volume(Bus::Master, v)` | 0 to 4 |

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| Silence, note printed at start | no sound device; a null output is used | check the device; the game still runs |
| E0902 | broken or cut file | export it again |
| E0903 | file over 64 MB decoded | stream it |
| E0907 | command queue full | call `audio.update()` every frame; start fewer sounds at once |
| E0908 | a value out of range | use the range above |
| Loop never ends | handle lost | keep it (`fps::keep_loop` does this) |

A screenshot proves nothing about sound. Listen once, or use the offline render.
