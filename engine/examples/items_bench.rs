//! Step time of 256 live bullets. Run: cargo run --release -p story-engine --example items_bench
use std::time::Instant;

use glam::Vec3;
use story_engine::combat::{Ballistics, ClipInfo, Damage, ItemSet, Markers, NOBODY, SHOTS};
use story_engine::core::event::EventQueue;
use story_engine::core::measure::{CountingAlloc, max, mean, percentile, section_begin, section_end};
use story_engine::core::names::Names;
use story_engine::core::pool::WhenFull;
use story_engine::physics::{Collider, Pose, Scene, Shape, StaticWorld, Triangle};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const GRID: usize = 224;
const STEPS: usize = 6000;

/// Hilly ground, 224 x 224 m, as in `physics_bench`.
fn ground(x: f32, z: f32) -> Vec3 {
    Vec3::new(x, (x * 0.21).sin() * 1.6 + (z * 0.17).cos() * 1.3 + (x * 1.3 + z * 0.9).sin() * 0.12, z)
}

fn unit(i: usize, axis: usize) -> f32 {
    let step = [0.754_877_666_2, 0.569_840_291, 0.438_579_1, 0.324_717_9][axis];
    ((i as f64 + 1.0) * step).fract() as f32
}

fn main() {
    let mut triangles = Vec::new();
    for x in 0..GRID {
        for z in 0..GRID {
            let (x, z) = (x as f32, z as f32);
            let [a, b, c, d] = [ground(x, z), ground(x, z + 1.0), ground(x + 1.0, z + 1.0), ground(x + 1.0, z)];
            triangles.extend([Triangle::new(a, b, c), Triangle::new(a, c, d)]);
        }
    }
    let world = StaticWorld::build(&triangles, &[]);
    let shape = Shape::cuboid(Vec3::splat(0.5)).expect("valid size");
    let moving: Vec<Collider> = (0..50)
        .map(|i| {
            let at = ground(60.0 + unit(i, 2) * 100.0, 60.0 + unit(i, 3) * 100.0) + Vec3::Y;
            Collider::new(i as u32, shape.clone(), Pose::at(at))
        })
        .collect();
    let scene = Scene { world: &world, moving: &moving };

    let clips = ["d", "i", "u", "r", "h"].map(|name| ClipInfo { name, seconds: 0.5, markers: Markers::NONE });
    let names = Names { models: &["m"], sockets: &["s"], clips: &clips, kinds: &["bullet"], ..Names::NONE };
    let text = r#"(model: "m", socket: "s",
        clips: { "draw": "d", "idle": "i", "use": "u", "reload": "r", "holster": "h" },
        use: Shoot(damage: 1.0, kind: "bullet", speed: 300.0, gravity: 9.81, drag: 0.05, range: 500.0,
                   lifetime: 2.0, ricochet: 0.15, interval: 0.1, magazine: 30))"#;
    let set = ItemSet::parse(&[("gun", "gun.ron", text)], &names).expect("valid item");
    let gun = &set.all()[0];

    let mut ballistics = Ballistics::new(1);
    let mut damage = EventQueue::<Damage>::new(4096, WhenFull::Reject);
    let (mut times, mut hits, mut shots) = (Vec::with_capacity(STEPS), 0, 0);
    section_begin();
    for step in 0..STEPS + 120 {
        // Keep the pool full: replace every bullet that ended.
        while ballistics.bullets.len() < SHOTS {
            let from = ground(60.0 + unit(shots, 0) * 100.0, 60.0 + unit(shots, 1) * 100.0) + Vec3::Y * 1.7;
            let (sin, cos) = (unit(shots, 2) * std::f32::consts::TAU).sin_cos();
            let aim = Vec3::new(cos, unit(shots, 3) * 0.3 - 0.1, sin);
            ballistics.fire(scene, gun, from, aim, NOBODY, &mut damage);
            shots += 1;
        }
        let start = Instant::now();
        ballistics.step(scene, &mut damage);
        let took = start.elapsed().as_nanos() as f64 / 1000.0;
        let n = damage.drain().count();
        if step >= 120 {
            times.push(took);
            hits += n;
        }
    }
    let allocs = section_end();
    println!("{} triangles, {} moving boxes, {SHOTS} live bullets, {STEPS} steps", triangles.len(), moving.len());
    println!(
        "Ballistics::step us: mean {:.1} p99 {:.1} max {:.1}; {hits} hits, {shots} shots, allocations {allocs}",
        mean(&times),
        percentile(&times, 99.0),
        max(&times)
    );
    println!("rejected events: {}", damage.stats().rejected);
}
