# Physics

`engine/src/physics/`. Rigid bodies with joints, collision queries, and a capsule character.

Units: metres, seconds, radians. Y up, right-handed. Building worlds and shapes and taking or loading snapshots allocate;
spawning and removing bodies, steps and queries never do (tested with the counting allocator).

## Order of one 60 Hz step

```rust
bodies.move_kinematic(lift, pose);                   // doors and lifts that follow an animation
bodies.step(&world, &mut impacts);                   // 1. bodies
player.step(&world, &mut bodies, input);             // 2. characters
let scene = Scene { world: &world, moving: bodies.colliders() };    // 3. queries
```

## Bodies

```rust
Bodies::new(BodiesConfig { bodies, joints, contacts, gravity, impact_speed })   // all memory, once
BodyDesc::dynamic(shape, density, pose)? | kinematic(shape, pose) | fixed(shape, pose)
desc.with(shape, local_pose)?           // compound body, at most 4 shapes
bodies.spawn(&desc) -> Option<Handle<Body>>          // None: pool full, or a value is not finite
bodies.despawn(h)                                    // removes its joints, wakes what rested on it
bodies.get(h) -> Option<&Body>   bodies.iter()
body.pose() pose_between(alpha) velocity() spin() center() velocity_at(point) mass() motion() is_asleep()
bodies.apply_impulse(h, newton_seconds, world_point)
bodies.set_velocity(h, velocity, spin)   bodies.move_kinematic(h, pose)   bodies.teleport(h, pose)
bodies.set_material(surface, Material { friction, bounce })      // while loading; also for the world
bodies.handle(object_id) -> Option<Handle<Body>>     Bodies::object(h) -> ObjectId
bodies.wake(h)   bodies.set_awake(h)   bodies.stats() -> BodyStats
```

Public fields of `BodyDesc`: `pose`, `velocity`, `spin`, `layers`, `collides_with`, `surface`, `spin_damping`
(0.5; stands in for rolling resistance), `fast`, `piece`. Keep a `BodyDesc` and reuse it.

- Two bodies collide when each has a layer in the other's `collides_with`. The world's triangles and
  solids only have layers. To let debris ignore debris, give it its own layer and leave that out.
- `fast`: set it for thrown or shot bodies. The body then never passes through anything in one step. Others
  can pass through a thin wall when they move farther than their own size in a step.
- `Material::DEFAULT` is friction 0.6, bounce 0. A pair uses the geometric mean of friction and the larger bounce.
- Read `stats().dropped_contacts` after a run: it must be 0, else raise `BodiesConfig::contacts`.
- Bodies that touch and stay slower than 0.05 m/s for 0.5 s sleep as a group. They wake when something in
  motion comes close, when what they rest on goes, and on every call that changes them.
- Give `step` another `StaticWorld` when the zone changes: all bodies wake and look again.
- Build floors from a triangle mesh or one large box. Bodies slide over seams inside a mesh without
  tripping. They can catch on the seam between two separate boxes.
- Triangles must share exact corner positions to count as neighbours.

### Impacts

`step` pushes an `Impact { body, other, impulse, speed, point, normal, surface, other_surface }` for each contact
that closes faster than `impact_speed` (0.5 m/s). `other` is an `ObjectId`; `normal` points to `body`; `impulse` is
in newton seconds. Resting weight is not reported.

### Fracture pieces

Set `piece = true` and the start velocity in each `BodyDesc`, then spawn up to 32 in one step. When the pool is
full, the oldest piece at rest is removed. Other bodies are never removed. If no piece is at rest, `spawn`
returns `None`.

### Joints

```rust
bodies.join(a, Some(b) or None for the world, JointDesc) -> Result<Handle<Joint>, EngineError>
JointDesc::hinge(anchor, axis).limits(Radians, Radians).friction(newton_metres)
JointDesc::fixed(anchor)   JointDesc::ball(anchor)       // anchor and axis in the world, at the current poses
bodies.hinge_angle(joint) -> Option<f32>                 // radians, 0 when joined
bodies.set_motor(joint, radians_per_second, newton_metres)       // torque 0: motor off
bodies.remove_joint(joint)
```

Joined bodies do not collide with each other. A door joined to the world does collide with the world: leave a gap of
2 cm to floor and frame. Limits must contain 0 and stay within 175 degrees. Friction holds a door where it is left.

## Shapes, world and queries

```rust
Shape::sphere(radius) -> Result<Shape, EngineError>
Shape::capsule(radius, height)          // along local Y; height includes the caps, >= 2 * radius
Shape::cuboid(half_extents)             // half of width, height, depth
Shape::hull(&points)                    // 4..=32 points that enclose a volume

Pose::at(position)   Pose::new(position, rotation)      // rotation is normalised
Triangle::new(a, b, c)                  // pub layers, surface. Both sides collide
Collider::new(id, shape, pose)          // pub id, layers, surface; set_pose() moves it
StaticWorld::build(&triangles, &solids) -> StaticWorld   // while loading; solids are &[Collider]
world.skipped_triangles()               // triangles without area or with NaN, left out

let scene = Scene { world: &world, moving: bodies.colliders() };  // Copy; make one per step
scene.raycast(origin, dir, max, filter) -> Option<Hit>
scene.sweep(&shape, pose, dir, max, filter) -> Option<Hit>
scene.sweep_all(&shape, pose, dir, max, filter, &mut [Hit]) -> usize      // nearest first
scene.overlap(&shape, pose, filter, &mut [Overlap]) -> usize              // deepest first

Hit     { distance, point, normal, object, surface, started_inside }
Overlap { depth, point, normal, object, surface }
ObjectId::Triangle(index) | Solid(collider id) | Moving(collider id)
```

- Every query takes any shape, a hull included. `dir` need not be a unit vector; `max` is in metres.
- `normal` points from the object towards the query. `point` lies on the surface of the object.
- `filter` is `Filter::ALL`, a `Layers` value, or `Filter { layers, exclude: Some(object) }`. An object is
  seen when it shares at least one layer bit with the filter. New objects are in `Layers::DEFAULT` (bit 0).
- Result buffers: `[Hit::NONE; 8]`, `[Overlap::NONE; 8]`. The return value says how many entries are
  valid. A buffer that is too small keeps the nearest hits or the deepest overlaps.
- `sweep` does not turn the shape. For a sword, sweep from the old to the new position in short pieces.
- The number of moving colliders has a linear cost in every query (each one is a box test).

## Defined edge cases

| Case | Result |
|---|---|
| Start inside a solid | `distance` 0, `started_inside`, `normal` is the shortest way out |
| Ray starts "inside" a triangle mesh | Nothing special: triangles are surfaces and have no inside |
| Zero `dir`, or `max` <= 0 | Test in place: a hit only when the start is inside |
| Shape touches at the start | Hit at 0 if it moves in; ignored if it slides along or moves away |
| Grazing pass | Contact when the gap is at most 0.01 mm |
| Ray in the plane of a triangle | Miss |
| Ray through a shared edge or corner | Always hits one of the triangles |
| Equal distances | Lowest `ObjectId` wins, so results do not depend on build order |
| NaN or infinite input | `None` or 0. A collider with a non-finite pose is never hit |

A swept shape stops 0.005 mm to 0.01 mm short of contact.

## Character

```rust
let mut player = Character::new(CharacterConfig::default(), feet_position, &mut bodies)?;
let events = player.step(&world, &mut bodies, CharacterInput { walk, jump, jump_released, crouch });   // once per 60 Hz step
player.position   player.velocity   // pub; the lowest point of the capsule; relative to the ground under it
player.body() -> Handle<Body>       // what others bump into and queries hit; despawn it with the character
player.ground() -> Option<Ground { point, normal, object, surface }>      // None in the air
player.eye_height(alpha)   player.landing_dip(alpha)   // drawing: metres above position, and to subtract from it
player.is_crouching()   player.height()   player.shape()   player.pose()
CharacterEvents { jumped, landed, hit_wall, hit_ceiling }
```

`player.set_walk_speed(metres_per_second)` changes `walk_speed` while the game runs (running,
walking, wading). `player.save()` gives a serde `physics::CharacterSave`.
`player.restore(&save, &mut bodies)` moves the character's own body. With a complete snapshot use
`player.adopt(&save, handle, &bodies)` to keep the restored solver cache untouched.

## Between-step checkpoints

Run `cargo run --release -p story-engine --example bodies_save` for a compiled JSON round trip.
Drain impacts and game events first, or save any events the next step consumes. Keep the game’s
handles and `bodies.save()` (serde `BodiesSave`) together. Use the same build and floating-point
environment. The workspace enables serde_json's float_roundtrip feature.

1. Build the same static world, create the same BodiesConfig and register game objects, NPCs
   and fractures as at level start. A fresh scene lets the game reject the whole load atomically.
2. Call `bodies.restore(&snapshot, &world)?`. It also works over a later simulation. It checks
   capacity, static collision geometry (after the first step), pools, links, shapes, transforms,
   joint rows and contact caches in a replacement pool. E1302 leaves the original untouched.
3. Adopt the player, NPCs and fractures. Keep handles from the saved timeline only. A handle
   issued after the checkpoint may be issued again when its spawn is repeated.

Static triangles and solids stay with the level. At build time the world computes a content
fingerprint, so rebuilding the same level does not spuriously wake a pile. Bodies can spawn,
change shape or disappear during play. Each live part therefore stores primitive dimensions or
the original hull points and local pose. Faces, clouds and bounds are rebuilt. The save keeps
dense and free slot order, generations, spawn age, broad-phase order, joints, sleep groups,
steady marks and both active and sleeping contacts. Awake order follows dense iteration each
step. Scratch arrays are allocated from the trusted destination configuration. As with other
serde data, bound input bytes before decoding. The test world uses `SaveStore::load_bounded`
with a 16 MiB limit per checkpoint copy. The limit is independent of play time.

| `CharacterConfig` field | Default |
|---|---|
| `radius`, `height`, `crouch_height` | 0.35, 1.8, 1.0 m |
| `walk_speed`, `crouch_speed`, `jump_speed` | 4.5, 2.25, 5.5 m/s |
| `rise_gravity`, `fall_gravity` (the character's motion) | 15.5, 21.0 m/s² |
| `gravity` (only its weight on what it stands on), `air_acceleration` | 9.81, 10.0 m/s² |
| `jump_cut`, `coyote_time`, `jump_buffer` | 0.5, 0.1 s, 0.1 s |
| `eye_height`, `crouch_time`, `dip_depth` | 1.65 m, 0.15 s, 0.08 m |
| `step_height` | 0.3 m |
| `slope_limit` | `Radians::from_degrees(45.0)` |
| `mass`, `push_force` | 75 kg, 300 N |
| `layers`, `collides_with` | `DEFAULT`, `ALL` |

- `walk` is the wanted direction in world X and Z; length 1 is full speed. Rotate it by the camera yaw yourself.
- `jump` is the pressed edge, not the held state, and `jump_released` the released edge. The default jump is
  0.93 m high and 0.65 s long; a tap rises about 0.3 m. A held jump gets onto ledges up to 1.24 m.
- A jump still works `coyote_time` after walking off an edge, and one pressed up to `jump_buffer` before
  landing happens on landing.
- `eye_height(alpha)` moves between standing and crouched in `crouch_time`. `landing_dip(alpha)` is for the
  camera only, so switching it off changes nothing in the simulation.
- Jump timers and eye state are in `CharacterSave`; older saves load with them at rest.
- After `crouch` is released the character stands up as soon as there is room.
- On the ground, speed along a slope equals the walk speed. In the air, input changes the velocity by
  `air_acceleration`; without input the horizontal speed is kept.
- Ground steeper than `slope_limit` acts as a wall when walked into, and the character slides down it.
- Wedged between slopes that are all too steep, `ground()` is `Some`, so the character can jump out.
- Steps up to `step_height` are climbed and walked down without leaving the ground. Stairs need treads of
  about 0.25 m or deeper at 0.3 m rise; steeper stairs block the capsule.
- It pushes dynamic bodies up to its own speed with at most `push_force`: 300 N moves a crate of about 50 kg on
  a floor with friction 0.6. Heavier bodies act as walls. Its weight rests on what it stands on.
- Moving bodies push it aside but give it no speed. It rides on platforms and keeps their speed when it leaves.
  It does not turn with them: turn the camera by the platform's `spin()` yourself.
- Spawn and teleport into free space (check with `overlap`). Shallow overlaps are pushed out, but a character
  placed deep inside several objects can stay stuck.
- Same inputs give bit-identical results on the same machine and build.

## How it works

- Triangles and solids each have a bounding volume tree with 32-byte nodes.
- The narrowphase treats every shape as up to 32 points plus a radius, in f64. GJK gives the gap between two
  shapes. A sweep takes Newton steps on that gap: it is a convex function of distance, so a step cannot pass
  the first contact. EPA gives the depth of overlapping cores. A new shape needs only its points and radius.
- Rays against triangles are the one special case.
- Pairs of bodies come from sorting their bounds along x. Contacts hold up to four points, found by cutting one
  face with the other. Points keep their impulse from step to step.
- The solver is "TGS soft": 8 substeps, each with a soft pass that pulls overlaps apart and a second pass that takes
  out the speed this added. It needs no tuning per scene and adds no energy. 8 substeps, not the usual 4, keep
  a stack of 10 boxes within 1 cm. Friction acts in the second pass only; in both, stacks swayed.
- A body that moved less than 4 mm since its contacts were made keeps them and only updates the gaps.

## Measure and test

    cargo run --release -p story-engine --example physics_bench    # queries, 100352 triangles
    cargo run --release -p story-engine --example bodies_bench     # 128 awake bodies, sleeping, spawning
    cargo run --release -p story-engine-bench --example rapier            # the same scenes in Rapier
    cargo test --release -p story-engine --lib physics -- --ignored    # large random runs, run after changes here

## Errors

`E0500 shape_invalid`, `E0501 hull_invalid`, `E0502 character_config_invalid`,
`E0503 body_invalid`, `E0504 joint_invalid`. Run `story-engine explain <code>`.

## Example (compiled: `cargo run -p story-engine --example physics`)

```rust
//! Physics example: falling crates, a door, a bullet, a sword and a walking character.
//! Run: cargo run -p story-engine --example physics
use story_engine::core::error::EngineError;
use story_engine::core::event::EventQueue;
use story_engine::core::pool::WhenFull;
use story_engine::physics::{
    Bodies, BodiesConfig, BodyDesc, Character, CharacterConfig, CharacterInput, Filter, Hit, JointDesc, Layers,
    Material, Pose, Radians, Scene, Shape, StaticWorld, SurfaceId, Triangle,
};
use glam::{Vec2, Vec3};

const ENEMY: Layers = Layers(1 << 1);
const RUBBER: SurfaceId = SurfaceId(4);

fn main() -> Result<(), EngineError> {
    // Loading: the only part that allocates.
    let [a, b, c, d] = [(-20.0, -20.0), (-20.0, 20.0), (20.0, 20.0), (20.0, -20.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    let world = StaticWorld::build(&[Triangle::new(a, b, c), Triangle::new(a, c, d)], &[]);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    bodies.set_material(RUBBER, Material { friction: 0.9, bounce: 0.7 });

    let mut ball = BodyDesc::dynamic(Shape::sphere(0.2)?, 400.0, Pose::at(Vec3::new(-3.0, 2.0, 0.0)))?;
    ball.surface = RUBBER;
    let ball = bodies.spawn(&ball).expect("room in the pool");

    // A door of 0.9 x 2 m that opens to 100 degrees and stays where it is left.
    let door_shape = Shape::cuboid(Vec3::new(0.45, 1.0, 0.03))?;
    let door = BodyDesc::dynamic(door_shape, 650.0, Pose::at(Vec3::new(0.45, 1.02, -4.0)))?;
    let door = bodies.spawn(&door).expect("room in the pool");
    let hinge = JointDesc::hinge(Vec3::new(0.0, 1.02, -4.0), Vec3::Y)
        .limits(Radians::from_degrees(0.0), Radians::from_degrees(100.0))
        .friction(3.0);
    let hinge = bodies.join(door, None, hinge)?;
    bodies.apply_impulse(door, Vec3::NEG_Z * 40.0, Vec3::new(0.9, 1.0, -4.0));

    let mut enemy = BodyDesc::kinematic(Shape::capsule(0.4, 1.8)?, Pose::at(Vec3::new(0.0, 0.9, 5.0)));
    enemy.layers = ENEMY;
    let enemy = bodies.spawn(&enemy).expect("room in the pool");
    let mut player = Character::new(CharacterConfig::default(), Vec3::ZERO, &mut bodies)?;

    // One pass per fixed 60 Hz step: bodies first, then characters.
    for _ in 0..90 {
        bodies.step(&world, &mut impacts);
        for hit in impacts.drain() {
            let what = if hit.body == ball { "ball" } else { "something" };
            println!("{what} hit {:?} with {:.1} N s at {:.1} m/s", hit.other, hit.impulse, hit.speed);
        }
        player.step(&world, &mut bodies, CharacterInput { walk: Vec2::X, ..Default::default() });
    }
    println!("door open {:.0} degrees", bodies.hinge_angle(hinge).expect("a hinge").to_degrees());
    println!("player at {:.2}, standing: {}", player.position, player.ground().is_some());

    let scene = Scene { world: &world, moving: bodies.colliders() };
    // Bullet: one ray from the old to the new position. Skip whoever fired it.
    let filter = Filter { layers: Layers::ALL, exclude: Some(Bodies::object(player.body())) };
    let hit = scene.raycast(Vec3::new(0.0, 1.2, 0.0), Vec3::Z, 400.0 / 60.0, filter).expect("in range");
    assert_eq!(bodies.handle(hit.object), Some(enemy));
    println!("bullet hit the enemy after {:.2} m", hit.distance);

    // Sword: sweep the blade, see enemies only, collect up to 8 of them.
    let blade = Shape::capsule(0.05, 1.0)?;
    let mut hits = [Hit::NONE; 8];
    let n = scene.sweep_all(&blade, Pose::at(Vec3::new(-1.0, 1.0, 4.7)), Vec3::X, 2.0, ENEMY, &mut hits);
    assert_eq!(hits[..n].len(), 1);
    Ok(())
}
```
