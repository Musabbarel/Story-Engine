# Items, weapons and damage (`story_engine::combat`)

The engine knows no "sword" or "gun". An item file sets one use-action; every hit ends in one `Damage`
event, so an enemy, a crate or a window never needs to know the weapon. It draws, plays and simulates
nothing: the game reads the outputs.

## Item files

`items/<name>.ron`, one item per file. `ItemSet::load_dir(dir, &names)` returns every problem of every file.
Examples: `engine/examples/items/{pistol,rifle,sword}.ron`.

```ron
(
    model: "pistol", socket: "hand_r",
    clips: { "draw": "pistol_draw", "idle": "pistol_idle", "use": "pistol_fire",
             "reload": "pistol_reload", "holster": "pistol_holster" },
    sounds: { "use": "shot", "dry": "click" },     // keys: draw, use, reload, holster, dry
    buffer: 0.25,                                  // default: how long an early press waits, 0..2 s
    use: Shoot(damage: 25.0, kind: "bullet", interval: 0.2, magazine: 12, reserve: 36),
)
```

`idle` and `use` clips are required; `Shoot` also needs `reload`. Without a `draw` or `holster` clip
the item is in the hand, or gone, after one step. `Names` (`core::names`) lists what a file may
use, and one value serves items, explosives, vehicles and NPCs: models, sockets, sounds, damage kinds, events, and `ClipInfo { name, seconds, markers }` per clip
(1/60 to 60 s). The game fills `ClipInfo` from its animation data: the same duration and marker names as in
`characters/*.ron`. `Item` stores indexes into these lists.

### `use:`

| Action | Fields (default) | What happens |
|---|---|---|
| `Shoot` | `damage` 0..1e6, `kind`, `interval` 1/60..60 s, `magazine` >= 1; below | `WeaponOut::fire` |
| `Melee` | `damage`, `kind`, `base`, `tip` (socket space, m), `impulse` (0), `radius` (0.05; 0.01..1), `window` | blade sweep |
| `Consume(amount:, uses:)` | `uses` >= 1 | `consumed` when the use clip ends; apply `amount` |
| `Inspect` | | `used`; stays in `Using` until the clip ends, use again or holster |
| `Event("name")` | a name in `Names::events` | `used`; raise that event |

`Shoot` optional fields:

| Field | Default | Meaning |
|---|---|---|
| `speed` | 0 | m/s, up to 10000; 0 is hitscan |
| `gravity`, `drag` | 0 | m/s², fraction of speed lost per second (0..60) |
| `range`, `lifetime` | 100 m, 5 s | the bullet vanishes at either limit |
| `impulse` | 0 | N·s passed on in `Damage` |
| `ricochet` | 0 | bounces off surfaces hit at a smaller angle than this (radians) |
| `penetration` | 0 | number of objects passed through, damage unchanged |
| `pellets`, `spread` | 1, 0 | 1..32 rays per shot inside a cone of this half angle (radians) |
| `automatic` | false | repeat while held |
| `reserve` | 0 | rounds outside the magazine |
| `recoil` | (0, 0) | camera kick per shot: pitch up, random yaw (radians, 0..1) |

Times are rounded to 60 Hz steps.

## State machine

`Weapon::new(&item, seed)` starts `Holstered` with a full magazine. Call `weapon.step(&item, input)` once per step.

    Holstered --draw--> Drawing --> Idle --use--> Using --> Idle --reload--> Reloading --> Idle
    any but Holstered --holster--> Holstering --> Holstered

`WeaponInput`: `draw`, `holster`, `use_pressed`, `reload` are press edges; `use_held` is the button state;
`markers` are the animation markers of this item since the last step.

| `WeaponOut` | Do this |
|---|---|
| `entered: Some(state)` | play `item.clip(..)` and `item.sound(..)`; each new shot enters `Using` again |
| `fire` | `ballistics.fire(..)` |
| `eject` | `ballistics.eject(Casing { .. })` |
| `swing_started`, `swinging` | pass to `melee.step(..)` |
| `consumed`, `used` | apply the effect |
| `reloaded`, `dry` | rounds moved; empty click |

Rules:

- One press gives at most one use; only `automatic` repeats while held.
- One press is buffered for `buffer` seconds. Presses while holstered or holstering are dropped.
- Holster cuts `Drawing`, `Reloading` and `Inspect` at once; other uses finish first.
- Reload moves rounds on `reload_done`. Cut before it, nothing moves.
- An empty magazine gives `dry` and reloads if there is reserve.
- `draw` during `Holstering` draws again at once.

### Animation markers

Names: `hit_start`, `hit_end`, `eject`, `reload_done` (`Marker::NAMES`). Turn each `AnimEvent` into a bit:

```rust
let m = Marker::from_name(event_names[anim_event.event]);
if let Some(m) = m { input.markers.insert(m) }
```

A marker the `use` or `reload` clip does not have is timed instead: `hit_start`/`hit_end` from `window`
(seconds; (0, 0) means 30 % and 60 % of the clip), `eject` on the shot, `reload_done` at the end of the reload.
If a clip has `eject` or `reload_done` but it never arrives, it happens when the state ends. A missing
`hit_end` closes at the end; a missing `hit_start` means no hit.

For `Shoot`, `Using` lasts `interval`, not the clip.

`weapon.save()` gives a serde `WeaponSave`; `weapon.restore(&save, &item)` continues bit for bit,
ammunition, timers, recoil and spread sequence included. A damaged save is E1302 and changes nothing.

## Bullets

`Ballistics::new(seed)` holds 256 bullets, 64 casings and 256 marks; full pools recycle the oldest.

- `fire(scene, &item, eye, aim, source, &mut damage)`: hitscan hits are pushed at once, bullets are spawned.
- `step(scene, &mut damage)` once per step. A bullet is a ray from its old to its new position, with 1 mm
  overlap between steps, so thin walls stop it at any speed. At most 8 surfaces per bullet per step.
- `source` is the shooter's `ObjectId` (`NOBODY` for none); it is not hit before the bullet hits something else.
- Static hits also leave a `Mark { point, normal, surface, kind }`.
- `layers` limits what bullets hit. A ricochet keeps speed and damage.
- Spread comes from the seed: same seed and inputs, same shots.

## Melee

`Melee::new(def)` once at load, then every step, also outside the window:

```rust
melee.step(scene, melee.blade(hand_socket_world), out.swing_started, out.swinging, owner, &mut damage);
```

The blade turns from the last pose to the current one in pieces no longer than its radius, each tested with a
capsule overlap. A plain shape sweep does not turn and missed 36 of 100 targets near the tip at 30 rad/s
(`a_straight_sweep_misses_targets_that_the_turning_blade_hits`).

- Each target is hit once per swing, at most 32 targets. All static triangles count as one.
- A blade turning half a circle or more in one step takes the short way round.
- One overlap reports at most 32 objects, deepest first.
- Cost grows with tip speed: a 1 m blade with 4 cm radius at 30 rad/s tests about 13 poses per step.

## Damage and health

```rust
Damage { source, target: ObjectId, amount, point, direction, impulse, kind: u16 }   // kind: Names::kinds
let mut damage = EventQueue::<Damage>::new(256, WhenFull::Reject);   // check stats().rejected
let mut health = Health::new(100.0, 0.2);        // max, invulnerable seconds after a hit
health.tick();                                   // once per step
health.apply(&hit, &mut deaths) -> Outcome       // Ignored | Hurt | Died
health.heal(amount);                             // living targets only
```

The game maps `target` to its `Health`. `Death { target, source, kind }` is pushed exactly once. With
invulnerability above 0, the other pellets of one shot are ignored too.

## Camera

`weapon.recoil()` is a `Recoil { pitch, yaw }` offset in radians that returns to zero; add it to the view.
`Weapon::spread(&item)` is the cone half angle for a crosshair. No camera code is included.

## Errors

`E0550 item_file_unreadable`, `E0551 item_parse`, `E0552 item_unknown_name` (closest name in `sınır`),
`E0553 item_value_invalid`, `E0554 item_clip_missing`. Run `story-engine explain <code>`.

## Cost

`cargo run --release -p story-engine --example items_bench`: `Ballistics::step` with 256 live bullets
against 100352 triangles and 50 moving boxes. Four release runs on 8 threads, load average 11 to 26 from other
work: mean 185 to 248 us, p99 241 to 428 us, max 1015 us, 0 allocations.
Loading allocates; `fire`, `step`, `Weapon::step` and `Melee::step` do not.

## Example (compiled: `cargo run -p story-engine --example items`)

```rust
//! A pistol and a sword from `examples/items/*.ron` against a crate. Run: cargo run -p story-engine --example items
use story_engine::core::names::Names;
use story_engine::combat::{ActionDef, Ballistics, Casing, ClipInfo, Damage, Death, Health, ItemSet, Marker, Markers, Melee, NOBODY, Weapon, WeaponInput};
use story_engine::core::event::EventQueue;
use story_engine::core::pool::WhenFull;
use story_engine::physics::{Collider, ObjectId, Pose, Scene, Shape, StaticWorld};
use glam::{Mat4, Quat, Vec3};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Loading: the only part that allocates. The game lists what its item files may name.
    let clip = |name, seconds, markers: &[Marker]| ClipInfo { name, seconds, markers: Markers::of(markers) };
    let clips = [
        clip("pistol_draw", 0.3, &[]),
        clip("pistol_idle", 1.0, &[]),
        clip("pistol_fire", 0.25, &[]),
        clip("pistol_reload", 1.2, &[Marker::ReloadDone]),
        clip("pistol_holster", 0.3, &[]),
        clip("rifle_draw", 0.5, &[]),
        clip("rifle_idle", 1.0, &[]),
        clip("rifle_fire", 0.1, &[]),
        clip("rifle_reload", 2.0, &[]),
        clip("rifle_holster", 0.5, &[]),
        clip("sword_draw", 0.4, &[]),
        clip("sword_idle", 1.0, &[]),
        clip("sword_swing", 0.6, &[]),
        clip("sword_holster", 0.4, &[]),
    ];
    let names = Names {
        models: &["pistol", "rifle", "sword"],
        sockets: &["hand_r"],
        sounds: &["shot", "magazine", "click", "swish"],
        clips: &clips,
        kinds: &["bullet", "blade"],
            ..Names::NONE
        };
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/items");
    let items = ItemSet::load_dir(dir, &names)?;
    let (pistol, sword) = (items.get("pistol").expect("pistol.ron"), items.get("sword").expect("sword.ron"));
    let ActionDef::Melee(blade) = sword.action else { return Err("sword.ron is not Melee".into()) };

    let world = StaticWorld::default();
    let crates = [Collider::new(1, Shape::cuboid(Vec3::splat(0.3))?, Pose::at(Vec3::new(0.0, 0.0, -1.0)))];
    let scene = Scene { world: &world, moving: &crates };
    let mut health = Health::new(100.0, 0.0);
    let mut damage = EventQueue::<Damage>::new(256, WhenFull::Reject);
    let mut deaths = EventQueue::<Death>::new(16, WhenFull::Reject);
    let mut ballistics = Ballistics::new(1);
    let mut melee = Melee::new(blade)?;
    let (mut gun, mut steel) = (Weapon::new(pistol, 2), Weapon::new(sword, 3));

    // One call each per 60 Hz step. Press fire once a second, swing once a second.
    for step in 0..240u32 {
        let input = WeaponInput { draw: step == 0, use_pressed: step % 60 == 30, ..Default::default() };
        // With real animation, set `markers` from the `AnimEvent`s of the item's clips.
        let shot = gun.step(pistol, input);
        if shot.fire {
            ballistics.fire(scene, pistol, Vec3::ZERO, Vec3::NEG_Z, NOBODY, &mut damage);
        }
        if shot.eject {
            ballistics.eject(Casing { position: Vec3::ZERO, velocity: Vec3::X, item: 0 });
        }
        ballistics.step(scene, &mut damage);

        let swing = steel.step(sword, input);
        // The hand socket matrix, normally from `Palette::socket_world`.
        let turn = (((step % 60) as f32 - 46.0) * 0.1).clamp(-1.5, 1.5);
        let hand = Mat4::from_rotation_translation(Quat::from_rotation_y(turn), Vec3::ZERO);
        melee.step(scene, melee.blade(hand), swing.swing_started, swing.swinging, NOBODY, &mut damage);

        health.tick();
        for hit in damage.drain() {
            if hit.target == ObjectId::Moving(1) {
                let outcome = health.apply(&hit, &mut deaths);
                println!(
                    "step {step}: {} damage -> {outcome:?}, {} left",
                    names.kinds[usize::from(hit.kind)],
                    health.current()
                );
            }
        }
    }
    assert_eq!(deaths.drain().count(), 1);
    println!("recoil pitch {:.4} rad, {} casings", gun.recoil().pitch, ballistics.casings.len());
    Ok(())
}
```
