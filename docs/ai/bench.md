# Bench baseline: did my change make it slower?

    story-engine bench --headless --frames 300 --scene night --save-baseline base.json   # before the change
    story-engine bench --headless --frames 300 --scene night --baseline base.json        # after it

Both run the bench 5 times. `--baseline` prints every compared value with baseline, measured, allowed and
verdict (`--json`: the same as JSON) and exits 1 with `E0010` naming all worse values at once. It refuses
(`E0009`) a baseline with another scene (including stress triangles, draws and night features), device,
resolution, internal resolution, build type, present mode, frame count or warm-up. Make the baseline with a
release build on the same machine; do not commit it.

## What can fail a check

| values | allowed |
|---|---|
| allocations, draw calls, shadow draw calls, triangles, shadow casters, rejected items, GPU memory used and reserved, late pipelines, validation messages | no growth at all |
| `gpu_ms.mean` | +30%, at least 0.3 ms |
| `cpu_thread_ms.mean` | +60%, at least 0.5 ms |
| `cpu_thread_ms.p99` | +60%, at least 1 ms |

Times are the lowest of the 5 runs. `cpu_thread_ms` is the CPU time of the main thread (Linux only; other
threads, such as the driver's, are not in it). Wall-clock times (`cpu_ms`, `cpu_work_ms`, `frame_ms`), maxima
and per-pass GPU times are reported by `story-engine bench` but never gate. A time gate only sees large changes:
for a small one, compare several runs by hand on an idle machine.

## Why (night scene, 300 frames, Iris Xe, 8 threads, 2026-12-30)

Every count, allocation and memory value was identical in 20 runs at load 7 to 22.

Spread (highest / lowest - 1) of one build over 10 runs. "best of 5" = spread between the minima of
consecutive groups of 5.

| value | load 7-12, single / best of 5 | load 17-22, single / best of 5 |
|---|---|---|
| `gpu_ms.mean` | 50% / 14% | 71% / 10% |
| `gpu_ms.p99` | 16% / 14% | 11% / 4% |
| `cpu_work_ms.mean` (wall) | 206% / 13% | 350% / 6% |
| `cpu_work_ms.p99` (wall) | 426% / 23% | 1443% / 90% |
| `frame_ms.p99` | 16% / 0% | 174% / 3% |

Third set, load 20-22, with thread time added:

| value | single / best of 5 |
|---|---|
| `cpu_thread_ms.mean` | 5% / 3% |
| `cpu_thread_ms.p99` | 8% / 2% |
| `cpu_work_ms.mean` (wall) | 74% / 32% |

Wall CPU time also shifts with load, not only spreads: the lowest mean was 1.4 ms at load 7-12 and 5.4 ms at
load 20, so a baseline made on a calmer machine would always fail. Thread time was 2.2 ms at load 20. The
idle value of thread time is **not measured**; 60% covers it being about 1.4 ms (the lowest wall time seen).

`gpu_ms.p99` is not in the gate. The integrated GPU changes its clock between 100 and 1300 MHz, and the slowest frames
are those at a low clock: at load 3 the same build gave a best-of-5 p99 of 1.46 ms and, minutes later, 4.27 ms.
Read it as "the worst case at a low clock", and compare `gpu_ms.mean` between builds.
