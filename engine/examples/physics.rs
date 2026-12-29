//! Physics example: a bullet, a sword swing and a walking character. Run: cargo run -p angine-engine --example physics
use angine_engine::core::error::AngineError;
use angine_engine::physics::{
    Character, CharacterConfig, CharacterInput, Collider, Filter, Hit, Layers, ObjectId, Pose, Scene, Shape,
    StaticWorld, SurfaceId, Triangle,
};
use glam::{Vec2, Vec3};

const ENEMY: Layers = Layers(1 << 1);

fn main() -> Result<(), AngineError> {
    // Loading: the only part that allocates.
    let [a, b, c, d] = [(-20.0, -20.0), (-20.0, 20.0), (20.0, 20.0), (20.0, -20.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    let floor = [Triangle::new(a, b, c), Triangle::new(a, c, d)];
    let mut step = Collider::new(0, Shape::cuboid(Vec3::new(1.0, 0.1, 1.0))?, Pose::at(Vec3::new(3.0, 0.1, 0.0)));
    step.surface = SurfaceId(4);
    let world = StaticWorld::build(&floor, &[step]);

    let mut enemy = Collider::new(77, Shape::capsule(0.4, 1.8)?, Pose::at(Vec3::new(0.0, 0.9, 5.0)));
    enemy.layers = ENEMY;
    let moving = [enemy];
    let scene = Scene { world: &world, moving: &moving };

    // Bullet: one ray from the old to the new position.
    let hit = scene.raycast(Vec3::new(0.0, 1.2, 0.0), Vec3::Z, 400.0 / 60.0, Filter::ALL).expect("in range");
    assert_eq!(hit.object, ObjectId::Moving(77));
    println!("bullet hit {:?} after {:.2} m", hit.object, hit.distance);

    // Sword: sweep the blade, see enemies only, collect up to 8 of them.
    let blade = Shape::capsule(0.05, 1.0)?;
    let mut hits = [Hit::NONE; 8];
    let n = scene.sweep_all(&blade, Pose::at(Vec3::new(-1.0, 1.0, 4.7)), Vec3::X, 2.0, ENEMY, &mut hits);
    assert_eq!(hits[..n].len(), 1);

    // Character: one call per fixed 60 Hz step.
    let mut player = Character::new(CharacterConfig::default(), Vec3::ZERO)?;
    for _ in 0..40 {
        let events = player.step(scene, CharacterInput { walk: Vec2::X, ..Default::default() });
        if events.landed {
            println!("landed");
        }
    }
    let ground = player.ground().expect("standing on the step");
    assert_eq!(ground.surface, SurfaceId(4));
    println!("player at {:.2}, standing on {:?}", player.position, ground.object);
    Ok(())
}
