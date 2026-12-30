# Explosives (`story_engine::combat::Explosives`)

Grenades, mines and barrels. A blast hurts, pushes and breaks what it reaches, a wall protects what is behind
it, and other explosives can go off in a chain. The system draws and plays nothing: read `blasts()`.

## Files

`explosives/<name>.ron`, one kind per file. `ExplosiveSet::load_dir(dir, &names)` returns every problem of every
file; `story-engine check` runs the same reader. Examples: `engine/examples/explosives/{barrel,grenade}.ron`.

| Field | Range | Meaning |
|---|---|---|
| `inner` | 0..outer m | full effect up to here |
| `outer` | 0.1..100 m | no effect from here on |
| `damage` | 0..1e6 | at full effect |
| `kind` | a name | damage kind, same list as the items |
| `impulse` | 0..1e6 N s | on each body at full effect |
| `falloff` | `Linear` (default), `Squared` | share between the radii: `t` or `t * t`, `t` from 1 at `inner` to 0 at `outer` |
| `triggers` | at least one, each once | any of the four below |
| `effect`, `sound` | names | particle effect and sound |
| `flash` | `(color: (r, g, b), intensity:, seconds:)` | linear colour 0..1, intensity 0..1e6, 0..60 s |
| `shake` | `(strength:, seconds:)` | strength 0..1000 in the unit your camera uses, 0..60 s |

| Trigger | Goes off |
|---|---|
| `Fuse(seconds)` | that long after `throw` or `arm`; 1/60..600 s, rounded to steps |
| `Impact(speed)` | on a contact faster than this; 0.5..1000 m/s. `BodiesConfig::impact_speed` must be lower |
| `Damage` | on any damage, blasts included |
| `Event("name")` | on `Explosives::event(index into Names::events)` |

Errors: `E0560 explosive_file_unreadable`, `E0561 explosive_parse`, `E0562 explosive_unknown_name` (closest name in
`sınır`), `E0563 explosive_value_invalid`.

## Charges

```rust
let mut explosives = Explosives::new(set, 32);           // allocates everything
let kind = explosives.set().id("grenade")?;
explosives.hold(kind, thrower, hand) -> Option<Handle<Charge>>    // in the hand, no body
explosives.carry(charge, hand);                          // each step while held
explosives.arm(charge);                                  // light the fuse early, or that of a mine
explosives.throw(charge, &mut bodies, &body_desc) -> bool         // now a rigid body; lights the fuse
explosives.place(kind, &bodies, body) -> Option<Handle<Charge>>   // makes a live body explosive
explosives.detonate(charge);                             // whatever its triggers are
explosives.remove(charge, &mut bodies);                  // no blast
```

- A full pool refuses (`None`, counted in `stats().rejected`). No charge ever disappears to make room.
- A charge owns its body and despawns it with the blast. If something else despawns the body, the charge goes too,
  without a blast (`stats().orphaned`), also when it was already waiting to go off.
- `throw` returns false and keeps the charge in the hand when `Bodies` is full. Start the body outside the
  thrower. It is spawned as `fast`, so it does not pass through walls.
- A lit charge that is still held goes off in the hand, at the last `carry` position.
- `Charge::source` is the thrower. A chain passes it on, so every `Damage` names who began it.

## One step

1. `bodies.step`, then `explosives.impact` and `fractures.impact` for each impact.
2. `let push = explosives.step(BlastScene { .. })`, then `player.knock(push)`.
3. Drain the damage queue once: `explosives.damage`, `fractures.damage`, health. Weapon hits of this step
   set off a barrel in the next step.
4. `fractures.step`. Nothing may spawn a body between 2 and 4: a new body could get the slot of a despawned one
   that a waiting `Damage` still names.
5. Read `explosives.blasts()`: position, kind, source, effect, sound, flash, shake. Valid until the next `step`.

## What a blast does

- It acts on bodies (`ObjectId::Moving`). `StaticWorld` never takes damage, it only shields. `Explosives::layers`
  limits both. At most 256 shapes per blast, nearest first.
- The distance is to the nearest point of the body, not to its middle. A body that contains the centre has
  distance 0. When the middles coincide, the direction is straight up.
- Shielding: rays go to the nearest point and the mass centre, and on bodies of 0.75 m or more to four more points
  (top, bottom, both sides). The share of free rays scales damage and impulse.
- Ray tolerance: what a body leans on does not hide it, up to 1 cm in front of its surface. A shield the surface is
  wholly behind hides it, however thin (a 6 mm pane). Closer than 2 mm counts as contact, not cover. A triangle
  mesh has no inside: a body sunk 2 mm or more into one is hidden on the rays that enter there.
- The static world, fixed bodies, and moving bodies of at least 0.75 m in two directions shield. Glass, small bodies
  and other explosives do not. Shields are taken at the start of the step: a wall that breaks still
  protects until the next step.
- Every body in view gets one `Damage`, the same event as from a weapon. Fracture pieces get none.
  `Damage::impulse` is 0 when the blast has pushed the target already (dynamic and breakable bodies). It is set
  for kinematic ones, such as characters.
- Dynamic bodies get the impulse, at most 15 m/s (`BLAST_SPEED`), a little above the mass centre so that they tumble.
- Breakable objects go through `Fractures::blast`. Pieces where the impulse is above the object's threshold come
  loose, and each flies away from the centre with the impulse for its own distance, at most 15 m/s.
- The push on `player` is in N s with some lift added. `Character::knock` divides by the mass and lifts the character
  off the ground. Use it or the `impulse` of the player's `Damage`, not both.
- Do not call `apply_impulse` for these `Damage` events yourself.

## Chains

An explosive with the `Damage` trigger that is hit by a blast goes off in the same step, after those already waiting,
nearest first. At most 8 blasts (`BLASTS`) per step; the rest wait in order (`waiting()`) and go off in the next steps.
None is lost.

Give the damage queue room for 8 blasts times the bodies in reach. Events without room are counted in
`stats().damage_lost`: refused ones, and old ones a `RecycleOldest` queue pushed out for them.
`stats().truncated` counts blasts with more than 256 shapes in reach and steps with more than 512 shields. All of
`stats()` should stay 0. `Fractures::evicted()` counts loose pieces removed to keep the 512-piece pool.

## Saves

Between steps take `bodies.save()`, `fractures.save_with_bodies(&bodies)` and `explosives.save()` together. Restore in the
same order: `bodies.restore`, `fractures.adopt`, `explosives.adopt(&save, &bodies)`. It continues bit for bit, lit fuses
and waiting chains included. The blasts of the last step are not saved.

What decides is names and structure, not balance: damage, radius, impulse and the other numbers may change and old
saves still load with the new values (a fuse lit longer than the new one is shortened to it). E1302, changing
nothing: another list of explosive names, a lit fuse on a kind that has none now, or a damaged save.

`story-engine check` cannot verify damage kind, sound and event names (the game supplies those lists), and effect names
only when `effects/*.ron` is among the checked paths. It says so in its report; the game's loader checks them.

## Known limits

- Pieces that come loose in a step have no body until `Fractures::step`, so a second blast in the same step does not
  push them, and does not break more of the same object.
- `StaticWorld` triangles and solids have no material: a static window shields like a wall.

## Cost

`cargo run --release -p story-engine --example explosives_bench` (add `-- walls` for two crossing walls that hide most
bodies): 8 grenades in one step among 128 awake boxes and 8 breakable panels of 24 pieces, 500 runs, 8 threads, load
average 8 to 9 from other work, 0 allocations.

| | mean | p99 | worst |
|---|---:|---:|---:|
| `Explosives::step`, open | 1.79 ms | 2.37 ms | 2.68 ms |
| `Explosives::step`, walls | 2.30 ms | 3.36 ms | 3.72 ms |
| with `Bodies::step` and `Fractures::step`, open | 2.81 ms | 3.65 ms | 4.07 ms |
| with `Bodies::step` and `Fractures::step`, walls | 3.29 ms | 4.65 ms | 4.75 ms |

## Example (compiled: `cargo run -p story-engine --example explosives`)

```rust
//! A grenade sets off a row of barrels; a wall protects one of two targets.
//! Run: cargo run -p story-engine --example explosives
use story_engine::core::names::Names;
use story_engine::combat::{BlastScene, Damage, ExplosiveSet, Explosives, NOBODY};
use story_engine::core::event::EventQueue;
use story_engine::core::pool::WhenFull;
use story_engine::fracture::Fractures;
use story_engine::physics::{Bodies, BodiesConfig, BodyDesc, Collider, Pose, Shape, StaticWorld};
use glam::Vec3;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Loading: the only part that allocates. The game lists what its files may name.
    let names = Names {
        kinds: &["bullet", "blast"],
        effects: &["flash"],
        sounds: &["boom", "crack"],
        events: &["alarm"],
            ..Names::NONE
        };
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/explosives");
    let set = ExplosiveSet::load_dir(dir, &names)?;
    let (barrel, grenade) = (set.id("barrel").expect("barrel.ron"), set.id("grenade").expect("grenade.ron"));
    let mut explosives = Explosives::new(set, 32);

    // A floor, and a wall 2 m high behind the row.
    let floor = Collider::new(0, Shape::cuboid(Vec3::new(20.0, 0.5, 20.0))?, Pose::at(Vec3::Y * -0.5));
    let wall = Collider::new(1, Shape::cuboid(Vec3::new(3.0, 1.0, 0.1))?, Pose::at(Vec3::new(8.0, 1.0, -1.5)));
    let world = StaticWorld::build(&[], &[floor, wall]);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut fractures = Fractures::new(64);
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    // Room for 8 blasts times the bodies in reach.
    let mut damage = EventQueue::<Damage>::new(1024, WhenFull::Reject);

    let drum = Shape::capsule(0.25, 0.9)?;
    for i in 0..10 {
        let at = Pose::at(Vec3::new(i as f32 * 1.0, 0.45, 0.0));
        let body = bodies.spawn(&BodyDesc::dynamic(drum.clone(), 300.0, at)?).expect("room in the pool");
        explosives.place(barrel, &bodies, body).expect("room for a charge");
    }
    let mut person = |x: f32, z: f32| {
        let pose = Pose::at(Vec3::new(x, 0.9, z));
        Ok::<_, Box<dyn std::error::Error>>(bodies.spawn(&BodyDesc::kinematic(Shape::capsule(0.35, 1.8)?, pose)))
    };
    let behind = person(8.0, -2.5)?.expect("room in the pool");
    let open = person(8.0, 2.5)?.expect("room in the pool");

    // The hand: hold, carry each step, throw.
    let hand = Vec3::new(-5.0, 1.6, 0.0);
    let charge = explosives.hold(grenade, NOBODY, hand).expect("room for a charge");
    let mut ball = BodyDesc::dynamic(Shape::sphere(0.05)?, 2000.0, Pose::at(hand))?;
    ball.velocity = Vec3::new(3.0, 2.0, 0.0);
    assert!(explosives.throw(charge, &mut bodies, &ball));

    let mut taken = [0.0; 2];
    for step in 1..=120 {
        bodies.step(&world, &mut impacts);
        for hit in impacts.drain() {
            explosives.impact(&bodies, &hit);
            fractures.impact(&mut bodies, &hit, 0.3);
        }
        // With a player: `player.knock(push)`.
        let _push = explosives.step(BlastScene {
            world: &world,
            bodies: &mut bodies,
            fractures: &mut fractures,
            damage: &mut damage,
            player: NOBODY,
        });
        // One place for the hits of all weapons, before anything spawns a body.
        for hit in damage.drain() {
            explosives.damage(&bodies, &hit);
            fractures.damage(&mut bodies, &hit, 0.3);
            for (i, who) in [behind, open].into_iter().enumerate() {
                if hit.target == Bodies::object(who) {
                    taken[i] += hit.amount;
                }
            }
        }
        fractures.step(&mut bodies);
        for b in explosives.blasts() {
            let kind = &explosives.set().all()[usize::from(b.kind)].name;
            let (effect, sound) = (names.effects[usize::from(b.effect)], names.sounds[usize::from(b.sound)]);
            println!("step {step}: {kind} at {:.1}, {effect}, {sound}, shake {}", b.position, b.shake.strength);
        }
        if explosives.waiting() > 0 {
            println!("step {step}: {} more in the next step", explosives.waiting());
        }
    }
    println!("damage in the open {:.0}, behind the wall {:.0}", taken[1], taken[0]);
    assert!(taken[0] == 0.0 && taken[1] > 100.0 && explosives.iter().count() == 0);
    Ok(())
}
```
