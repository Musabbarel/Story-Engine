# Physics

`engine/src/physics/`. Collision queries against a static world plus moving colliders, and a kinematic
capsule character. Rigid bodies, joints and contact solving do not exist yet.

Units: metres, seconds, radians. Y up, right-handed. Only building worlds and shapes allocates;
queries and character steps never do (tested with the counting allocator).

## API

```rust
Shape::sphere(radius) -> Result<Shape, AngineError>
Shape::capsule(radius, height)          // along local Y; height includes the caps, >= 2 * radius
Shape::cuboid(half_extents)             // half of width, height, depth
Shape::hull(&points)                    // 4..=32 points that enclose a volume

Pose::at(position)   Pose::new(position, rotation)      // rotation is normalised
Triangle::new(a, b, c)                  // pub layers, surface. Both sides collide
Collider::new(id, shape, pose)          // pub id, layers, surface; set_pose() moves it
StaticWorld::build(&triangles, &solids) -> StaticWorld   // while loading; solids are &[Collider]
world.skipped_triangles()               // triangles without area or with NaN, left out

let scene = Scene { world: &world, moving: &colliders };  // Copy; make one per step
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
let mut player = Character::new(CharacterConfig::default(), feet_position)?;
let events = player.step(scene, CharacterInput { walk, jump, crouch });   // once per 60 Hz step
player.position   player.velocity   // pub; position is the lowest point of the capsule
player.ground() -> Option<Ground { point, normal, object, surface }>      // None in the air
player.is_crouching()   player.height()   player.shape()   player.pose()
CharacterEvents { jumped, landed, hit_wall, hit_ceiling }
```

| `CharacterConfig` field | Default |
|---|---|
| `radius`, `height`, `crouch_height` | 0.35, 1.8, 1.0 m |
| `walk_speed`, `crouch_speed`, `jump_speed` | 4.5, 2.25, 5.0 m/s |
| `gravity`, `air_acceleration` | 9.81, 10.0 m/s² |
| `step_height` | 0.3 m |
| `slope_limit` | `Radians::from_degrees(45.0)` |
| `filter` | `Filter::ALL` |

- `walk` is the wanted direction in world X and Z; length 1 is full speed. Rotate it by the camera yaw yourself.
- `jump` acts on the ground only and repeats while held. Pass the pressed edge, not the held state.
- After `crouch` is released the character stands up as soon as there is room.
- On the ground, speed along a slope equals the walk speed. In the air, input changes the velocity by
  `air_acceleration`; without input the horizontal speed is kept.
- Ground steeper than `slope_limit` acts as a wall when walked into, and the character slides down it.
- Wedged between slopes that are all too steep, `ground()` is `Some`, so the character can jump out.
- Steps up to `step_height` are climbed and walked down without leaving the ground. Stairs need treads of
  about 0.25 m or deeper at 0.3 m rise; steeper stairs block the capsule.
- Moving colliders push the character out of the way. They do not carry it: standing on a moving
  platform needs its velocity added to `position` by your code.
- Spawn and teleport into free space (check with `overlap`). Shallow overlaps are pushed out, but a character
  placed deep inside several objects can stay stuck.
- If the player has its own collider in `moving`, set `filter.exclude` to it, or it collides with itself.
- Same inputs give bit-identical results on the same machine and build.

## How it works

- Triangles and solids each have a bounding volume tree with 32-byte nodes.
- The narrowphase treats every shape as up to 32 points plus a radius, in f64. GJK gives the gap between two
  shapes. A sweep takes Newton steps on that gap: it is a convex function of distance, so a step cannot pass
  the first contact. EPA gives the depth of overlapping cores. A new shape needs only its points and radius.
- Rays against triangles are the one special case.

## Measure

    cargo run --release -p angine-engine --example physics_bench

Prints mean and p99 microseconds per query against 100352 triangles, and allocations (must be 0).

## Errors

`E0500 shape_invalid`, `E0501 hull_invalid`, `E0502 character_config_invalid`. Run `angine explain <code>`.

## Example (compiled: `cargo run -p angine-engine --example physics`)

```rust
//! Physics example: a bullet, a sword swing and a walking character. Run: cargo run -p angine-engine --example physics
use angine_engine::core::error::AngineError;
use angine_engine::physics::{
    Character, CharacterConfig, CharacterInput, Collider, Filter, Hit, Layers, ObjectId, Pose, Scene, Shape,
    StaticWorld, SurfaceId, Triangle,
};
use glam::{Vec2, Vec3};

const ENEMY: Layers = Layers(1 << 1);

fn main() -> Result<(), AngineError> {
    // Loading: the only part that allocates.
    let [a, b, c, d] = [(-20.0, -20.0), (-20.0, 20.0), (20.0, 20.0), (20.0, -20.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    let floor = [Triangle::new(a, b, c), Triangle::new(a, c, d)];
    let mut step = Collider::new(0, Shape::cuboid(Vec3::new(1.0, 0.1, 1.0))?, Pose::at(Vec3::new(3.0, 0.1, 0.0)));
    step.surface = SurfaceId(4);
    let world = StaticWorld::build(&floor, &[step]);

    let mut enemy = Collider::new(77, Shape::capsule(0.4, 1.8)?, Pose::at(Vec3::new(0.0, 0.9, 5.0)));
    enemy.layers = ENEMY;
    let moving = [enemy];
    let scene = Scene { world: &world, moving: &moving };

    // Bullet: one ray from the old to the new position.
    let hit = scene.raycast(Vec3::new(0.0, 1.2, 0.0), Vec3::Z, 400.0 / 60.0, Filter::ALL).expect("in range");
    assert_eq!(hit.object, ObjectId::Moving(77));
    println!("bullet hit {:?} after {:.2} m", hit.object, hit.distance);

    // Sword: sweep the blade, see enemies only, collect up to 8 of them.
    let blade = Shape::capsule(0.05, 1.0)?;
    let mut hits = [Hit::NONE; 8];
    let n = scene.sweep_all(&blade, Pose::at(Vec3::new(-1.0, 1.0, 4.7)), Vec3::X, 2.0, ENEMY, &mut hits);
    assert_eq!(hits[..n].len(), 1);

    // Character: one call per fixed 60 Hz step.
    let mut player = Character::new(CharacterConfig::default(), Vec3::ZERO)?;
    for _ in 0..40 {
        let events = player.step(scene, CharacterInput { walk: Vec2::X, ..Default::default() });
        if events.landed {
            println!("landed");
        }
    }
    let ground = player.ground().expect("standing on the step");
    assert_eq!(ground.surface, SurfaceId(4));
    println!("player at {:.2}, standing on {:?}", player.position, ground.object);
    Ok(())
}
```
