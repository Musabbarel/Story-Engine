# AGENTS.md

Angine: a from-scratch Rust + Vulkan 1.3 engine for short, story-driven, low-poly first-person games.
Its main users are AI agents, so every command prints plain text (or JSON) you can read.
Status: phase F0 only. An empty window, measurement, and two commands exist. Nothing else is built yet.

## Setup and build

Rust is installed per user via rustup (stable, minimal + clippy + rustfmt). If `cargo` is not on PATH:

    export PATH="$HOME/.cargo/bin:$PATH"

    cargo build --release      # binary: target/release/angine
    cargo test
    cargo clippy --all-targets -- -D warnings
    cargo fmt --check

Needs a graphical session and a Vulkan 1.3 GPU driver. `bench` opens a real window.

## Commands that exist now

    angine bench --frames N [--warmup W] [--json]
    angine explain <code> [--json]
    angine help

- `bench` opens an empty window, skips W warm-up frames (default 60), measures N frames (N >= 1), prints
  frame mean/p99/max ms, FPS, CPU ms, GPU ms, allocations per frame, device, resolution, present mode,
  monitor refresh (null when the window system does not say). `--json` prints one JSON object.
- `explain` prints cause and fix for an error code (E0001 ... E0104).
- Any failure prints the error format below on stderr and exits with code 1. Success exits 0.

No other commands exist. `check`, `run`, `new` and the like are planned, not built.

## Repo map

    engine/src/core/error.rs    error catalog, fixed error format
    engine/src/core/measure.rs  scope timer, percentiles, counting allocator
    engine/src/core/pacing.rs   60 FPS limiter (works on monitors faster than 60 Hz)
    engine/src/render/mod.rs    Vulkan 1.3: instance, device, swapchain, 2 frames in flight, clear only
    engine/src/app.rs           winit loop and the bench run
    cli/src/main.rs             `angine` binary, argument parsing
    pack/ game/ bench/          empty stubs, no F0 work
    yapılacaklar.md, şema.md    plan and its line map (owned by the overseer; do not edit)

## Error format

    E0142 texture_too_large  assets/car.png
      ölçülen: 2048x2048   sınır: 256x256
      düzelt: ...
      bilgi: angine explain E0142

The four labels (`ölçülen`, `sınır`, `düzelt`, `bilgi`) are fixed, Turkish on purpose. Run
`angine explain <code>` for the cause. Add new errors to the catalog in `engine/src/core/error.rs`
with a unique code; never print an ad-hoc error.

## Measurement notes

- Frame time is the interval between frame starts. CPU ms covers the whole frame section
  (fence wait, acquire, record, submit, present). GPU ms comes from timestamp queries read from the
  finished frame in flight, scaled by timestampPeriod and masked by timestampValidBits.
- The allocation counter counts Rust heap allocations on the main thread, from after winit event
  dispatch until present returns. It does not see allocations made by C code (driver, layers).
- Only binaries that measure install `CountingAlloc` as `#[global_allocator]` (currently `angine`).
- Dev builds enable VK_LAYER_KHRONOS_validation when installed and print a note when it is not
  (Arch/CachyOS package: vulkan-validation-layers). The report shows `validation` and `build`.
  Take performance numbers from `--release` only.

## Rules

1. Measure before optimizing. Run `angine bench` before and after a change and compare.
2. No heap allocation inside a frame. `allocs.per_frame_max` must stay 0.
3. No performance claim without a number from a command you ran. Do not weaken a measurement
   or threshold to make it pass; report the real figure.
4. Every `unsafe` block gets a one-line SAFETY comment. Comments say why, not what.
5. Smallest change that does the job. No dependency beyond what the plan allows.
6. Do not document a command here until it exists.
