//! 8 explosions in one step among 128 awake bodies and 8 breakable objects.
//! Run: cargo run --release -p story-engine --example explosives_bench
use std::time::Instant;

use glam::Vec3;
use story_engine::combat::{BlastScene, Damage, ExplosiveSet, Explosives, ExplosivesStats, NOBODY};
use story_engine::core::event::EventQueue;
use story_engine::core::measure::{CountingAlloc, max, mean, percentile, section_begin, section_end};
use story_engine::core::names::Names;
use story_engine::core::pool::WhenFull;
use story_engine::fracture::{Definition, Fractures, Material, Record};
use story_engine::physics::{Bodies, BodiesConfig, BodyDesc, Pose, Shape, StaticWorld, Triangle};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const RUNS: usize = 500;

/// A panel of 6 x 4 pieces of 0.3 m, anchored at the bottom.
fn panel(bodies: &mut Bodies, fractures: &mut Fractures, at: Vec3, material: Material) {
    let shape = Shape::cuboid(Vec3::new(0.9, 0.6, 0.05)).expect("valid");
    let body = bodies.spawn(&BodyDesc::fixed(shape, Pose::at(at))).expect("room");
    let center = |i: usize| Vec3::new((i % 6) as f32 * 0.3 - 0.75, (i / 6) as f32 * 0.3 - 0.45, 0.0);
    let hulls: Vec<[Vec3; 8]> = (0..24)
        .map(|i| {
            std::array::from_fn(|j| {
                let sign = |bit: usize| (j >> bit & 1) as f32 * 2.0 - 1.0;
                center(i) + Vec3::new(sign(0) * 0.15, sign(1) * 0.15, sign(2) * 0.05)
            })
        })
        .collect();
    let next = |i: usize, j: usize| (center(i).distance(center(j)) - 0.3).abs() < 0.01;
    let pieces: Vec<Record> = (0..24)
        .map(|i| Record {
            mesh: i as u32,
            hull: &hulls[i],
            center: center(i),
            radius: 0.22,
            mass: 16.0,
            neighbours: (0..24).filter(|j| next(i, *j)).map(|j| 1 << j).sum(),
        })
        .collect();
    let d = Definition { mesh: 0, material, threshold: None, anchors: 0b11_1111, break_event: None, pieces: &pieces };
    fractures.add(bodies, body, d).expect("valid");
}

fn load() -> String {
    std::fs::read_to_string("/proc/loadavg").unwrap_or_else(|_| "unknown".into()).trim().into()
}

fn main() {
    let names =
        Names { kinds: &["blast"], effects: &["flash"], sounds: &["boom", "crack"], events: &["alarm"], ..Names::NONE };
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/explosives");
    let set = ExplosiveSet::load_dir(dir, &names).expect("valid files");
    let grenade = set.id("grenade").expect("grenade.ron");
    let corner = |x: f32, z: f32| Vec3::new(x * 20.0, 0.0, z * 20.0);
    let [a, b, c, d] = [corner(-1.0, -1.0), corner(-1.0, 1.0), corner(1.0, 1.0), corner(1.0, -1.0)];
    let mut triangles = vec![Triangle::new(a, b, c), Triangle::new(a, c, d)];
    // `walls`: two crossing walls as well, so that most of the bodies are hidden from each blast.
    if std::env::args().any(|a| a == "walls") {
        for along in [Vec3::X, Vec3::Z] {
            let (p, q, up) = (along * -5.0, along * 5.0, Vec3::Y * 3.0);
            let off = Vec3::new(0.05, 0.0, 0.05);
            triangles.extend([[p, q, q + up], [p, q + up, p + up]].map(|t| {
                let [a, b, c] = t.map(|v| v + off);
                Triangle::new(a, b, c)
            }));
        }
    }
    let world = StaticWorld::build(&triangles, &[]);
    let cube = Shape::cuboid(Vec3::splat(0.2)).expect("valid");

    println!("load average before: {}", load());
    let (mut blast, mut whole, mut allocations, mut hits, mut awake) = (Vec::new(), Vec::new(), 0, 0, usize::MAX);
    for _ in 0..RUNS {
        let mut bodies = Bodies::new(BodiesConfig { bodies: 768, contacts: 8192, ..Default::default() });
        let mut fractures = Fractures::new(256);
        let mut explosives = Explosives::new(set.clone(), 32);
        let mut impacts = EventQueue::new(1024, WhenFull::RecycleOldest);
        let mut damage = EventQueue::<Damage>::new(2048, WhenFull::Reject);
        for i in 0..128 {
            let at =
                Vec3::new((i % 8) as f32 * 0.7 - 2.5, 0.25 + (i / 64) as f32 * 0.45, (i / 8 % 8) as f32 * 0.7 - 2.5);
            bodies.spawn(&BodyDesc::dynamic(cube.clone(), 500.0, Pose::at(at)).expect("valid")).expect("room");
        }
        for i in 0..8 {
            let at = Vec3::new((i % 4) as f32 * 2.0 - 3.0, 0.61, if i < 4 { -3.4 } else { 3.4 });
            let material = [Material::Glass, Material::Wood, Material::Brick, Material::Concrete][i % 4];
            panel(&mut bodies, &mut fractures, at, material);
        }
        for step in 0..10 {
            if step == 9 {
                for i in 0..8 {
                    let at = Vec3::new((i % 4) as f32 * 1.4 - 2.1, 1.2, (i / 4) as f32 * 2.8 - 1.4);
                    let h = explosives.hold(grenade, NOBODY, at).expect("room");
                    explosives.detonate(h);
                }
            }
            section_begin();
            let start = Instant::now();
            bodies.step(&world, &mut impacts);
            for hit in impacts.drain() {
                explosives.impact(&bodies, &hit);
                fractures.impact(&mut bodies, &hit, 0.3);
            }
            let from = Instant::now();
            explosives.step(BlastScene {
                world: &world,
                bodies: &mut bodies,
                fractures: &mut fractures,
                damage: &mut damage,
                player: NOBODY,
            });
            let took = from.elapsed();
            let count = damage.drain().count();
            fractures.step(&mut bodies);
            let all = start.elapsed();
            allocations += section_end();
            if step == 9 {
                blast.push(took.as_secs_f64() * 1e3);
                whole.push(all.as_secs_f64() * 1e3);
                hits += count;
                awake = awake.min(bodies.stats().awake);
                assert_eq!(explosives.blasts().len(), 8);
                assert_eq!(explosives.stats(), ExplosivesStats::default());
                assert!((0..8).all(|i| fractures.detached(i) != 0));
            }
        }
    }
    println!("load average after:  {}", load());
    println!(
        "{RUNS} runs, at least {awake} awake bodies, {} damage events per run, {allocations} allocations",
        hits / RUNS
    );
    for (name, v) in [("Explosives::step", &blast), ("bodies + blasts + fractures", &whole)] {
        println!("{name:<28} mean {:.3} ms, p99 {:.3} ms, worst {:.3} ms", mean(v), percentile(v, 99.0), max(v));
    }
}
