//! Physics example: falling crates, a door, a bullet, a sword and a walking character.
//! Run: cargo run -p angine-engine --example physics
use angine_engine::core::error::AngineError;
use angine_engine::core::event::EventQueue;
use angine_engine::core::pool::WhenFull;
use angine_engine::physics::{
    Bodies, BodiesConfig, BodyDesc, Character, CharacterConfig, CharacterInput, Filter, Hit, JointDesc, Layers,
    Material, Pose, Radians, Scene, Shape, StaticWorld, SurfaceId, Triangle,
};
use glam::{Vec2, Vec3};

const ENEMY: Layers = Layers(1 << 1);
const RUBBER: SurfaceId = SurfaceId(4);

fn main() -> Result<(), AngineError> {
    // Loading: the only part that allocates.
    let [a, b, c, d] = [(-20.0, -20.0), (-20.0, 20.0), (20.0, 20.0), (20.0, -20.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    let world = StaticWorld::build(&[Triangle::new(a, b, c), Triangle::new(a, c, d)], &[]);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    bodies.set_material(RUBBER, Material { friction: 0.9, bounce: 0.7 });

    let mut ball = BodyDesc::dynamic(Shape::sphere(0.2)?, 400.0, Pose::at(Vec3::new(-3.0, 2.0, 0.0)))?;
    ball.surface = RUBBER;
    let ball = bodies.spawn(&ball).expect("room in the pool");

    // A door of 0.9 x 2 m that opens to 100 degrees and stays where it is left.
    let door_shape = Shape::cuboid(Vec3::new(0.45, 1.0, 0.03))?;
    let door = BodyDesc::dynamic(door_shape, 650.0, Pose::at(Vec3::new(0.45, 1.02, -4.0)))?;
    let door = bodies.spawn(&door).expect("room in the pool");
    let hinge = JointDesc::hinge(Vec3::new(0.0, 1.02, -4.0), Vec3::Y)
        .limits(Radians::from_degrees(0.0), Radians::from_degrees(100.0))
        .friction(3.0);
    let hinge = bodies.join(door, None, hinge)?;
    bodies.apply_impulse(door, Vec3::NEG_Z * 40.0, Vec3::new(0.9, 1.0, -4.0));

    let mut enemy = BodyDesc::kinematic(Shape::capsule(0.4, 1.8)?, Pose::at(Vec3::new(0.0, 0.9, 5.0)));
    enemy.layers = ENEMY;
    let enemy = bodies.spawn(&enemy).expect("room in the pool");
    let mut player = Character::new(CharacterConfig::default(), Vec3::ZERO, &mut bodies)?;

    // One pass per fixed 60 Hz step: bodies first, then characters.
    for _ in 0..90 {
        bodies.step(&world, &mut impacts);
        for hit in impacts.drain() {
            let what = if hit.body == ball { "ball" } else { "something" };
            println!("{what} hit {:?} with {:.1} N s at {:.1} m/s", hit.other, hit.impulse, hit.speed);
        }
        player.step(&world, &mut bodies, CharacterInput { walk: Vec2::X, ..Default::default() });
    }
    println!("door open {:.0} degrees", bodies.hinge_angle(hinge).expect("a hinge").to_degrees());
    println!("player at {:.2}, standing: {}", player.position, player.ground().is_some());

    let scene = Scene { world: &world, moving: bodies.colliders() };
    // Bullet: one ray from the old to the new position. Skip whoever fired it.
    let filter = Filter { layers: Layers::ALL, exclude: Some(Bodies::object(player.body())) };
    let hit = scene.raycast(Vec3::new(0.0, 1.2, 0.0), Vec3::Z, 400.0 / 60.0, filter).expect("in range");
    assert_eq!(bodies.handle(hit.object), Some(enemy));
    println!("bullet hit the enemy after {:.2} m", hit.distance);

    // Sword: sweep the blade, see enemies only, collect up to 8 of them.
    let blade = Shape::capsule(0.05, 1.0)?;
    let mut hits = [Hit::NONE; 8];
    let n = scene.sweep_all(&blade, Pose::at(Vec3::new(-1.0, 1.0, 4.7)), Vec3::X, 2.0, ENEMY, &mut hits);
    assert_eq!(hits[..n].len(), 1);
    Ok(())
}
