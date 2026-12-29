# Offline fracture

Set node extras in Blender and export custom properties. Both `angine_pack::check` and
`angine_pack::pack` perform the cuts. Only `breakable=true` opts in. The intact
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
let falling = angine_pack::fracture::unsupported(&graph[..pieces.len()], b.anchor, broken);
```

This pure flood fill allocates nothing. It excludes already broken pieces. With no
remaining anchors it returns all remaining pieces. Swapping meshes, body pooling,
sounds and particles belong to the game.

## Inspect

Run `cargo run --release -p angine-pack --example fracture` from the workspace root.
It prints median cutting time over 21 builds after warmup and exports exploded
plate.glb, crate.glb, wall.glb and a headless Vulkan fracture.png under target/shots.
