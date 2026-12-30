# CPU animation

Module: `story_engine::anim`.

Run the compiled example in `engine/examples/animation.rs` with

    cargo run --release -p story-engine --example animation

It builds three clips and measures 12 players with 48 bones each, a moving crossfade,
a 24-bone layer, marker delivery, render interpolation, palette output and a hand socket.
It checks allocations with `core::measure`. The first 120 steps warm up the benchmark.

## Look at a clip

    story-engine preview FILE.glb --clip walk --out walk.png [--frames N] [--node NAME] [--size WxH] [--json]

Writes one PNG with N pictures (default 8, at most 64) spread over the clip, first and last pose included, the time below
each. One camera for all of them, from the front right, that sees the whole motion. Played by `Player`, drawn by the engine's
renderer. More about the command: `docs/ai/assets.md`. `clip` in the JSON is measured at 60 samples per second:

| Field | Meaning |
|---|---|
| `motion_min`, `motion_max`, `lowest_point` | bounds of the whole motion; a character with `lowest_point` below 0 sinks into the floor (at most about 100 samples) |
| `skins[].loop_seam` | largest distance and turn of a bone between first and last pose. Near 0 in a clip that loops; no fault in a one-shot |
| `skins[].bad_bones` | bones that are not finite, scaled to nothing or pulled into their parent, since when and in how many samples |
| `skins[].feet` | from `foot_l` and `foot_r`, else null. A foot stands while it is within 5 mm of its lowest point. `ground_speed_m_s` is the median speed of standing feet: move the character that fast, the other way. `largest_slide_mm` is how far a foot leaves that motion. Only for walking and standing clips |
| `not_played` | animated nodes that are no bones of the shown mesh: the engine does not play them |

A mesh squashed at a joint that turns too far is not a bad bone. Only the picture shows it.

## Load once

1. Build one `Skeleton::new(bones, sockets)` for the shared humanoid rig. Use metres,
   parent-relative TRS and model-space inverse bind matrices. Roots have no parent.
   Each parent index must be smaller than its child's index. This also excludes cycles.
   Each socket has a unique name, bone index and bone-local matrix.
   Fields: `Bone { name, parent, rest: Transform, inverse_bind: Mat4 }`,
   `Transform { translation, rotation, scale }`, `Socket { name, bone, offset: Mat4 }`.
2. Call `Clip::new(&rig, duration_seconds, &tracks)`. Supply one `Tracks` per bone,
   in rig order. Each channel contains strictly increasing (seconds, value) pairs.
   Missing channels use the rest value. Endpoints hold. Translation and scale use
   linear interpolation. Rotations use normalized shortest-path linear interpolation.
3. Call `Character::load("game/data/characters/guard.ron", &clips, &events)` or
   `Character::parse(label, text, &clips, &events)`. Pass unique clip names paired with
   references, e.g. `[("stride", &walk), ("reach", &reach)]`. Pass event names
   in stable ID order, e.g. `["foot", "hit_start"]`. Use one skeleton per character.
   Both return `Err(Vec<EngineError>)`, so `?` into a `Box<dyn Error>` does not compile.
4. Resolve `character.action("walk")`, `rig.socket("hand_r")` and `rig.bone("head")`
   once. Nothing borrows: `Skeleton`, `Clip`, `Action` and `Player` share their
   data by reference count, so a game may own them all in one struct or drop what it no longer names.

```ron
(actions: [
    (name: "walk", clip: "stride", fade: 0.15, speed: 1.0, loop: true,
        events: [(time: 0.25, event: "foot")]),
    (name: "hit", clip: "reach", events: [(time: 0.18, event: "hit_start")]),
])
```

Defaults are zero fade, speed 1, one-shot and no events. Fade uses seconds of simulation
time. Negative speed starts a one-shot at the end. Looping starts at zero.
An unreadable file or RON syntax/schema error stops parsing. After parsing, all semantic
errors return together. Unknown clip and event names include the closest registered name.

## Simulation and drawing

Create `Player::new(character_id, action)`, a `Palette::default()` per player and a
caller-owned `EventQueue<AnimEvent>`. Call `player.step(rate, &mut queue)` once per
60 Hz tick. Drain the queue after producers run. Call `player.render(alpha, &mut palette)`
with the fixed-step clock's alpha in [0, 1]. Drawing never advances playback.

- `Update::Full` interpolates the previous and current poses.
- `Update::Hold10` samples every sixth tick and holds the latest pose.
- `Update::Interpolate10` blends the last two 10 Hz poses over six ticks.
  This adds one 100 ms sampling interval of visual lag. All modes advance events every tick.
- `play(action)` restarts the incoming action on the same rig. Its fade controls
  the transition. Interrupting a fade freezes the current blend as the new source.
- `layer(Some(action), mask, weight)` starts a separate track. Bit i selects bone i.
  Include descendants explicitly. Weight ranges from 0 to 1, NaN counts as 0. Pass None to clear.
- `set_speed(speed)` changes base playback. Zero pauses. `seek(seconds)` moves
  the base playhead silently, ends a fade and resets interpolation history.
- Set `look` to a `LookAt` with neck and descendant head indices, a character-space
  direction towards the target, nonnegative yaw/pitch limits in radians and positive
  exponential response in inverse seconds. Head forward is -Z, up is +Y.
  A zero direction eases back to neutral. None removes the correction.
- `palette.rows()` contains three [f32; 4] rows per bone in rig order.
  Dot each row with [x,y,z,1] in bind space. Blend by vertex weights, then apply
  the character world transform. `palette.socket_world(world, socket)` uses the
  same interpolated globals before inverse bind and applies the socket offset.

## Saves

`player.save()` gives a serde `PlayerSave` (actions by name, times, the pose buffers);
`player.restore(&character, &save)` continues bit for bit. The character must be on the player's
skeleton. A damaged save is E1302 and changes nothing. Allocates: not for use inside a frame.

## Event rules

Base markers belong to the incoming action from the first tick. The outgoing
action is silent. A positive-weight layer emits after the base. Each event carries
the character ID and the event name's zero-based index. Provision the queue for
all crossings, including multiple loops. Monitor `queue.stats().dropped()`.

Forward crossings include arrival and exclude departure. Reverse crossings do the same
in reverse order. Starting on a marker does not trigger it. Loop end aliases zero.
A marker may occur at several times. Repeating the same ID at the same time is invalid.
The clock uses 60 million ticks per second. Each step advances by speed times one
million, rounded to the nearest tick. Cost grows with the number of crossed loops.

## Lengths and marker times

`character.actions()`, `action.name()`, `action.seconds()` (one pass at the action's speed) and
`action.markers()` (seconds, event id). `character.clip_info("swing", &events)` fills combat's `ClipInfo`
from them, so item files need no hand-copied lengths.

## Compression and diagnostics

`clip.compression()` reports key payload bytes, excluding runtime containers and
allocator overhead. Source counts f32 times and unpadded values per channel. Packed
data shares identical time arrays, removes rest channels, stores constants once and
retains every varying value. No lossy reduction. The loader measures maximum model-space joint error against source tracks at all key times, endpoints and interval midpoints. Tests compare against source motion
with a 0.001 mm floating-point tolerance.

| Code | Check |
|---|---|
| E0650 | 1 to 48 bones |
| E0651 | parent index and order |
| E0652 | bone/socket names, transforms and socket indices |
| E0653 | duration, channel count, times, values and unit quaternions |
| E0654 | file access or RON schema |
| E0655 | action names, fade, speed, markers and shared rig |
| E0656 | clip or event spelling |
