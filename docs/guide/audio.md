# Give a door a sound

The test world synthesizes its cues. Find `door` in `SOUNDS` in `game/src/content.rs`.
Its matching row in [sound.rs](../../game/src/sound.rs) is `(0.40, 6.0, 140.0, 0.2)`.
Change 140 to 100 for a lower tone. Preserve array order when adding cues.
Rebuild. Trigger the cue once on the door transition at the hinge position.

Update the listener from the camera. Keep a handle for a loop so it can stop on exit.
Call `Audio::update` once per frame. For recorded cues check file rights and
[loading formats](../ai/audio.md#loading-resampling-streaming).
Use [the audio example](../../engine/examples/audio.rs) and
[offline render](../ai/audio.md#offline-render-testing-without-ears) to compare left and right
with the source on either side. Inspect dropped commands and underruns.
A headless screenshot cannot confirm audible output.
