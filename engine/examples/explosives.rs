//! A grenade sets off a row of barrels; a wall protects one of two targets.
//! Run: cargo run -p angine-engine --example explosives
use angine_engine::combat::{BlastScene, Damage, ExplosiveNames, ExplosiveSet, Explosives, NOBODY};
use angine_engine::core::event::EventQueue;
use angine_engine::core::pool::WhenFull;
use angine_engine::fracture::Fractures;
use angine_engine::physics::{Bodies, BodiesConfig, BodyDesc, Collider, Pose, Shape, StaticWorld};
use glam::Vec3;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Loading: the only part that allocates. The game lists what its files may name.
    let names = ExplosiveNames {
        kinds: &["bullet", "blast"],
        effects: &["flash"],
        sounds: &["boom", "crack"],
        events: &["alarm"],
    };
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/explosives");
    let set = ExplosiveSet::load_dir(dir, &names).map_err(|e| format!("{e:?}"))?;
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
