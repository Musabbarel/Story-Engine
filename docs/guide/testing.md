# Prove a route

Run [content checks](files.md) and [story scripts](story.md) first. Build the release game.
From the workspace root try an idle recording, then replay it.

~~~sh
test-dunyasi --headless --frames 60 --record target/idle.rec
test-dunyasi --headless --frames 60 --input target/idle.rec
test-dunyasi --headless --frames 60 --input target/idle.rec --screenshot target/end.png
~~~

Compare the first two reports with the same build and starting state. Check `player`,
`frames` and `allocs.per_frame_max`. Inspect the third frame capture separately.
Taking a screenshot can change reserved GPU memory and the report's screenshot path.
An idle recording proves loading and replay only.

For real play, start the game in a graphical session with `--record` and a fresh file path.
Walk the route, make a choice and exit. Replay with `--input` and the matching step count
at 60 steps per second. Capture the approach, result and ending. See
[recording rules](../ai/input.md#recording-and-replay) and [sample routes](../../game/tests/tour.rs).

Test every branch, a refusal, return after an interruption and restore halfway through.
Compare story and inventory with uninterrupted play in game tests. The sample JSON does not
contain every flag. Test sound, controls and readability in a real session before shipping.
Keep the build revision, settings, input and evidence together.
