# Day yard

Run `cargo run -p angine-pack --example test_assets` at the workspace root.
All eight 128² PNG textures are generated and embedded. Coordinates and sizes
are XYZ metres, Y up, forward −Z. The 40 × 40 yard is centred at zero.

Every row has `spawn` equal to the node name. Points have no mesh or extent.
NPCs use person.glb. The game supplies moving colliders.

| Spawn | Mesh | Size | Origin | Position |
|---|---|---|---|---|
| player | point | — | feet | 0,0,2 |
| crate_01 … crate_06 | crate | 0.6³ | centre | −5,0.3 … 3.3 in 0.6 steps,5 |
| crate_07 | crate | 0.6³ | centre | −7,0.3,4 |
| crate_08 | crate | 0.6³ | centre | −8,0.3,6 |
| crate_09 | crate | 0.6³ | centre | −4,0.3,7 |
| crate_10 | crate | 0.6³ | centre | −6,0.3,8 |
| ball_01 | ball | Ø0.5 | centre | −3,0.25,4 |
| door_01 | door | 1.18 × 2.18 × 0.12 | lower hinge, opens about Y, leaf along +X | −10.59,0,−3 |
| target_01 | bullseye | 0.9 × 0.9 × 0.115 | board centre | 6,1.5,−9 |
| target_02 | bullseye | same | board centre | 10,1.5,−12 |
| target_03 | bullseye | same | board centre | 14,1.5,−15 |
| item_pistol | pistol | 0.045 × 0.1525 × 0.24 | grip, muzzle −Z | 1.55,0.97,−3 |
| item_sword | sword | 0.32 × 0.06 × 1.36 | grip, tip −Z, stand rotates +90° about X | 4,0.36,−2 |
| item_cup | cup | 0.136 × 0.1425 × 0.1 | body centre | 2.5,0.97,−3 |
| glass_01 | glass | 1.5 × 2 × 0.05 | centre | 6,1,−5 |
| box_wood_01 | wood | 0.9³ | centre | 10,0.45,−5 |
| wall_brick_01 | brick | 2.6 × 2 × 0.3 | centre | 14,1,−5 |
| npc_guard | point | — | feet | 10,0,11 |
| npc_walker, route_01 | points | — | feet | 5,0,6 |
| route_02 | point | — | feet | 14,0,6 |
| route_03 | point | — | feet | 14,0,15 |
| route_04 | point | — | feet | 5,0,15 |
| checkpoint_01 | point | — | ground | 0,0,9 |

The three breakables set `breakable=true`, `break_material` to the mesh name
and `break_event` to that name plus `_broken`. In glass, wood, brick order,
`break_threshold` is 0.5, 3.5, 8 N·s, `break_pieces` is 20, 12, 24 and
`break_anchor` is true, false, true. Static structures use `light_static`
and box colliders. Ramps and displaced stone use mesh colliders.
Pack to generate stone relief (0.11 m, 3 subdivisions) and Tuft scatter
(14 candidates/m², seed 17).

## Clips

Person is 1.75 m tall at rest, with 17 humanoid joints. Hands use five joints
in camera space. Register identity sockets on hand_l, hand_r and person head
(the GLBs include socket_* child nodes). Clips are in place. Suggested marker times
below are for character RON events, in seconds. GLB stores motion only.

| Model | Clip | Seconds | Markers |
|---|---|---:|---|
| person | idle | 2 | — |
| hands | idle | 0.4 | — |
| person | walk (1.3 m/s) | 1 | foot 0, 0.5 |
| person | run (3.5 m/s) | 0.6 | foot 0, 0.3 |
| person | talk | 2 | — |
| person | react | 0.4 | — |
| person | death | 1 | — |
| hands | pistol_idle | 2 | — |
| hands | pistol_fire | 0.2 | eject 0.05 |
| hands | pistol_reload | 1.5 | reload_done 1.2 |
| hands | sword_idle | 2 | — |
| hands | sword_swing | 0.6 | hit_start 0.18, hit_end 0.36 |
| hands | use | 0.8 | — |
