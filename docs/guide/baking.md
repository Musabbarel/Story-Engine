# Bake a static level

Set `light_static=true` on fixed nodes. Group interacting geometry and lights in the same `zone`.
Exclude doors that open and movable props. Export custom properties.

~~~sh
story-engine pack sample/starter/level.glb --out target/day.pak --bake preview --json
story-engine pack sample/starter/level.glb --out target/final.pak --bake final --json
~~~

Check exit status and warnings before loading. An older file may survive a failed pack.
Load the new package in the game and compare the same views. Preview and final use different
sample and bounce counts. For the exact orchard daylight use [its custom settings](../../sample/starter/README.md#daylight-bake).

When changing settings with `cached` use a fresh package path. Its timestamp check
can skip the bake. If a zone atlas overflows, reduce density or split the zone and inspect seams.
See [authoring](../ai/baking.md#authoring) and [runtime](../ai/baking.md#runtime).
