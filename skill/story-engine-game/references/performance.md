# Diagnose a missed budget

Record target, load, input and settings. Measure three comparable runs.
Read [engine measurements](../../../docs/guide/performance.md) for commands and limits.
Change one cause. Repeat the same run. Revert ineffective edits you made. Stop inside budget.

| Symptom | Isolate | Try | Avoid |
|---|---|---|---|
| Slow wet street | Lower internal resolution and compare GPU p99 | Reduce overlapping rain and reflection coverage, bake static light | Removing geometry when only pixel cost moves |
| Little change at lower resolution | Count visible draws and triangles separately | Instance copies, merge fixed surfaces by material, simplify distant silhouettes | Merging independently moving objects |
| First effect stalls | Compare first and second appearance | Prepare resources at load | Hiding first use in the average |
| 200 shots stall | Count active projectiles, allocations and steps | Reserve slots, trace fast bullets, return expired slots | A body for each fast bullet when a segment suffices |
| Glass break stalls | Time first break and peak debris | Cut offline, cap active pieces and let groups sleep | Cutting meshes during play |
| Crossing a boundary stalls | Time read, decode, upload and first draw separately | Stage work before crossing, retire old resources after GPU use | Reusing storage still in flight |
| Memory grows per visit | Repeat a round trip and count live handles | Release region owners, reset scratch storage at safe boundaries | Parking unused objects far away |

Reserve pools at load. Define reject, drop or replace behavior at capacity.
Reset all fields on reuse. Test stale handles and one request over capacity.
Compare deterministic state with the same seed across quiet, crowded and mixed scenes.
Keep a reference result before changing a hot loop. Check p99 and outliers alongside means.
For a requested visual technique, name the visible goal. Try a baked or texture version first
when it can reproduce that goal. Show the comparison and disclose substitutions.
