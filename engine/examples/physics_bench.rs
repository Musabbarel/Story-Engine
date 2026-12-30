//! Query and character timings. Run: cargo run --release -p angine-engine --example physics_bench
use std::time::Instant;

use angine_engine::core::measure::{CountingAlloc, mean, percentile, section_begin, section_end};
use angine_engine::physics::{
    Bodies, BodiesConfig, BodyDesc, Character, CharacterConfig, CharacterInput, Collider, Filter, Overlap, Pose, Scene,
    Shape, StaticWorld, Triangle,
};
use glam::{Vec2, Vec3};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const GRID: usize = 224;
const SAMPLES: usize = 100_000;

/// Hilly ground, 224 x 224 m.
fn ground(x: f32, z: f32) -> Vec3 {
    Vec3::new(x, (x * 0.21).sin() * 1.6 + (z * 0.17).cos() * 1.3 + (x * 1.3 + z * 0.9).sin() * 0.12, z)
}

/// Halton-like low discrepancy numbers in 0..1: no random crate, same samples on every run.
fn unit(i: usize, axis: usize) -> f32 {
    let step = [0.754_877_666_2, 0.569_840_291, 0.438_579_1, 0.324_717_9][axis];
    ((i as f64 + 1.0) * step).fract() as f32
}

fn report(name: &str, mut run: impl FnMut(usize) -> bool) {
    let mut times = Vec::with_capacity(SAMPLES);
    let mut hits = 0;
    (0..SAMPLES / 10).for_each(|i| _ = run(i));
    section_begin();
    for i in 0..SAMPLES {
        let start = Instant::now();
        hits += usize::from(run(i));
        times.push(start.elapsed().as_nanos() as f64 / 1000.0);
    }
    let allocs = section_end();
    let share = 100 * hits / SAMPLES;
    println!("{name:<44} {:>8.3} {:>8.3} {share:>5}% {allocs:>7}", mean(&times), percentile(&times, 99.0));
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
    let crate_shape = Shape::cuboid(Vec3::splat(0.5)).expect("valid size");
    let solids: Vec<Collider> = (0..2000)
        .map(|i| {
            let at = ground(unit(i, 0) * GRID as f32, unit(i, 1) * GRID as f32);
            Collider::new(i as u32, crate_shape.clone(), Pose::at(at))
        })
        .collect();
    let start = Instant::now();
    let world = StaticWorld::build(&triangles, &solids);
    println!(
        "{} triangles, {} boxes, built in {:.1} ms",
        triangles.len(),
        solids.len(),
        start.elapsed().as_secs_f64() * 1e3
    );
    let moving: Vec<Collider> = (0..128)
        .map(|i| {
            let at = ground(unit(i, 2) * GRID as f32, unit(i, 3) * GRID as f32) + Vec3::Y;
            Collider::new(i as u32, crate_shape.clone(), Pose::at(at))
        })
        .collect();
    let empty = Scene { world: &world, moving: &[] };
    let full = Scene { world: &world, moving: &moving };

    // Eye height, slightly downwards to slightly upwards: how a player looks and shoots.
    let from = |i: usize| ground(unit(i, 0) * 200.0 + 10.0, unit(i, 1) * 200.0 + 10.0) + Vec3::Y * 1.7;
    let look = |i: usize| {
        let (sin, cos) = (unit(i, 2) * std::f32::consts::TAU).sin_cos();
        Vec3::new(cos, unit(i, 3) * 0.6 - 0.4, sin)
    };
    let capsule = Shape::capsule(0.35, 1.8).expect("valid size");
    let ball = Shape::sphere(0.2).expect("valid size");
    let hull = Shape::hull(&[Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::Z, Vec3::NEG_Z, Vec3::NEG_Y]).expect("valid hull");

    println!("{:<44} {:>8} {:>8} {:>6} {:>7}", "", "mean us", "p99 us", "hits", "allocs");
    report("ray 100 m", |i| empty.raycast(from(i), look(i), 100.0, Filter::ALL).is_some());
    report("ray 100 m, 128 moving boxes", |i| full.raycast(from(i), look(i), 100.0, Filter::ALL).is_some());
    let sweep = |s: &Shape, i, dir, max| empty.sweep(s, Pose::at(from(i)), dir, max, Filter::ALL).is_some();
    report("sphere sweep 10 m", |i| sweep(&ball, i, look(i), 10.0));
    report("capsule sweep 10 m", |i| sweep(&capsule, i, look(i), 10.0));
    report("capsule sweep 0.1 m", |i| sweep(&capsule, i, look(i), 0.1));
    report("box sweep 10 m", |i| sweep(&crate_shape, i, look(i), 10.0));
    report("hull sweep 10 m", |i| sweep(&hull, i, look(i), 10.0));
    report("capsule overlap", |i| {
        let down = Vec3::Y * unit(i, 3);
        empty.overlap(&capsule, Pose::at(from(i) - down), Filter::ALL, &mut [Overlap::NONE; 8]) > 0
    });

    let mut bodies = Bodies::new(BodiesConfig::default());
    for c in &moving {
        bodies.spawn(&BodyDesc::fixed(c.shape().clone(), c.pose())).expect("room");
    }
    let mut character = Character::new(CharacterConfig::default(), from(0), &mut bodies).expect("valid config");
    let mut on_ground = 0;
    report("character step, 128 moving boxes", |i| {
        // A new heading every second, turned back towards the middle near the border.
        let p = character.position - Vec3::splat(GRID as f32 * 0.5);
        let home = p.x.abs().max(p.z.abs()) > 90.0;
        let heading = Vec2::from_angle(unit(i / 60, 2) * std::f32::consts::TAU);
        let walk = if home { -Vec2::new(p.x, p.z).normalize() } else { heading };
        character.step(&world, &mut bodies, CharacterInput { walk, jump: i % 200 == 0, ..Default::default() });
        on_ground += usize::from(character.ground().is_some());
        character.ground().is_some()
    });
    assert!(on_ground > 0);
}
