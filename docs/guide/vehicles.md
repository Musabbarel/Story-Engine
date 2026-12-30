# Cars, boats and roads

The engine drives a four-wheel car and a boat on water, and can repeat a road forever. A vehicle is a physics
body with a seat, exits, cameras and gauges, described in one file. There are no motorbikes, planes or
automatic traffic; you can write your own model in code.

## Where it lives

| What | File |
|---|---|
| Car, boat | `game/data/vehicles/car.ron`, `boat.ron` |
| Road, water | `game/data/vehicles/road.ron`, `water.ron` |
| Models | `game/assets/car.glb`, `boat.glb`, `road.glb`, `pool.glb` |
| Driving code | `game/src/drive.rs` |
| Reference | [vehicles](../ai/vehicles.md) |

In the test game F2 goes to the road and F3 to the lake. E gets in and out, V changes the camera, F6 saves.

## Change how the car drives

1. Edit `drive:` in `car.ron`, for example `engine_force: 6000.0` for a weaker car.
2. Run `story-engine check game/data`. Expected: `0 errors, 0 warnings`.
3. Run `cargo run -p story-engine --example drive` or the game, and drive.

| Feel | Field | Test game car |
|---|---|---|
| Acceleration | `engine_force`, `reverse_force` | 8400, 4500 N |
| Top speed | `max_speed`, `max_reverse_speed` | 34, 11 m/s |
| Braking | `brake_force`, `handbrake_force` | 14500, 10000 N |
| Sharp turns | `max_steer_deg`, `high_speed_steer_factor` | 32°, 0.28 |
| Sliding | `grip`, `handbrake_grip_factor` | 1.35, 0.42 |
| Bounce | `spring_stiffness`, `spring_damping` | 28000, 3800 |
| Rolls over | `anti_roll`, `center_of_mass` | 7000, low |
| Weight | `mass` | 1200 kg |

For the boat: `thrust`, `max_speed`, `rudder_force`, `buoyancy_scale`, `drag_lateral`.

## Move the seat, exits and camera

`seat.offset`, `seat.eye`, `seat.exits` and `camera.chase_distance`, `chase_height`, `fov_y_deg` are in metres
(degrees for the field of view), measured from the body's middle. Keep an exit on each side.

## Replace the model

Export the new `.glb` with nodes named as in `parts:` (`driver_seat`, `steering_wheel`, `speed_needle`,
`rpm_needle`), then update `half_extents` and `wheel_mounts` to fit it. See the
[model budgets](models.md#to-change-this-edit-that).

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| Car shakes or jumps | springs too stiff for the mass | lower stiffness or raise damping |
| Sinks | `buoyancy_scale` too low | raise it |
| Boat falls like a box | no water passed to its step | create a `Water` and pass it |
| Exit inside a wall | exits blocked | add more exits |
| E1104 on the road | too few body slots | two free slots per active tile |

Unknown part names, fields or sounds are reported by `check` or at load with a code; run
`story-engine explain <code>`.
