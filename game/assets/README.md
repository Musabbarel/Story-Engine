# Day yard

Run `cargo run -p story-engine-pack --example test_assets` at the workspace root.
The generator embeds eight 128² PNGs and a 32 × 4 item palette. Coordinates and sizes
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
| item_grenade | grenade | 0.062 × 0.10 × 0.06 | grip | 2.95,0.95,−3 |
| barrel_01 … barrel_03 | barrel | Ø0.58 × 0.88 | centre | X 8.95, 10.15, 11.35 at Y 0.44, Z −6.15 |
| barrel_04 | barrel | Ø0.58 × 0.88 | centre | 12.65,0.44,−6.15 |
| glass_01 | glass | 1.5 × 2 × 0.05 | centre | 6,1,−5 |
| box_wood_01 | wood | 0.9³ | centre | 10,0.45,−5 |
| wall_brick_01 | brick | 2.6 × 2 × 0.3 | centre | 14,1,−5 |
| npc_guard | point | — | feet | 10,0,11 |
| npc_walker, route_01 | points | — | feet | 5,0,6 |
| route_02 | point | — | feet | 14,0,6 |
| route_03 | point | — | feet | 14,0,15 |
| route_04 | point | — | feet | 5,0,15 |
| checkpoint_01 | point | — | ground | 0,0,9 |

Not spawns, so not in the table: `barrier`, four mesh-less box colliders just outside the low boundary wall
that keep players and things in the yard; and the crouch passage at −13,0,6 (1.2 m wide, 2 m long, 1.25 m
under the beam), which only a crouched player fits through.

The concrete blast screen at (12, 0.6, −6.15) separates barrel_04 from the row.
Barrels use the same spawn extras as crates. The game supplies the metal
barrel body at 150 kg/m³ (about 44.4 kg for the bounding box).

The three breakables set `breakable=true`, `break_material` to the mesh name
and `break_event` to that name plus `_broken`. In glass, wood, brick order,
`break_threshold` is 0.5, 3.5, 8 N·s, `break_pieces` is 20, 12, 24 and
`break_anchor` is true, false, true. Static structures use `light_static`
and box colliders. Ramps and displaced stone use mesh colliders.
Pack to generate stone relief (0.11 m, 3 subdivisions) and Tuft scatter
(14 candidates/m², seed 17).

## Hand-held props

Pistol (326 triangles), sword (240) and cup (228) share one flat palette.
Each swatch occupies one BC1 block. The grenade keeps its original 244 triangles.
The generator checks triangle ranges and preserves the exact local bounds
used for pickup and drop collision. The hand clips move the entire item node,
so the slide stays fixed. The bore follows −Z at Y = 0.05 m. The cup handle
surrounds the palm offset at X = 0.066 m.

## Clips

Person is 1.75 m tall at rest, with 17 humanoid joints. Hands use 13 joints in camera
space. Root has two chains, each upper_arm → lower_arm → hand → palm →
fingers → tips, suffixed _l or _r. The grip stays on hand as the palm turns.
Register identity sockets on hand_l, hand_r and person head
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
| hands | grenade_idle | 2 | — |
| hands | grenade_hold | 2 | — |
| hands | grenade_throw | 0.5 | release 0.2 |
| hands | cup_idle | 2 | — |

## Vehicle corner

Run `cargo run -p story-engine-pack --example vehicle_assets` from the workspace root.
Each GLB embeds a generated 128 × 128 palette. All coordinates below are XYZ
metres relative to the vehicle pose, tile centre or basin centre. Right is +X,
up +Y, forward −Z. Sizes include trim and mirrors unless stated otherwise.

| GLB | Size | Origin | Triangles |
|---|---|---|---:|
| car | 2.291 × 1.854 × 4.161 | chassis centre, 0.71 above road at full extension | 4588 |
| boat | 1.942 × 1.308 × 4.508 | hull centre, keel at −0.35 Y | 1874 |
| road | four overlapping 25 m alternatives, select by zone | road surface at centre | 6792 |
| pool | 60 × 3.56 × 60 basin including rim, trees extend beyond | nominal water level, floor at −3 Y | 3204 |

The nine named socket nodes also have matching `spawn` records. Use the node
transform to rotate a moving mesh. Positions are in the closed, neutral pose.
For paired rows the negative X value is left.

| Socket | Car | Boat | Motion / axis |
|---|---|---|---|
| driver_seat | −0.35,0.30,−0.10 | 0,0.25,0.35 | hip anchor, looks −Z |
| steering_wheel | −0.35,0.42,−0.50 | 0,0.60,−0.05 | Ø0.36, Z, 444 triangles |
| speed_needle | −0.4465,0.535,−0.699 | −0.0965,0.715,−0.249 | 0 to −240° about Z, 24 triangles |
| rpm_needle | −0.2535,0.535,−0.699 | 0.0965,0.715,−0.249 | same sweep, 24 triangles |
| head_light_l / head_light_r | ±0.62,0.19,−2.046 | ±0.56,0.39,−1.88 | −Z |
| tail_light_l / tail_light_r | ±0.62,0.19,2.046 | ±0.56,0.39,1.75 | +Z |
| exhaust | −0.58,−0.209,2.09 | 0,0.23,2.16 | +Z |

Use the simulation eye points (−0.35,0.85,−0.10) and (0,1.05,0.35)
with 65° vertical FOV. Glass is optional and uses glTF BLEND. Lamps use
an emissive texture. Both vehicles have a fixed `cockpit` and `lamps`.

| Model and nodes | Pivot / dimensions | Motion | Triangles |
|---|---|---|---:|
| car wheel_fl / wheel_fr | ±0.8,−0.38,−1.32, radius 0.33 | steer Y, roll X | 456 each |
| car wheel_rl / wheel_rr | ±0.8,−0.38,1.28, radius 0.33 | roll X | 456 each |
| car door_l / door_r | ±0.843,0.155,−0.92, length 1.12 | left −Y, right +Y, glass_l/r children | 98 each including glass |
| car boot | 0,0.374,1.31, lid 1.55 × 0.075 × 0.72 | open about −X | 36 |
| car body / cockpit / lamps / windows | chassis origin | fixed | 1092 / 892 / 48 / 8 |
| boat outboard | 0,0,2 | rudder Y | 48 |
| boat propeller | 0,−0.20,0 relative to outboard, Ø0.36 | local Z | 48 |
| boat hull / cockpit / lamps / windscreen | hull origin | fixed | 452 / 784 / 48 / 2 |
| pool / pool_jetty | deck X ±1.275, Y 0.56, Z 14…28 | fixed, engine supplies water | 2508 / 696 |

Wheel mounts are at Y −0.08. Replace the rest extension of 0.30 with the
simulation value. The car and boat physics half-extents are respectively
(0.90,0.42,2.05) and (0.95,0.35,2.25).

### Road tiles

Place the next zone at Z −25 relative to the previous one. Each zone contains
the named mesh and its `_lights` mesh. Four punctual lights sit at X ±3.88,
Y 5.34, Z ±6.25. Lane stripes repeat every 5 m. End profiles at Z ±12.5
match highway. Bridge and checkpoint approach their middle dimensions over
2 m at each end. Physics uses constant dimensions per tile.

| Zone | Feature | Road width | Curb width × height | Wall height | Triangles including lights |
|---|---|---:|---|---:|---:|
| highway | straight | 10 | 1 × 0.14 | 0.9 | 1932 |
| junction | side street on +X behind the continuous barrier, use highway collision | 10 | 1 × 0.14 | 0.9 | 1836 |
| bridge | suspension bridge | 9 | 0.8 × 0.16 | 1.3 | 972 |
| checkpoint | bus shelter on +X | 10 | 1 × 0.14 | 1.4 | 2052 |
