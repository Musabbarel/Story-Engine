# Time a game explosion

Follow [the grenade item](../../game/data/items/grenade.ron) to
[its effect definition](../../game/data/explosives/grenade.ron). In a test copy
change `Fuse(2.5)` to `Fuse(3.0)`. The sample starts the fuse on release.
Check the data with [the game files](files.md). Hold for longer than three seconds,
then release. Compare the release and blast steps at 60 Hz.

Process simulation results once. Read `blasts()` to start sound, flash, shake and particles.
Test a target behind a thin wall, another in view and two nearby barrels.
Save during the countdown. After restore expect the same remaining time and one effect.
See [step order](../ai/explosives.md#one-step) and [chains](../ai/explosives.md#chains).
