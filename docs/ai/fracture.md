# Offline fracture

Set node extras in Blender and export custom properties. Both `story_engine_pack::check` and
`story_engine_pack::pack` perform the cuts. Only `breakable=true` opts in. The intact
mesh stays in the instance list. Pieces have mesh records but no instances.

```json
{"breakable":true,"break_material":"wood","break_grain":"y","break_anchor":true,
 "break_threshold":3.5,"break_event":"crate_broken","break_pieces":12}
```

| break_material | Default count | Density kg/m³ | Sites |
|---|---:|---:|---|
| glass | 24 | 2500 | jittered spokes on concentric rings, centre of the two widest axes |
| wood | 12 | 650 | anisotropic distance along the longest axis or break_grain (x, y, z) |
| concrete or omitted | 24 | 2400 | best-candidate sampling |
| brick | 24 | 1800 | best-candidate sampling |
| ceramic | 16 | 2300 | best-candidate sampling biased towards centre |

Use 2–32 pieces. The object name seeds site placement. A ray samples filled intervals
inside the solid. Glass places sites halfway through a plate. Missing sites on irregular
plates use interior samples. The impact centre is fixed at pack time.
Threshold (default zero) and event are metadata for game code.

Use a rigid, closed, consistently outward-wound triangle mesh. Give glass real thickness.
Exact coincident positions weld for topology only. Each primitive keeps its own normals
and both UV sets. Cut faces use planar UVs in metres and a separate material with a
preset linear colour. The report lists object, piece count, total piece triangles,
welded vertex count and largest relative hull volume error in Stats.fractures.
Stats.fracture_time measures only the fracture stage.

- E0800 reports invalid geometry, unknown named anchor or numerical failure.
  Open-edge diagnostics include the count and first pair of endpoints in metres.
  Bisectors clip convex polygons in f64. Directed edge loops close each cap.
  If the contours or f32 triangles fail closure or summed volume differs by more
  than 0.01%, the packer tries up to three further deterministic seeds.
- E0801 rejects more than 16384 triangles across one object's pieces.
  The source object still has its usual kind budget.

## Package version 2

Repack version 1 assets. Each BreakRec references consecutive Package.pieces records
starting at first_piece. Its inside field indexes materials. Each PieceRec references
consecutive meshes (first_mesh, mesh_count) and hull support points in Package.hulls
(first_hull, hull_count). Slice both ranges by count. All offsets are element indices.
The loader checks finite values, ranges, graph symmetry and physical invariants.

Coordinates are metres relative to the node origin. Scale and shear are baked in.
For placement use world translation and an orthonormal basis from the node's world
matrix columns (X normalized, Z normalized X cross Y, then Y = Z cross X).
With positive TRS and no shear this is the usual rotation. For a rigid body at the
centre of mass subtract center from local positions and hull points before rotation.

Signed tetrahedral integration gives volume in m³, mass in kg, center and the full
column-major inertia tensor about center in kg m². Radius bounds the render vertices
about center. A radius below 0.03 m sets particle_only to 1.
The convex hull grows towards distant support points up to 32 vertices. Uniform
expansion covers omitted points. hull_error is the absolute relative volume difference
compared with the render solid. A concave cut can have disconnected parts within one
Voronoi cell. These share a single hull and can have a large hull_error.

Neighbours share more than 1 mm² of cut face. Bit i refers to local piece i.
BreakRec.anchor is a mask. True selects pieces touching the low Y plane. A string
names another node whose transformed bounds define an axis-aligned box in the
breakable frame (an empty defaults to a 2 m cube before scaling). Contact tests
piece triangles against the box. False or omitted gives no anchors.

```rust
let mut graph = [0u32; 32];
let pieces = &package.pieces[b.first_piece as usize..][..b.pieces as usize];
for (dst, piece) in graph.iter_mut().zip(pieces) {
    *dst = piece.neighbours;
}
let falling = story_engine_pack::fracture::unsupported(&graph[..pieces.len()], b.anchor, broken);
```

This pure flood fill allocates nothing. It excludes already broken pieces. With no
remaining anchors it returns all remaining pieces. Swapping meshes, body pooling,
sounds and particles belong to the game.

`fracture::Material::from_code(record.material)` turns a package break record's number into the
engine's material (`None` for an unknown number).

## Inspect

Run `cargo run --release -p story-engine-pack --example fracture` from the workspace root.
It prints median cutting time over 21 builds after warmup and exports exploded
plate.glb, crate.glb, wall.glb and a headless Vulkan fracture.png under target/shots.

## At run time

Run `cargo run --release -p story-engine --example break` from the workspace root.
The compiled example registers eight 24-piece panels, breaks them together, measures
180 fixed steps and writes CPU projections to `target/shots/break-*.png`.
An optional argument after `--` sets the spawn limit for comparison.

1. At load, spawn one intact body per node. Pass its handle and a
   `fracture::Definition` to `Fractures::add`. The returned index identifies the object.
   Keep registration order stable. The fracture system owns these handles and their
   replacements. Do not despawn them elsewhere. The engine has no pack dependency.
   Supply one `Record` per piece with node-local hull points, center, radius, mass,
   neighbours and a draw group ID covering all its mesh primitives. Leave both mesh
   and hull in the original node frame. Each shape shares its support points.
   The loader measures hull volume at unit density and sets density to mass / volume.
   Dynamic parent mass must match within 0.01%. E0802 collects record errors.
2. After `Bodies::step`, feed each contact once to `impact` (both sides checked).
   Feed combat hits to `damage` before applying any separate impulse. Both take a
   radius in metres. Consume the whole hit batch before reusing body slots.
   A positive impulse above the threshold detaches centres in range, or the
   nearest remaining centre if the radius misses. Flood fill from surviving
   anchors drops every unsupported piece. Ceramic releases all pieces.
   An object whose anchors all touch its floor must also stand: a connected group falls
   when its centre of mass is outside its footing, or when its floor contact (sum of the
   longest horizontal side of each foot) is under `Material::footing()` times the group's
   longest side (glass 0.15, concrete, brick and ceramic 0.1, wood 0.05). Contact areas
   between pieces are not checked. Objects with a side or top anchor skip this rule.
   Glass shards do not collide with the pieces still standing, and every break wakes
   the sleeping loose pieces so none stays in the air.
   Call `break_event` on a story flag's rising edge to release all matching intact
   objects without a kick. Unanchored objects fall apart completely.
3. Call `Fractures::step` once per tick. Up to 64 replacement bodies spawn per
   tick, including fixed colliders for supported pieces. An object that fits in the
   limit gets all its bodies in the same tick, so it never looks torn. Queued pieces remain
   visible at their last pose without collision until their turn. Supported
   bodies accept further hits. Reserve slots for fixed pieces **in addition**
   to 512 loose bodies and the rest of the scene. Loose pieces use layer bit 31
   and ignore each other. Sleep removes the collider but keeps the visual.
   The 513th loose piece evicts the oldest sleeping visual or the oldest moving
   piece. An undersized physics pool can evict live debris sooner or defer a spawn.
4. Drain `events` for sound and dust. For a hit that does not break, ask `part(body)`
   before `damage` and use its material. Each break carries material, world position,
   impulse and object index. Pieces below 3 cm emit a separate `Effect::Particle`
   instead of spawning. The queue recycles oldest on overflow.
   Call `draw(&bodies, alpha, |mesh, pose| ...)` to submit intact or piece groups
   without allocating. `masses` returns attached and detached kg including dust.
5. For a complete checkpoint, capture `fractures.save_with_bodies(&bodies)` and
   `bodies.save()` together. Register objects on a fresh scene, restore Bodies, then
   call `fractures.adopt(&saved_bodies, &snapshot)` where saved_bodies is the restored
   Bodies instance. This preserves pending spawns, live handles and eviction order.
6. Between steps serialize `save(&bodies)` as `Vec<Saved>`. Register the same
   fresh scene before `restore`. It validates all objects before changing any,
   restores poses and disconnected pieces, then respawns through the usual budget.
   Save intact body velocities separately in the game. Solver contacts and eviction
   order are not serialized.

Default thresholds in N s are 0.5 for glass, 3.5 for wood, 8 for concrete or brick,
and 0 for ceramic. Use `None` for defaults and `Some(0.0)` for any positive impulse.
Package v2 stores zero even when omitted, so the adapter must choose a convention.
Cut patterns and counts come from the offline table above.

Release measurement on 8 logical CPUs (8 objects x 24 hulls, 180 ticks, two runs per
limit, load about 13): limit 32 gave 0.300-0.312 ms mean, limit 64 gave 0.317-0.322 ms
mean thread CPU. p99 was 1.46-1.69 ms at both. The break tick took 0.12-0.13 ms wall at
32 and 0.21-0.25 ms at 64; the worst tick was 1.8 ms and 3.3 ms. The limit is 64 because
the cost is the same and all pieces appear in fewer ticks. Zero allocations. This includes
the fall and rest on one box floor and drawing to a reserved list, but no GPU work.
An earlier run at load 31 with limit 32 had one 39 ms wall tick while thread CPU peaked
at 2.5 ms, so take these numbers on a quiet machine. The CPU clock needs 64-bit Linux.
