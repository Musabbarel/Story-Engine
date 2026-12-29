//! Time a 512-body JSON checkpoint. Run with --release.
use angine_engine::{
    core::{event::EventQueue, pool::WhenFull},
    physics::*,
};
use glam::Vec3;
use std::time::Instant;
fn main() {
    let world = StaticWorld::build(&[], &[]);
    let mut bodies = Bodies::new(BodiesConfig { bodies: 512, contacts: 8192, ..Default::default() });
    let shape = Shape::cuboid(Vec3::splat(0.5)).unwrap();
    for i in 0..512 {
        let at = Vec3::new((i % 8) as f32, (i / 8 % 8) as f32, (i / 64) as f32);
        bodies.spawn(&BodyDesc::dynamic(shape.clone(), 500., Pose::at(at)).unwrap()).unwrap();
    }
    bodies.step(&world, &mut EventQueue::new(1, WhenFull::Skip));
    assert_eq!(bodies.stats().dropped_contacts, 0);
    let mut times = Vec::new();
    for _ in 0..21 {
        let start = Instant::now();
        let save = bodies.save();
        let capture = start.elapsed();
        let json = serde_json::to_vec(&save).unwrap();
        let write = start.elapsed();
        let saved = serde_json::from_slice(&json).unwrap();
        bodies.restore(&saved, &world).unwrap();
        times.push((write.as_micros(), capture.as_micros(), (start.elapsed() - write).as_micros(), json.len()));
    }
    times.sort();
    println!(
        "512 bodies, {} contacts, median by write (JSON incl capture us, capture us, read+restore us, bytes) {:?}",
        bodies.stats().contacts,
        times[10]
    );
}
