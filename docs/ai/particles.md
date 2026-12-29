# CPU particles

Run `cargo run --release -p angine-engine --example particles` from the workspace root.
The example measures 4096 snow particles at 20 m/s, checks allocations and writes
three-frame CPU contact sheets to `target/shots/particles-*.png`. The preview uses
orthographic projection and procedural sprite masks. Vulkan drawing is separate.

## Integration

```rust
use angine_engine::particles::{Effect, Particles};
use glam::Vec3;

let smoke = Effect::load("engine/examples/particles/effects/cigarette.ron").unwrap();
let mut particles = Particles::default();
let id = particles.start(&smoke, Vec3::ZERO, 73).unwrap();
// Each fixed 60 Hz step, after updating sockets:
particles.follow(id, socket_position);
particles.step(&camera);              // or step(eye): sleep by distance only, no view cull
// Once per render frame:
let batches = particles.pack(&camera, plan.alpha);
// Upload batches.alpha then batches.additive before the next mutable call.
particles.stop(id);
```

`step` takes an eye position (`Vec3`) or a `&Camera`; only `pack` needs the camera. `start` takes
`&Effect`, borrowed for the system's life, or `Arc<Effect>` for an owner that cannot lend it.
`Effect::parse(name, source)` also accepts embedded RON. E1000 reports a file or
parse error with the nearest field or variant when available. E1001 lists all
invalid parameter groups in a parsed effect. Both return a vector of catalog errors.
No allocation after setup. A seed belongs to one emitter. Replay with the same
inputs, camera, step order and build. Each step advances exactly 1/60 second.

64 generational emitter handles. Start returns None at capacity. Follow and stop
return false for stale handles. Stop immediately removes all owned particles.
Ordinary bursts retire after the last particle dies. No active emitters means no
simulation. One shared dense pool holds 4096 particles. New requests use free
slots by descending priority, nearest first on ties. Existing particles keep their
slots. `live()` is the current count. `skipped()` counts denied births cumulatively.
Moving sources spread births along the previous-to-current socket segment.
Offscreen or distant sources drop their particles. A returning rate emitter
estimates steady-state count and motion from random ages, ignoring past curl.
An unseen one-shot is discarded. Weather follows the camera and fills immediately.

## Effect files

See `engine/examples/particles/effects/*.ron`. All fields optional. Vectors and
ranges use tuples. Metres, seconds, radians, Y up. Sample ranges are uniform.

| Field | Default | Meaning |
|---|---|---|
| emission | Burst(1) | Burst(count) or Rate(integer per second), positive |
| shape | Point | Sphere(radius), Box((x,y,z)) half extents, Cone(half angle), Weather((x,y,z)) half extents |
| direction | (0.,1.,0.) | World velocity axis, normalized at emission. Cone varies around it |
| life | (1.,1.) | Min/max seconds, rounded to steps, 1 step minimum, 3600 s maximum |
| speed | (0.,0.) | Nonnegative min/max m/s |
| gravity | 0. | Signed acceleration along Y |
| wind | (0.,0.,0.) | Constant world acceleration |
| drag | 0. | Velocity divided by 1 + drag / 60 each step |
| curl | 0. | Cross-axis wave acceleration amplitude |
| size | [(0.,0.1)] | Diameter in metres |
| colour | [(0.,(1.,1.,1.,1.))] | Linear straight RGBA in 0..1 |
| rotation, spin | (0.,0.) | Initial angle and angular speed ranges |
| layer, frames | 0, 1 | Consecutive texture layers over life, last <= 65535 |
| blend | Alpha | Alpha or Additive |
| fade | (40.,60.) | Linear opacity fade between camera distances |
| radius | 3. | Frustum test sphere radius at source, include travel and sprite size |
| floor | none | `floor: y` stops motion at world height (`Some(y)` also parses) |
| priority | 1 | 0..255, higher wins |

Size and colour take 1 to 4 strictly increasing (normalized age, value) keys.
Values interpolate linearly and hold outside the keyed interval. Weather requires
Burst and treats count as a persistent target. Particles wrap in all axes,
shifting previous positions too. Expired flakes or drops are replaced each step.
Example layers 0 through 3 mean soft puff, round point, rain streak and fragment.
Use flash and muzzle_smoke together, or dust and debris together, at one position.

## GPU contract

Two contiguous borrowed slices, at most one draw each with a shared texture array.
Alpha sorted back to front by interpolated view depth. Additive unsorted.
`Instance` is repr(C), stride 28 bytes.

| Byte | Format | Field |
|---|---|---|
| 0 | float3 | world position |
| 12 | float | diameter |
| 16 | float | rotation |
| 20 | RGBA8 UNORM | straight colour with fade applied |
| 24 | uint32 | texture layer |

Use camera-facing quads, depth test without depth writes. Skip empty slices.

Measured cost of a full pool (4096 snow particles, simulate and pack): 1.25 ms mean at load 19 on 8 logical
CPUs. The target is 0.3 ms and is **not met yet**.
