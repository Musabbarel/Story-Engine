//! Rigid body timings. Run: cargo run --release -p angine-engine --example bodies_bench
use std::time::Instant;

use angine_engine::core::event::EventQueue;
use angine_engine::core::measure::{CountingAlloc, mean, percentile, section_begin, section_end};
use angine_engine::core::pool::WhenFull;
use angine_engine::physics::{Bodies, BodiesConfig, BodyDesc, Pose, Shape, StaticWorld, Triangle};
use glam::{Quat, Vec3};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// A floor of 1 m tiles with walls, 10 x 10 m.
fn ground() -> StaticWorld {
    let mut t = Vec::new();
    for x in -4..6 {
        for z in -4..6 {
            let [a, b, c, d] =
                [(0, 0), (0, 1), (1, 1), (1, 0)].map(|(i, j)| Vec3::new((x + i) as f32, 0.0, (z + j) as f32));
            t.extend([Triangle::new(a, b, c), Triangle::new(a, c, d)]);
        }
    }
    for (a, b) in
        [((-4.0, -4.0), (6.0, -4.0)), ((6.0, -4.0), (6.0, 6.0)), ((6.0, 6.0), (-4.0, 6.0)), ((-4.0, 6.0), (-4.0, -4.0))]
    {
        let [p, q] = [a, b].map(|(x, z): (f32, f32)| Vec3::new(x, 0.0, z));
        let up = Vec3::Y * 8.0;
        t.extend([Triangle::new(p, q, q + up), Triangle::new(p, q + up, p + up)]);
    }
    StaticWorld::build(&t, &[])
}

/// 0..1, the same on every run.
fn unit(i: usize) -> f32 {
    ((i as f64 + 1.0) * 0.618_033_988_75).fract() as f32
}

fn main() {
    let cube = Shape::cuboid(Vec3::splat(0.25)).expect("valid");
    let hull = Shape::hull(&[
        Vec3::new(0.3, 0.0, 0.0),
        Vec3::new(-0.3, 0.0, 0.05),
        Vec3::new(0.0, 0.28, 0.0),
        Vec3::new(0.05, -0.28, 0.0),
        Vec3::new(0.0, 0.05, 0.3),
        Vec3::new(0.0, 0.0, -0.3),
        Vec3::new(0.2, 0.2, 0.2),
        Vec3::new(-0.2, -0.2, -0.2),
        Vec3::new(0.2, -0.2, 0.2),
        Vec3::new(-0.2, 0.2, -0.2),
    ])
    .expect("valid");
    let shapes = [cube.clone(), hull, Shape::sphere(0.25).expect("valid"), Shape::capsule(0.18, 0.7).expect("valid")];
    println!(
        "{:<34} {:>8} {:>8} {:>8} {:>6} {:>9} {:>7}",
        "", "mean us", "p50 us", "p99 us", "awake", "contacts", "allocs"
    );
    for (name, stack, mixed) in [
        ("128 boxes, 16 stacks of 8", true, false),
        ("128 boxes, pile", false, false),
        ("128 mixed shapes, pile", false, true),
    ] {
        let world = ground();
        let mut bodies = Bodies::new(BodiesConfig { bodies: 256, ..Default::default() });
        let mut impacts = EventQueue::new(256, WhenFull::RecycleOldest);
        let mut all = Vec::new();
        for i in 0..128 {
            let (column, level) = (i % 16, i / 16);
            let (at, turn) = if stack {
                (
                    Vec3::new((column % 4) as f32 * 1.2, 0.25 + level as f32 * 0.5, (column / 4) as f32 * 1.2),
                    Quat::IDENTITY,
                )
            } else {
                let jitter = Vec3::new(unit(i), 0.0, unit(i + 500)) * 0.2;
                let at = Vec3::new((column % 4) as f32 * 0.55, 0.5 + level as f32 * 0.7, (column / 4) as f32 * 0.55);
                (at + jitter, Quat::from_rotation_y(unit(i + 90) * 6.0) * Quat::from_rotation_x(unit(i + 50)))
            };
            let shape = if mixed { &shapes[i % 4] } else { &cube };
            let desc = BodyDesc::dynamic(shape.clone(), 650.0, Pose::new(at, turn)).expect("valid");
            all.push(bodies.spawn(&desc).expect("room"));
        }
        let keep_awake = |bodies: &mut Bodies, _: usize| all.iter().for_each(|&b| bodies.set_awake(b));
        let mut times = Vec::with_capacity(1200);
        let (mut awake, mut contacts) = (usize::MAX, 0);
        for i in 0..1320 {
            keep_awake(&mut bodies, i);
            section_begin();
            let start = Instant::now();
            bodies.step(&world, &mut impacts);
            let time = start.elapsed().as_nanos() as f64 / 1000.0;
            assert_eq!(section_end(), 0, "a step allocated");
            impacts.clear();
            // The first two seconds are the fall.
            if i >= 120 {
                times.push(time);
                awake = awake.min(bodies.stats().awake);
                contacts += bodies.stats().contacts;
            }
        }
        assert_eq!(bodies.stats().dropped_contacts, 0);
        report(name, &times, awake, contacts / times.len());
        let mut times = Vec::with_capacity(1200);
        (0..300).for_each(|_| bodies.step(&world, &mut impacts));
        for _ in 0..1200 {
            let start = Instant::now();
            bodies.step(&world, &mut impacts);
            times.push(start.elapsed().as_nanos() as f64 / 1000.0);
        }
        report("  the same, left alone", &times, bodies.stats().awake, bodies.stats().contacts);
    }
    spawn_burst(&shapes[1]);
}

/// Bursts of 32 hull pieces into a full pool, so that each spawn also removes a sleeping piece.
fn spawn_burst(hull: &Shape) {
    let world = ground();
    let mut bodies = Bodies::new(BodiesConfig { bodies: 128, ..Default::default() });
    let mut impacts = EventQueue::new(256, WhenFull::RecycleOldest);
    let pieces: Vec<BodyDesc> = (0..32)
        .map(|i| {
            let at = Vec3::new((i % 4) as f32, 0.5 + (i / 16) as f32, (i / 4 % 4) as f32) * 0.7;
            let mut d = BodyDesc::dynamic(hull.clone(), 2400.0, Pose::at(at)).expect("valid");
            (d.piece, d.velocity) = (true, Vec3::new(at.x - 1.0, 2.0, at.z - 1.0));
            d
        })
        .collect();
    let mut times = Vec::new();
    for burst in 0..40 {
        section_begin();
        let start = Instant::now();
        let spawned = pieces.iter().filter(|p| bodies.spawn(p).is_some()).count();
        let time = start.elapsed().as_nanos() as f64 / 1000.0;
        assert_eq!((section_end(), spawned), (0, 32));
        if burst >= 4 {
            times.push(time);
        }
        for _ in 0..600 {
            bodies.step(&world, &mut impacts);
            impacts.clear();
        }
    }
    report("spawn 32 pieces, recycle 32", &times, bodies.stats().awake, bodies.stats().contacts);
}

fn report(name: &str, times: &[f64], awake: usize, contacts: usize) {
    let (mean, mid, high) = (mean(times), percentile(times, 50.0), percentile(times, 99.0));
    println!("{name:<34} {mean:>8.1} {mid:>8.1} {high:>8.1} {awake:>6} {contacts:>9} {:>7}", 0);
}
