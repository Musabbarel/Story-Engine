//! Our rigid bodies against Rapier on equal scenes. Run:
//! cargo run --release -p story-engine-bench --example rapier
//!
//! Both sides: 60 Hz, one thread, same shapes, density, friction, gravity and start poses, sleeping off
//! while measuring. Solver settings are each engine's defaults. The two engines take turns step by
//! step, so other load on the machine hits both alike.
use std::time::Instant;

use glam::{Quat, Vec3};
use rapier3d::prelude as rapier;
use story_engine::core::event::EventQueue;
use story_engine::core::measure::{mean, percentile};
use story_engine::core::pool::{Handle, WhenFull};
use story_engine::physics::{Bodies, BodiesConfig, Body, BodyDesc, Pose, Shape, StaticWorld, Triangle};

const HULL: [[f32; 3]; 10] = [
    [0.3, 0.0, 0.0],
    [-0.3, 0.0, 0.05],
    [0.0, 0.28, 0.0],
    [0.05, -0.28, 0.0],
    [0.0, 0.05, 0.3],
    [0.0, 0.0, -0.3],
    [0.2, 0.2, 0.2],
    [-0.2, -0.2, -0.2],
    [0.2, -0.2, 0.2],
    [-0.2, 0.2, -0.2],
];

#[derive(Clone, Copy)]
enum Kind {
    Box(f32),
    Hull,
    Ball,
    Capsule,
}

struct Scene {
    name: &'static str,
    bodies: Vec<(Kind, Vec3, Quat)>,
}

fn unit(i: usize) -> f32 {
    ((i as f64 + 1.0) * 0.618_033_988_75).fract() as f32
}

fn scenes() -> Vec<Scene> {
    let pile = |mixed: bool| {
        let one = |i: usize| {
            let (column, level) = (i % 16, i / 16);
            let jitter = Vec3::new(unit(i), 0.0, unit(i + 500)) * 0.2;
            let at = Vec3::new((column % 4) as f32 * 0.55, 0.5 + level as f32 * 0.7, (column / 4) as f32 * 0.55);
            let turn = Quat::from_rotation_y(unit(i + 90) * 6.0) * Quat::from_rotation_x(unit(i + 50));
            let kind = [Kind::Box(0.25), Kind::Hull, Kind::Ball, Kind::Capsule][if mixed { i % 4 } else { 0 }];
            (kind, at + jitter, turn)
        };
        (0..128).map(one).collect()
    };
    let stacks = (0..128)
        .map(|i| {
            let (column, level) = (i % 16, (i / 16) as f32);
            let at = Vec3::new((column % 4) as f32 * 1.2, 0.25 + level * 0.5, (column / 4) as f32 * 1.2);
            (Kind::Box(0.25), at, Quat::IDENTITY)
        })
        .collect();
    let tower = (0..10).map(|i| (Kind::Box(0.5), Vec3::new(0.3, 0.5 + i as f32, 0.2), Quat::IDENTITY)).collect();
    vec![
        Scene { name: "128 boxes, 16 stacks of 8", bodies: stacks },
        Scene { name: "128 boxes, pile", bodies: pile(false) },
        Scene { name: "128 mixed shapes, pile", bodies: pile(true) },
        Scene { name: "tower of 10 boxes", bodies: tower },
    ]
}

/// Floor of 1 m tiles with walls, 10 x 10 m.
fn ground() -> Vec<[Vec3; 3]> {
    let mut t = Vec::new();
    for x in -4..6 {
        for z in -4..6 {
            let [a, b, c, d] =
                [(0, 0), (0, 1), (1, 1), (1, 0)].map(|(i, j)| Vec3::new((x + i) as f32, 0.0, (z + j) as f32));
            t.extend([[a, b, c], [a, c, d]]);
        }
    }
    let corners = [(-4.0, -4.0), (6.0, -4.0), (6.0, 6.0), (-4.0, 6.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    for i in 0..4 {
        let (p, q, up) = (corners[i], corners[(i + 1) % 4], Vec3::Y * 8.0);
        t.extend([[p, q, q + up], [p, q + up, p + up]]);
    }
    t
}

struct Ours {
    world: StaticWorld,
    bodies: Bodies,
    impacts: EventQueue<story_engine::physics::Impact>,
    all: Vec<Handle<Body>>,
}

fn ours(scene: &Scene) -> Ours {
    let triangles: Vec<_> = ground().iter().map(|t| Triangle::new(t[0], t[1], t[2])).collect();
    let mut bodies = Bodies::new(BodiesConfig::default());
    let hull = Shape::hull(&HULL.map(Vec3::from)).expect("valid");
    let all = scene
        .bodies
        .iter()
        .map(|&(kind, at, turn)| {
            let shape = match kind {
                Kind::Box(h) => Shape::cuboid(Vec3::splat(h)).expect("valid"),
                Kind::Hull => hull.clone(),
                Kind::Ball => Shape::sphere(0.25).expect("valid"),
                Kind::Capsule => Shape::capsule(0.18, 0.7).expect("valid"),
            };
            let mut desc = BodyDesc::dynamic(shape, 650.0, Pose::new(at, turn)).expect("valid");
            desc.spin_damping = 0.5;
            bodies.spawn(&desc).expect("room")
        })
        .collect();
    let impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    Ours { world: StaticWorld::build(&triangles, &[]), bodies, impacts, all }
}

fn theirs(scene: &Scene) -> (rapier::PhysicsWorld, Vec<rapier::RigidBodyHandle>) {
    let mut w = rapier::PhysicsWorld::default();
    let v = |p: Vec3| rapier::Vector::new(p.x, p.y, p.z);
    let points: Vec<_> = ground().iter().flatten().map(|&p| v(p)).collect();
    let faces: Vec<_> = (0..points.len() as u32 / 3).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect();
    let flags = rapier::TriMeshFlags::FIX_INTERNAL_EDGES | rapier::TriMeshFlags::MERGE_DUPLICATE_VERTICES;
    let mesh = rapier::ColliderBuilder::trimesh_with_flags(points, faces, flags).expect("valid").friction(0.6);
    w.insert(rapier::RigidBodyBuilder::fixed(), mesh);
    let hull: Vec<_> = HULL.iter().map(|&p| v(p.into())).collect();
    let all = scene
        .bodies
        .iter()
        .map(|&(kind, at, turn)| {
            let shape = match kind {
                Kind::Box(h) => rapier::ColliderBuilder::cuboid(h, h, h),
                Kind::Hull => rapier::ColliderBuilder::convex_hull(&hull).expect("valid"),
                Kind::Ball => rapier::ColliderBuilder::ball(0.25),
                Kind::Capsule => rapier::ColliderBuilder::capsule_y(0.17, 0.18),
            };
            let turn = turn.to_scaled_axis();
            let body = rapier::RigidBodyBuilder::dynamic()
                .translation(v(at))
                .rotation(v(turn))
                .angular_damping(0.5)
                .can_sleep(false);
            w.insert(body, shape.density(650.0).friction(0.6)).0
        })
        .collect();
    (w, all)
}

fn main() {
    println!(
        "{:<28} {:<8} {:>8} {:>8} {:>8}   {:>9} {:>9} {:>9}",
        "", "", "mean us", "p50 us", "p99 us", "fastest", "sank mm", "moved mm"
    );
    for scene in scenes() {
        let tower = scene.bodies.len() == 10;
        let (steps, warm) = if tower { (3660, 60) } else { (1320, 120) };
        let mut a = ours(&scene);
        let (mut b, others) = theirs(&scene);
        let (mut ta, mut tb) = (Vec::new(), Vec::new());
        for i in 0..steps {
            a.all.iter().for_each(|&h| a.bodies.set_awake(h));
            let start = Instant::now();
            a.bodies.step(&a.world, &mut a.impacts);
            let mid = Instant::now();
            b.step();
            let end = Instant::now();
            a.impacts.clear();
            if i >= warm {
                ta.push((mid - start).as_nanos() as f64 / 1e3);
                tb.push((end - mid).as_nanos() as f64 / 1e3);
            }
        }
        let place_a: Vec<Vec3> = a.all.iter().map(|&h| a.bodies.get(h).expect("live").center()).collect();
        let place_b: Vec<Vec3> =
            others.iter().map(|&h| b.bodies[h].translation()).map(|p| Vec3::new(p.x, p.y, p.z)).collect();
        for (name, t, place) in [("ours", ta, place_a), ("rapier", tb, place_b)] {
            // Only the standing scenes have a place to compare with.
            let (mut sank, mut moved) = (0.0f32, 0.0f32);
            for (p, (_, start, _)) in place.iter().zip(&scene.bodies) {
                sank = sank.max(start.y - p.y);
                moved = moved.max(Vec3::new(p.x - start.x, 0.0, p.z - start.z).length());
            }
            let fastest = t.iter().copied().fold(f64::INFINITY, f64::min);
            let (mean, mid, high) = (mean(&t), percentile(&t, 50.0), percentile(&t, 99.0));
            print!("{:<28} {name:<8} {mean:>8.1} {mid:>8.1} {high:>8.1}   {fastest:>9.1}", scene.name);
            if scene.name.contains("pile") {
                println!(" {:>9} {:>9}", "-", "-");
            } else {
                println!(" {:>9.2} {:>9.2}", sank * 1e3, moved * 1e3);
            }
        }
    }
}
