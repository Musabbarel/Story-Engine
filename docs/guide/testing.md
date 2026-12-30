# Prove a game works

Test in three layers: the data with `check`, the story with play scripts, and the game by replaying recorded
input without a window. A replay with the same input and build gives the same report. None of them proves
that sound is audible or that text is readable: look and listen once.

## Where it lives

| What | File |
|---|---|
| Play scripts | `play/*.ron` in the story folder |
| Recorded input | any file, for example `target/walk.rec` |
| Game tests | `game/tests/` (`tour.rs` records routes and pictures) |
| Reference | [recording](../ai/input.md#recording-and-replay), [play scripts](story.md#add-a-new-story) |

## Run the layers

For a [generated game](game-loop.md), run `story-engine check .` and `cargo test --release` from its root. The route in `src/play.rs` asserts the ending. Use `cargo run --release --` in place of `test-dunyasi` below.

1. Data.

~~~sh
story-engine check game/assets game/data
~~~

Expected last line: `0 errors, 0 warnings`.

2. Record and replay.

~~~sh
test-dunyasi --headless --frames 60 --record target/idle.rec
test-dunyasi --headless --frames 60 --input target/idle.rec --screenshot target/end.png
~~~

Both print a JSON report. Compare `player`, `frames` and `allocs.per_frame_max` (must be 0). Open the picture.

3. Real play. In a window run `test-dunyasi --record target/route.rec`, walk the route and quit. Replay it with
   `--input` and `--frames` equal to the number of steps (60 per second).

## Add a test for a new event

1. Add a play script that does the action and check the story folder.
2. To see the story line by line use the [transcript program](story.md#add-a-new-story).
3. For engine-level checks, record a route and compare the report.

## What to test before shipping

- every branch and every refusal,
- leaving and returning after an interruption,
- saving halfway and loading, compared with playing straight through,
- controls with keyboard and pad,
- the longest subtitle at two window sizes.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| Reports differ between runs | different build or settings | keep build, settings and input together |
| E0208 | bindings changed since the recording | record again |
| `player` does not move | the recording is idle | record a real route |
| Report differs after a screenshot | screenshot changes reserved GPU memory and its own path | compare the other fields |
| E1300 | level never became ready | see [errors](errors.md) |
