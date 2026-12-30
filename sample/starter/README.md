# Orchard cottage

These three GLBs and their embedded textures and animations are dedicated to the
public domain under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
Use, change or replace any part. No credit required.

From the workspace root, run `cargo run -p story-engine-pack --example starter_assets`.
It overwrites the three models, checks the retro limits and walks through the door.
Append `-- --shots target/shots` for a daylight bake and three Vulkan views.
Run just the walk with `cargo test -p story-engine-pack --example starter_assets`.
The generator shares the item, rig and animation builders with `test_assets`.

## Daylight bake

For the same daylight as the screenshots, pass these settings to
`story_engine_pack::cached` for the level. Use a fresh package path if
changing bake settings on an existing game. A newer cached package skips the bake.

```rust
use story_engine_pack::bake::Settings;

let settings = Settings {
    threads: 3,
    sky: glam::vec3(0.44, 0.54, 0.72),
    samples: 16,
    ..Settings::preview()
};
```

This keeps one bounce and two texels per metre. The door and glass are
excluded from the static bake. Few samples can put isolated patches of
sky colour on the plaster facing those openings.

## Level

XYZ metres, Y up, forward −Z. Names below are case sensitive. Every point and
interactive mesh has a spawn of the same name. Use the source nodes when editing.
Packing may combine static geometry. Remove references in data and code before
deleting an interactive node. Update the walk test if the layout changes.

| Node | Size or point position | Use | Safe to remove when |
|---|---|---|---|
| `player` | (0, 0.02, 6) | feet, yaw 0, facing the door | another start is wired |
| `guard` | (4, 0, 0) | person start | NPC removed or moved |
| `route_01`, `route_02` | (4, 0, 4), (4, 0, 8) | patrol out | route changed |
| `route_03`, `route_04` | (8, 0, 8), (8, 0, 0) | return via guard | route changed |
| `door` | 1.38 × 2.26 × 0.15 | low-X hinge, opens inward 95° | opening stays clear |
| `window` | 1.86 × 1.34 × 0.045 | anchored glass, 0.5 N·s, `glass_broken` | opening may stay empty |
| `crate` | 0.84 cube | loose wood, 3.5 N·s, `wood_broken` | break event unused |
| `crate_01` | 0.7 cube | loose crate in the yard, a `Carry` prop | nothing lists it |
| `item_cup` | 0.136 × 0.143 × 0.10 | coffee on table | pickup removed |
| `item_pistol` | 0.045 × 0.153 × 0.24 | pistol on table | item removed |
| `muzzle` | (0, 0.05, −0.185) local | pistol child for flash, no spawn | pistol removed |
| `item_sword` | 0.32 × 0.06 × 1.36 | blade along −Z | item removed |
| `item_grenade` | 0.062 × 0.10 × 0.06 | throwable | item removed |
| `garden` | 25 × 0.32 × 25 | ground under yard and room | replacement floor collides |
| `north_boundary`, `south_boundary`, `east_boundary`, `west_boundary` | 25 or 24.2 long, 1.64 high | perimeter walls | yard may open |
| `north_posts`, `south_posts`, `east_posts`, `west_posts` | 1.88 high | brick piers and caps | anytime |
| `path` | 2 × 14.8 footprint | paving | anytime |
| `apple`, `pear` | 0.52 × 3 × 0.52 | solid trunks | remove matching crowns and tips |
| `apple_crown`, `pear_crown`, `apple_tips`, `pear_tips` | about 5.9 wide per tree | foliage | anytime |
| `left_hedge`, `right_hedge`, `far_hedge`, `near_hedge` and matching `*_flowers` | about 3.6 wide | beds | anytime |
| `lamp`, `lantern`, `garden_light` | 3.27 high, point light | garden lamp | remove together |
| `bench`, `bench_back`, `bench_leg_0`, `bench_leg_1` | 2.42 × 1.05 × 0.66 | seat | remove together |
| `west_wall`, `east_wall`, `back_wall`, `ceiling` | 8.2 × 3.26 × 6.2 overall | solid shell | room replaced |
| `door_left`, `door_top`, `pier`, `window_top`, `window_base`, `corner` | 8.2 × 3.2 × 0.2 overall | solid facade around openings | openings rebuilt |
| `west_roof`, `east_roof`, `gable`, `front_gable`, `back_gable`, `chimney`, `trim` | about 9.2 × 2.3 × 7.3 above walls | roof and timber | anytime |
| `floor`, `rug` | 7.82 × 5.82 and 2.32 × 3.58 footprints | floor finish | anytime |
| `table`, `table_leg_0`, `table_leg_1` | 2.32 × 0.9 × 1.7 | supports four pickups | move pickups first |
| `bed`, `linen` | 1.53 × 0.76 × 2.52 | bed | remove together |
| `bookcase`, `shelf_0`, `shelf_1`, `shelf_2` | 2.51 × 2.08 × 0.7 | shelves and books | remove together |
| `shutters` | 2.03 × 1.54 | closed shutters | anytime |
| `picture_frame`, `landscape` | 2.08 × 1.24 | mountain print | remove together |
| `pendant`, `room_light` | 0.53 wide, point light | ceiling lamp | remove together |

Use `fps::level::statics` for the fixed boxes, `door` and `drive_door` for the
hinge, `prop` for each pickup and `breakables` for the glass and wood bodies.
These moving or destructible meshes have no duplicate fixed boxes. Surface
appearance comes from named materials. Fracture effects use `glass` and `wood`.
The packer has no separate per-node `surface` extra.

## Rigs

| Node | Size | Use | Safe to remove when |
|---|---|---|---|
| `hands` in hands.glb | 0.746 × 0.294 × 0.575, 11 clips | idle, use, pistol, sword, cup, grenade | hands and item actions replaced |
| `person` in person.glb | 0.61 × 1.75 × 0.307, 6 clips | idle, walk, run, talk, react, death | NPC removed or replaced |
| `socket_hand_l`, `socket_hand_r` | points on both rigs | hand attachments | attachments removed |
| `socket_head` | point on person | head attachment | attachment removed |

Keep the joints and clip names used in your character files. The pistol owns
the muzzle so it follows the weapon in the world and in either hand.
