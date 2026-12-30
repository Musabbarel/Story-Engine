# F10 night crossing

From the workspace root, run `cargo run -p story-engine-pack --example story_assets` and
`story-engine check sample/assets/*.glb`. The generator reads the existing person and hands
rigs in game/assets. Reuse car.glb and road.glb from that directory separately.
Coordinates are metres, Y up, driving towards −Z. Clip times below are seconds.

## Courtyard

The paving is 26 × 20 m, centred at the origin. Start at **player** (−5, 0, 1.3)
by **bench**. Follow **path_1**, **path_2** to **car** (4, 0, 2). Use **return**
(0, 0, −6) for the last shot and **throw** (3, 1.6, −4) for the stone.

- Rotate **door_hinge** (−0.66, 0, −9.64) around local Y. The 1.32 × 2.32 m leaf
  extends along +X. Negative rotation swings it into the yard.
- Aim at **pane** (2.75, 1.65, −9.61), 1.52 × 1.54 × 0.035 m. Glass fracture
  uses threshold 2, 14 pieces and event **shatter**.
- **bench_lamp_light**, **porch_light** and **parking_lamp_light** mark the lights.
  **snow_tracks** contains ground patches and tyre marks. Falling snow is a runtime effect.

## Checkpoint

Replace one road tile. **road** is 12 × 25 m, its surface at Y = 0, ends at
Z = ±12.5. Approach from +Z. **stop** marks the line at Z = 2.6. Align the
driver's eye with **driver** (1.44, 1.22, 0) for the exchange. Place the guard
at **guard** (0.05, 0, 0) with yaw −π/2 to face the +X service opening.

- **desk**, **interior**, **desk_light** belong to the booth. **flood_light**
  and **exit_light** cover the road.
- Rotate **barrier_hinge** (0.27, 1.18, −2.9) about local Z from 0 to +π/2
  to raise the 4.62 m arm. **motor** and **signal** stay fixed.

## Hand props and timing

Draw only the selected prop subtree. Each root has a child named `<name>_grip`
at its origin. Align the grip to **hand_r** in the first-person rig.
The roots are **pack**, **cigarette** (emissive **ember** tip), **matchbox**,
**match**, **passport**, **passport_open**, **stone** and **key**.
The closed passport measures 90 × 126 mm. The open spread is 180 × 127 mm.

- hands.glb has **idle** (2), **smoke** (2.8), **light_match** (1.6),
  **hand_over** (1), **receive** (1) and **turn_key** (0.8). During **light_match**
  attach **matchbox** to **hand_l** and **match** to **hand_r**. Show the
  match child **flame** after the swipe at about 0.84 s.
- guard.glb has **idle** (2), **reach_out** (0.75), **take** (0.85),
  **inspect** (2.2), **give_back** (1) and **wave_through** (1.6).
  Transfer the document at the end of **reach_out** and **give_back**.
  The contact sheet uses **passport_open** with the guard's **hand_r** matrix
  multiplied by translation (0.055, −0.075, −0.024), then X rotation −1.55 radians.

The game controls transfers, visibility, hinge motion and fracture triggers.
