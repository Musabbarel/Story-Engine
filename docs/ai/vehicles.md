# Vehicles, water and endless road (`story_engine::vehicle`)

`Vehicle<M>` is a body in `Bodies` with a seat, an entrance, two cameras, gauges and a save. `M: VehicleModel`
decides how it moves. The engine has two models: `Wheeled` (four-ray suspension) and `Boat` (lift points on
waves). A game adds more without changing the engine.

    cargo run --release -p story-engine --example drive    # 10 min on the endless road, then the cost of a step
    cargo test --release -p story-engine --lib vehicle -- --include-ignored    # with the 10 min car and 5 min boat runs

Units are metres, seconds, kilograms, newtons. Forward is `-Z`, positive `steer` is left. Angles are radians in
code and degrees in files, where the field name ends in `_deg`. Steps, cameras, tiles and shifts allocate nothing.

## Use

```rust
let names = Names { models: &["car", "boat"], sounds: &[..], parts: &[..], ..Names::NONE };
let set = VehicleSet::load_dir("game/data/vehicles", &names)?;               // all errors of all files at once
let mut car = Vehicle::spawn_car(set.get("car").unwrap(), pose, &mut bodies)?;
if use_pressed && !car.is_occupied() { car.try_enter(&mut bodies, &mut player); }   // false when too far away
else if use_pressed { car.try_exit(&world, &mut bodies, &mut player); }             // None when every exit is blocked
// Each 60 Hz step, before `Bodies::step`:
let gauges = car.step(&world, None, &mut bodies, VehicleInput { throttle, steer, brake, handbrake }, Some(&mut player));
if !car.is_occupied() { player.step(&world, &mut bodies, walk_input); }
bodies.step(&world, &mut impacts);
let view = car.camera_view(&bodies, &world, alpha);                          // position, rotation, fov_y
```

- `player` may always be passed; it is moved only while it sits in this vehicle. Its capsule sits in the cabin and
  does not collide with the vehicle.
- An empty vehicle ignores the input and pulls its handbrake. `set_occupied(true)` drives without a character.
  `set_occupied(false)` stops the engine; a character in the seat keeps it, and only that one can `try_exit`.
- When the body of the vehicle is despawned, `can_enter` is false and the gauges are zero. A driver stays seated until
  `try_exit`, which uses the last place of the vehicle. When the driver's body is gone, the next `step` frees the seat.
- Several vehicles: step all of them, then `Bodies::step` once.
- Exits are tried in the order of the file. Each needs room for the standing capsule and prefers ground in reach.
- `set_camera_mode(Cockpit | Chase)`, `add_look(yaw, pitch)`, `reset_look()`. The chase camera stays out of walls.
- The gauges of a game's own model are limited to the ranges in the docs of `Gauges`, NaN becomes 0.
- `Gauges` holds speed, rpm, gear, throttle, slip, `engine_pitch` and `engine_volume`. Play the `engine` loop with the
  last two, and the `skid` loop as loud as `slip`. `sounds()` and `parts()` give indices into the lists in `Names`.
- For drawing: `body_pose(&bodies, alpha)`, `gauges_between(alpha)`, `steering_wheel_rotation(alpha)`,
  `speed_needle_rotation(alpha, full_scale)`, `rpm_needle_rotation(alpha)`, `Wheeled::wheel_pose(body_pose, i, alpha)`,
  `Boat::outboard_rotation(alpha)`, `Boat::propeller_rotation(alpha)`. The model is the public field `model`.

## Files

A folder `vehicles/` holds `water.ron`, `road.ron` (both optional) and one file per vehicle. Working files that fit
`game/assets/{car,boat,road}.glb` are in `engine/examples/vehicles/`. `model`, `mass`, `half_extents` and
`drive` are required, the rest has defaults; each field is explained in `engine/src/vehicle/data.rs`. `story-engine check` reads the folder.

```ron
(model: "car", mass: 1200.0, half_extents: (0.90, 0.42, 2.05), sounds: (engine: "car_engine"), drive: Wheeled(max_speed: 34.0, grip: 1.35))
```

Errors are E1100 to E1105 (`story-engine explain`).

## Car

- One ray per wheel carries a spring, a damper and an anti-roll bar. Each tyre has one friction circle
  of `grip` times load for driving, braking and cornering together.
- Parked, it holds any slope its brakes and tyres can hold, without creeping, and falls asleep.
- On its side or roof, with a driver, it turns itself over after `auto_right_delay`. `is_overturned()` reports it.
- It pushes loose bodies it stands on by a limited amount.

## Water and boat

The game owns one `Water`, calls `water.tick()` once per step and passes `Some(&water)` to every boat.
`Water::sample(x, z)` gives height, normal and vertical speed. `Water::glsl()` gives the same waves as a GLSL
function `vec4 water(vec2 xz, float time)` (normal, height) for a custom material; feed it `Water::time()`. A test compiles
that code and compares its waves with `sample`. Without water a boat is a box that falls.

## Endless road

```rust
let mut road = Road::new(set.road.as_ref().unwrap(), seed, Vec3::ZERO, &mut bodies)?;
let mut shifter = OriginShifter::new(200.0)?;
// First in each step:
let moved = shifter.step(car.body(), &mut bodies, Some(&mut road), Some(&mut water), Some(&mut player));
let at = bodies.get(car.body()).unwrap().pose().position();
road.step(at, &mut bodies);
```

- The road runs along `-Z`. Tiles behind the car reappear ahead; `iter_active()` lists what to draw. Two bodies per tile.
- `queue_story_tile("checkpoint")` makes that tile the next new one.
- `origin` is the middle of the first tile that is not behind, also when tiles differ in length.
- `Road::new` needs two free body slots per active tile. When they run out it returns E1104 and removes what it spawned.
- `behind_tiles` is how far a player can drive back. Behind that the road ends.
- Where a kerb or barrier stands closer than on the last tile, it starts with an invisible lead-in up to 4 m long.
- A shift moves X or Z by whole metres when that axis is over the threshold. Add `moved` to everything the game keeps in
  world coordinates (particles, lights, sounds). `true_position` gives the distance from the start.
- `StaticWorld` cannot be shifted, so use a shifted road without static level geometry.
- `Water::shift` keeps physics waves in place, but `Water::glsl()` does not know about shifts.

## Own model

```rust
impl VehicleModel for Sledge {
    type Save = u32;
    fn step(&mut self, ctx: ModelStep<'_>) -> Gauges { /* ctx.bodies.apply_impulse(ctx.body, ..) */ }
    fn save(&self) -> u32 { .. }
    fn restore(&mut self, saved: &u32) -> Result<(), EngineError> { .. }
}
let sledge = Vehicle::new(body, &SeatDef::default(), CameraDef::default(), &bodies, Sledge { .. })?;
```

`step` gives impulses for 1/60 s. `Bodies::step` adds gravity in 8 slices, so a model that holds a body still must
cancel `Bodies::mean_velocity`, not `velocity`. Limit an impulse that stops motion with `Body::response(point, dir)`,
divided among the points that push. `ModelStep::twist` turns without pushing. A complete small model is the
test `a_game_can_add_its_own_model` in `engine/src/vehicle/tests.rs`.

## Save

`Bodies::save` holds the bodies. `Vehicle`, `Road`, `Water` and `OriginShifter` each have `save()`. To load, call
`Bodies::restore` first, then `vehicle.adopt(..)`, `road.adopt(..)`, `water.restore(..)`, `shifter.restore(..)` and
the character's `adopt`. The run continues bit for bit. Refused data (E1105) leaves the object as it was.

`adopt` compares each body with the loaded data: a vehicle needs a dynamic body with its own shapes and mass, a seated
driver needs a kinematic body, a road needs every slab and barrier in place and the tiles in order. Two vehicles from
the same file look alike, so give each its own save. `Character::adopt` checks that the driver is the player.

## Cost

`--example drive`, release, 3600 steps of slalom with gas and brakes on flat ground or waves. The middle of three runs
by mean, on 8 threads with a machine load of 13 from other work, so p99 and worst include being interrupted.
Microseconds per step, mean / p99 / worst:

| | vehicles alone | with `Bodies::step` |
|---|---|---|
| 1 car | 4.8 / 6.2 / 100.1 | 7.0 / 10.1 / 103.0 |
| 8 cars | 40.0 / 52.6 / 106.0 | 53.1 / 68.7 / 127.2 |
| 1 boat | 3.0 / 4.2 / 38.9 | 5.1 / 7.7 / 41.3 |
| 8 boats | 24.5 / 33.7 / 156.3 | 41.0 / 53.6 / 170.7 |
