# Meet the frame budget

Measure a release build on the target machine, with the machine idle. The game must hold 60 FPS also in the
slowest 1% of frames.

## Budgets

| Per frame | Limit |
|---|---|
| Frame time | 16.67 ms |
| CPU / GPU | 4 ms / 5 ms |
| Physics, game and story code | 1 ms each |
| Visible triangles / draw calls | 100,000 / 500 |
| Heap allocations | 0 |

## Measure your game

1. Stop builds and other heavy programs. Note the load (`uptime`).
2. Run a representative replay with timings.

~~~sh
test-dunyasi --headless --frames 600 --input target/route.rec --bench
~~~

3. Read `cpu_work_ms` (mean, max), `gpu_ms`, `draw.draw_calls`, `draw.triangles`, `allocs.per_frame_max`.
4. Repeat for a quiet view, a crowded view and a transition, three times each.

## Measure the engine scenes

~~~sh
story-engine bench --headless --frames 600 --scene night
~~~

This measures a built-in scene, not your game.

## Compare before and after

~~~sh
story-engine bench --headless --frames 300 --scene night --save-baseline target/base.json
story-engine bench --headless --frames 300 --scene night --baseline target/base.json
~~~

Make the change between the two lines. The second fails with E0010 when a value got worse than allowed
([what can fail](../ai/bench.md#what-can-fail-a-check)). Do not commit the baseline: it belongs to one machine.
A pass does not prove the frame target.

## Lower the cost

| Over budget | Try first |
|---|---|
| Triangles | remove hidden faces, use coarse levels, smaller `kind` budget |
| Draw calls | merge static objects (`light_static`, one material), fewer breakables |
| GPU time | fewer dynamic lights and shorter `range`, bake light, less alpha test, lower `--render` size |
| CPU time | lower system rates, fewer awake bodies |
| Allocations | build lists at setup, reuse them |

The measured cost of each effect is in [docs/ai/costs.md](../ai/costs.md). Keep the before and after reports.

## What goes wrong

| Symptom | Cause | Fix |
|---|---|---|
| Numbers jump between runs | load or a low GPU clock | measure idle, take several runs |
| E0009 | baseline from another scene, size or machine | make a new one |
| Window and headless differ | present mode and monitor | measure the window on the target too |
| Debug build looks slow | dev build and validation layer | use `--release` |
