# Play test, performance and packaging

## Play test

1. Data: `story-engine check assets data` and every play script.
2. Game: build release. Run headless with a recording, twice, and compare the reports
   ([testing](../../../docs/guide/testing.md)). Use the [generated test](../../../docs/guide/game-loop.md) for the route.
3. Walk every ending by hand in a window with `--record`. Test a refusal, leaving and returning, saving and
   loading halfway.
4. Take screenshots of each region and keep them in `plan/evidence/`. Show them to the user.

## Performance

1. Use `--release`. Write down load average and hardware with every number.
2. Run `cargo run --release -- --headless --frames 600 --bench`. Read frame, CPU and
   GPU mean and p99 and `allocs.per_frame_max`.
3. Target: 60 FPS means 16.7 ms. Allocations per frame must stay 0.
4. Over budget: follow [diagnosis](performance.md). Never weaken a measurement to make it pass.

## Package

1. Collect: the game binary, its data folder, its model files, instructions, controls, credits and the
   licence files ([licence](../../../docs/guide/license.md)). Layout: [shipping](../../../docs/guide/shipping.md).
2. Copy the folder outside the checkout, start it offline, finish the game, restart and load.
3. Windows builds are not proven. Say so if you ship for Windows untested.
4. Ask the user before publishing or uploading anything.
