# Change an impact burst

In [spark.ron](../../game/data/effects/spark.ron) change `Burst(10)` to `Burst(5)`.
Leave lifetime and blend fixed to isolate density.

~~~sh
story-engine check game/data/effects
~~~

Load the effect once. Start it on impact with a recorded seed and position.
For a moving source follow its socket each step. Pack batches for the camera and draw
alpha before additive. Let a burst expire naturally. Stopping it removes its particles.

Replay twice with the same camera. Compare frames and `skipped()` before and after a crowded hit.
If births are dropped, shorten lifetimes or reduce simultaneous bursts. Handle a missing emitter handle.
See [integration](../ai/particles.md#integration) and [effect fields](../ai/particles.md#effect-files).
