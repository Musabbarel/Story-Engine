<!-- GENERATED, do not edit by hand: cargo run --release -p story-engine-cli --example costs -->
# Measured costs

- date: 2026-12-30 03:24
- device: Intel(R) Iris(R) Xe Graphics (TGL GT2)
- 1-minute load average: 13.84 at the start, 16.61 at the end (8 threads)
- every number is the lowest of 3 runs; nothing here fails a test when it goes stale

## GPU features

Night street (100k triangles, 500 draws, 1280x720 output), headless, 300 frames at 60 FPS, ms. Each feature alone on the bare scene, so costs do not add up exactly. At 60 FPS the GPU runs at a low clock; p99 is the cost there.

| feature | GPU mean | GPU p99 | p99 added | p99 share of 5 ms | CPU work mean | share of 4 ms |
|---|---|---|---|---|---|---|
| nothing, ambient light only | 1.18 | 2.29 |  | 46% | 1.92 | 48% |
| lightmap | 1.29 | 2.38 | +0.09 | 48% | 0.70 | 18% |
| probes | 0.96 | 2.31 | +0.02 | 46% | 0.92 | 23% |
| lights | 1.50 | 2.63 | +0.34 | 53% | 1.06 | 27% |
| shadow | 0.99 | 2.73 | +0.44 | 55% | 0.74 | 18% |
| blobs | 1.23 | 2.29 | +0.00 | 46% | 2.08 | 52% |
| moon | 1.60 | 2.30 | +0.01 | 46% | 2.20 | 55% |
| fog | 1.24 | 2.32 | +0.03 | 46% | 1.81 | 45% |
| sky | 1.50 | 2.31 | +0.02 | 46% | 2.42 | 61% |
| skytexture | 1.22 | 2.32 | +0.03 | 46% | 2.42 | 60% |
| alpha | 1.51 | 2.56 | +0.27 | 51% | 2.32 | 58% |
| emissive | 1.47 | 2.30 | +0.01 | 46% | 1.81 | 45% |
| normal | 1.39 | 2.46 | +0.17 | 49% | 2.30 | 58% |
| reflect | 1.22 | 2.36 | +0.07 | 47% | 1.96 | 49% |
| flow | 1.24 | 2.36 | +0.07 | 47% | 2.19 | 55% |
| wind | 1.48 | 2.35 | +0.06 | 47% | 2.42 | 61% |
| custom | 1.55 | 2.33 | +0.04 | 47% | 2.03 | 51% |
| retro | 1.48 | 2.39 | +0.10 | 48% | 1.67 | 42% |
| walk | 1.27 | 2.38 | +0.10 | 48% | 2.44 | 61% |
| held | 1.24 | 2.28 | -0.01 | 46% | 1.98 | 49% |
| lod | 0.80 | 1.75 | -0.53 | 35% | 2.14 | 53% |
| particles | 1.35 | 2.47 | +0.18 | 49% | 1.74 | 44% |
| bloom | 1.66 | 2.47 | +0.18 | 49% | 2.25 | 56% |
| table | 1.59 | 2.31 | +0.02 | 46% | 2.42 | 60% |
| ui | 1.33 | 2.38 | +0.09 | 48% | 2.37 | 59% |
| everything | 1.44 | 4.31 | +2.03 | 86% | 2.41 | 60% |

## CPU benches

Release examples in `engine/examples/`; run one for its full output. A share above 100% means the case does not fit the budget on this machine at this load.

| what | mean us | p99 us | budget | mean share |
|---|---|---|---|---|
| physics_bench: ray 100 m | 4.0 | 9.7 | physics 1 ms | 0.4% |
| physics_bench: ray 100 m, 128 moving boxes | 5.2 | 11.0 | physics 1 ms | 0.5% |
| physics_bench: sphere sweep 10 m | 5.0 | 16.2 | physics 1 ms | 0.5% |
| physics_bench: capsule sweep 10 m | 8.1 | 27.5 | physics 1 ms | 0.8% |
| physics_bench: capsule sweep 0.1 m | 1.8 | 3.2 | physics 1 ms | 0.2% |
| physics_bench: box sweep 10 m | 9.6 | 39.9 | physics 1 ms | 1.0% |
| physics_bench: hull sweep 10 m | 27.5 | 109.5 | physics 1 ms | 2.7% |
| physics_bench: capsule overlap | 3.3 | 9.3 | physics 1 ms | 0.3% |
| physics_bench: character step, 128 moving boxes | 15.0 | 52.8 | physics 1 ms | 1.5% |
| bodies_bench: 128 boxes, 16 stacks of 8 | 493.5 | 731.6 | physics 1 ms | 49.4% |
| bodies_bench: the same, left alone | 19.3 | 25.3 | physics 1 ms | 1.9% |
| bodies_bench: 128 boxes, pile | 853.8 | 1115.6 | physics 1 ms | 85.4% |
| bodies_bench: the same, left alone | 18.2 | 26.1 | physics 1 ms | 1.8% |
| bodies_bench: 128 mixed shapes, pile | 997.3 | 1420.5 | physics 1 ms | 99.7% |
| bodies_bench: the same, left alone | 383.5 | 815.8 | physics 1 ms | 38.4% |
| bodies_bench: spawn 32 pieces, recycle 32 | 527.2 | 2088.6 | physics 1 ms | 52.7% |
| items_bench: 256 live bullets, one step | 323.0 | 1894.0 | game + story 1 ms | 32.3% |
| npc_bench: 16 NPCs at 60 Hz, one step (CPU time) | 166.0 | 219.0 | game + story 1 ms | 16.6% |
| npc_bench: 16 NPCs at 10 Hz, one step (CPU time) | 14.0 | 22.0 | game + story 1 ms | 1.4% |
| story_bench: 500 triggers, 200 interactables, one step | 2.8 | 5.0 | game + story 1 ms | 0.3% |
| audio_bench: 32 voices, pitch 1.0 (no interpolation) (CPU time) | 36.1 | - | 10 ms buffer, audio thread | 0.4% |
| audio_bench: 32 voices, pitch 1.01 (interpolation) (CPU time) | 109.6 | - | 10 ms buffer, audio thread | 1.1% |
| audio_bench: 32 voices, pitch 1.01 + occlusion low-pass (CPU time) | 219.0 | - | 10 ms buffer, audio thread | 2.2% |
