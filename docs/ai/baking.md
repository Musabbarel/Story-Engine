# Static lighting (story-engine-pack)

Run the procedural street from the repository root.

    cargo run --release -p story-engine-pack --example baking

The example builds a 46 m street, runs preview and final, prints bake time, load
average, package size and in-memory load time, then writes a 427×240 CPU view to
`target/shots/f4a-street.png`. It reads the packed UV2, materials, sky and lightmap
back from the package. The view also applies distance fog and tone mapping.

## Build

```rust
use story_engine_pack::{Package, bake::{self, Settings}};
let old = Package::load(output).ok();
let (package, report) = bake::build(input, Settings::preview(), old.as_ref());
if let Some(p) = package {
    p.save(output)?;
} else {
    eprintln!("{report}");
}
```

Use `Settings::final_quality()` for 16 paths per texel and up to three diffuse
bounces. Preview uses two paths and one bounce. Both default to 2 texels/m
and 3 m probe spacing. Fields are public. Bounds are 1–128 threads, 1–4096
samples, 0–16 bounces, 0.01–256 texels/m, 0.05–1000 m spacing. Sky is a
nonnegative linear RGB irradiance multiplier. The default is blue.
For generated scenes use `bake::bake(model, settings, cache, report)` with a
well-formed `source::Model`. For files use `build` so glTF gets validated.
The ordinary pack path still skips baking.

Progress goes to stderr. A previous package acts as the cache. Each zone key
covers the algorithm revision, chart boundaries, world geometry, UVs, density,
material factors, referenced image bytes, lights, switches and settings except
worker count. A hit copies the lighting payload after rebuilding the UV layout.
The key is a build cache hint, with no stability guarantee across Rust versions.
The same binary on the same CPU uses fixed texel seeds and path order.

## Authoring

- Use node extras `light_static: true` and `zone: "street"` (both inherited).
  Animated hierarchies, skinned meshes, triggers and breakables stay out of
  the bake. Include all interacting geometry and lights in the same zone.
- Set `texels_per_metre` on an individual object to change density. Each
  static instance gets its own UV2 before the existing material merge.
  Charts pair consecutive coplanar neighbours sharing a reversed edge.
  Remaining triangles use a local tangent plane. Continuous, unfolded UV2
  can supply the local projection. All charts are rescaled and repacked
  with two texels of dilation. One square power-of-two atlas per zone,
  maximum 4096². Split larger zones or lower density.
- KHR_lights_punctual uses node transforms and local -Z for directional
  and spot lights. Set node `light_size` for a soft penumbra (radius in metres,
  tangent of angular radius for directional lights). Zero gives hard shadows.
  Point irradiance follows inverse square with smooth finite-range cutoff.
  The baked multiplier includes the Lambertian 1/π.
- Static emissive faces emit from their winding side. Base colour and
  emissive textures repeat, nearest filtered. Alpha masks use the material
  cutoff and base alpha. The first segment integrates each
  emitting triangle at one or three fixed area samples. It also integrates
  punctual light reflected by the emitting surface when bounces are enabled.
  Visibility rays are stratified by projected contribution. A cosine ray
  hitting that front face skips the lamp term already integrated by the
  previous vertex. Only later segments collect emission on cosine hits.
  This avoids double counting the lamp housing and its own emission. Sky visibility gives
  ambient occlusion without darkening unoccluded direct light. A local
  colour threshold rejects dissimilar neighbours during filtering.
- Give a punctual node or emissive node/material a `light_layer` string.
  Up to two names per zone. Unmarked light stays on. Material emission
  visible on the lamp itself must also be switched by the game.
- Invalid settings, degenerate faces and zone overflows give E0720. The
  usual asset, fracture, CRC and package limits still apply.

## Runtime

`Renderer::load_level` does all of this without waiting (`Level::light`, `docs/ai/render.md`). By hand:

`p.lighting[i]` is a ZoneRec. Resolve zone and switch name indices with
`p.name`. NONE marks an unused switch. Match static instances by zone.
`bake::lighting(&p, i, 0)` borrows the fixed layer. Layers 1 and 2 borrow
each switch contribution. Each view supplies a LightmapDesc (page 0),
ProbeGrid, sky and cube. For one switch, upload `bake::layer_pair(&p, i, 0)` directly and set
`lightmap_intensity` to `[1.0, brightness]`. For both switches plus fixed light use
`bake::combine(&p, i, [true, false])` at load or when switches change.
Upload its `map()` and sample its `grid()`. Composition allocates, so keep
it outside the frame loop. For instant switches precompute the required
states. The static cube captures the zone centre with all lights on.

Rebake packages made with the previous 256×128 sky before loading.
Version 3 adds two CRC-protected sections after fracture data. Lighting
records have a word offset into light_data, side, probe origin, scalar
spacing, XYZ counts, names and a two-word cache key. Each payload starts
with a 512×256 lat-long sky, then a 16² cube in +X -X +Y -Y +Z -Z order.
All layers of side² RGB9E5 colours come first, then all layers of RGBA8 direction
and strength, then all probe layers with six RGB9E5 words per probe, X fastest. Probe
count is limited to 65536. A visibility test clamps both endpoints of
blocked grid edges to the darker value before interpolation. This can
darken the lit side close to a thin wall. Reduce spacing in small rooms.

The bake models diffuse transport. The sky texture includes a gradient,
stars, moon and a halo. Sky illumination uses the constant RGB setting.
Use a directional light for a moon shadow. Expect noise near small emitters
and on indirect light at low sample counts.
