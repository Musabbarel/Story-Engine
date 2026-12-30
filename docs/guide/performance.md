# Measure the right executable

Use a release build on the target device. Record machine load, device, build,
output and internal resolution, scene, input and warm-up. Avoid concurrent builds.
Use the idle recording from [testing](testing.md) for a smoke test.

~~~sh
test-dunyasi --headless --frames 60 --input target/idle.rec --bench
story-engine bench --headless --frames 60 --scene night --json
~~~

The first command measures the game. The second measures a built-in renderer scene.
Replace idle input with a longer representative route before drawing conclusions.
Run a quiet view, a crowded view and a transition at least three times each.
Compare mean, p99 and maximum. Keep loading time separate. Repeat with a window on target hardware.

Use the [repository targets](../../README.md#optimization-is-the-main-goal) as starting limits.
Aim for 16.67 ms per frame including p99, CPU 4 ms, GPU 5 ms, physics 1 ms,
game and story 1 ms, 100,000 visible triangles, 500 draws and zero frame allocations.
Check `cpu_work_ms` separately from paced frame intervals. Use system timings for game logic.
Require `allocs.per_frame_max` of zero. This counter covers main-thread Rust heap activity
in its measured section. Driver allocations fall outside it.

Use [baseline gates](../ai/bench.md#what-can-fail-a-check) for comparable built-in runs.
A gate pass alone cannot prove the frame target. For missed targets use
[diagnosis](../../skill/story-engine-game/references/performance.md). Keep before and after reports.
