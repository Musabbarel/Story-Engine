use super::*;
use crate::core::event::EventQueue;
use crate::core::measure::{section_begin, section_end};
use crate::core::pool::{Handle, WhenFull};

/// A world, its bodies and the impacts of the last step.
struct Sim {
    world: StaticWorld,
    bodies: Bodies,
    impacts: EventQueue<Impact>,
    hits: Vec<Impact>,
}

impl Sim {
    fn new(world: StaticWorld) -> Self {
        let impacts = EventQueue::new(256, WhenFull::RecycleOldest);
        Self { world, bodies: Bodies::new(BodiesConfig::default()), impacts, hits: Vec::with_capacity(256) }
    }
    /// Flat ground made of 1 m triangles, so everything rests on seams.
    fn ground() -> Self {
        Self::new(StaticWorld::build(&grid(12, 0.0), &[]))
    }
    fn step(&mut self) {
        self.bodies.step(&self.world, &mut self.impacts);
        self.hits.clear();
        self.hits.extend(self.impacts.drain());
    }
    fn run(&mut self, steps: usize) {
        (0..steps).for_each(|_| self.step());
    }
    fn add(&mut self, shape: Shape, density: f32, pose: Pose) -> Handle<Body> {
        self.bodies.spawn(&BodyDesc::dynamic(shape, density, pose).unwrap()).unwrap()
    }
    fn at(&self, b: Handle<Body>) -> Vec3 {
        self.bodies.get(b).unwrap().pose().position()
    }
    fn velocity(&self, b: Handle<Body>) -> Vec3 {
        self.bodies.get(b).unwrap().velocity()
    }
    fn asleep(&self, b: Handle<Body>) -> bool {
        self.bodies.get(b).unwrap().is_asleep()
    }
}

fn grid(half: i32, y: f32) -> Vec<Triangle> {
    let mut t = Vec::new();
    for x in -half..half {
        for z in -half..half {
            let (x, z) = (x as f32, z as f32);
            quad(&mut t, v(x, y, z), v(x, y, z + 1.0), v(x + 1.0, y, z + 1.0), v(x + 1.0, y, z));
        }
    }
    t
}

fn cube(half: f32) -> Shape {
    Shape::cuboid(Vec3::splat(half)).unwrap()
}

/// An eight-cornered hull equal to the box, to test hulls against known results.
fn hull_box(half: Vec3) -> Shape {
    let corners: Vec<Vec3> = (0..8)
        .map(|i| half * v((i & 1) as f32 * 2.0 - 1.0, (i & 2) as f32 - 1.0, (i & 4) as f32 * 0.5 - 1.0))
        .collect();
    Shape::hull(&corners).unwrap()
}

#[test]
fn mass_of_known_solids() {
    let half = v(0.5, 0.25, 1.0);
    let (a, b) = (Shape::cuboid(half).unwrap().unit_mass(), hull_box(half).unit_mass());
    assert!((a.volume - 1.0).abs() < 1e-6 && (b.volume - 1.0).abs() < 1e-6);
    assert!(b.center.length() < 1e-6 && a.inertia.abs_diff_eq(b.inertia, 1e-6), "{a:?} {b:?}");
    assert!((a.inertia.x_axis.x - (4.0 + 0.25) / 12.0).abs() < 1e-6);
    // A moved hull has the same inertia about its own centre.
    let moved: Vec<Vec3> = [v(1.0, 0.0, 0.0), v(3.0, 0.0, 0.0), v(1.0, 3.0, 0.0), v(1.0, 0.0, 6.0)].to_vec();
    let m = Shape::hull(&moved).unwrap().unit_mass();
    assert!((m.volume - 6.0).abs() < 1e-5 && m.center.distance(v(1.5, 0.75, 1.5)) < 1e-5);
    // A long capsule approaches a rod: 1/12 m l^2.
    let rod = Shape::capsule(0.01, 10.0).unwrap().unit_mass();
    assert!((rod.inertia.x_axis.x / rod.volume - 100.0 / 12.0).abs() < 0.05);
    // A box built from two halves weighs and turns like the whole.
    let part = Shape::cuboid(v(0.25, 0.25, 1.0)).unwrap();
    let two =
        BodyDesc::dynamic(part.clone(), 100.0, Pose::at(Vec3::ZERO)).unwrap().with(part, Pose::at(v(0.5, 0.0, 0.0)));
    let (mass, center, inertia) = two.unwrap().mass();
    assert!((mass - 100.0).abs() < 1e-3 && center.distance(v(0.25, 0.0, 0.0)) < 1e-6);
    assert!(inertia.abs_diff_eq(a.inertia * 100.0, 1e-3));
}

#[test]
fn hull_faces_are_closed_and_point_out() {
    let mut rng = Rng(31);
    for _ in 0..100 {
        let n = 4 + (rng.next() % 28) as usize;
        let points: Vec<Vec3> = (0..n).map(|_| rng.vec(0.5)).collect();
        let Ok(shape) = Shape::hull(&points) else { continue };
        let mut edges = Vec::new();
        for _ in 0..200 {
            let dir = rng.vec(1.0).normalize();
            let (normal, corners) = shape.face(dir);
            let top = points.iter().map(|p| p.dot(normal)).fold(f32::MIN, f32::max);
            assert!(corners.len() >= 3 && corners.iter().all(|&i| points[i as usize].dot(normal) > top - 1e-4));
            for (i, &c) in corners.iter().enumerate() {
                edges.push((c, corners[(i + 1) % corners.len()]));
            }
            let [a, b, c] = [corners[0], corners[1], corners[2]].map(|i| points[i as usize]);
            assert!((b - a).cross(c - a).dot(normal) > 0.0, "clockwise face");
        }
        let m = shape.unit_mass();
        assert!(m.volume > 0.0 && shape.inner_radius() > 0.0);
    }
}

#[test]
fn free_fall_and_apex_match_the_formula() {
    let mut s = Sim::new(StaticWorld::default());
    let b = s.add(cube(0.5), 1000.0, Pose::at(Vec3::ZERO));
    s.bodies.set_velocity(b, v(3.0, 9.81, 0.0), Vec3::ZERO);
    s.run(60);
    // One second: x = 3, y = 9.81 - 4.905, less half a substep of integration error.
    let error = s.at(b) - v(3.0, 4.905, 0.0);
    assert!(error.length() < 0.025, "{error}");
}

#[test]
fn every_shape_rests_on_the_ground_and_sleeps() {
    let shapes = [
        (Shape::sphere(0.4).unwrap(), 0.4),
        (Shape::capsule(0.3, 1.4).unwrap(), 0.3),
        (Shape::cuboid(v(0.5, 0.3, 0.4)).unwrap(), 0.3),
        (hull_box(v(0.5, 0.3, 0.4)), 0.3),
    ];
    for (shape, height) in shapes {
        let mut s = Sim::ground();
        let lying = matches!(shape.0, crate::physics::shape::Kind::Capsule { .. });
        let turn = if lying { Quat::from_rotation_z(1.5707964) } else { Quat::IDENTITY };
        let b = s.add(shape.clone(), 700.0, Pose::new(v(0.1, height + 0.5, 0.2), turn));
        s.run(180);
        let at = s.at(b);
        assert!((at.y - height).abs() < 2e-3 && at.distance(v(0.1, at.y, 0.2)) < 0.02, "{shape:?} at {at}");
        assert!(s.asleep(b), "{shape:?} still awake, velocity {}", s.velocity(b));
    }
}

#[test]
fn stack_of_ten_stands() {
    check_stack_of_ten_stands(240);
}

#[test]
#[ignore = "large: see docs/ai/physics.md"]
fn large_stack_of_ten_stands_for_a_minute() {
    check_stack_of_ten_stands(3600);
}

fn check_stack_of_ten_stands(steps: usize) {
    for hull in [false, true] {
        let mut s = Sim::ground();
        let shape = if hull { hull_box(Vec3::splat(0.5)) } else { cube(0.5) };
        let stack: Vec<_> =
            (0..10).map(|i| s.add(shape.clone(), 650.0, Pose::at(v(0.3, 0.5 + i as f32, 0.2)))).collect();
        // Kept awake, so it is the solver that holds the stack and not sleeping.
        let run = |s: &mut Sim, steps| {
            for _ in 0..steps {
                s.step();
                stack.iter().for_each(|&b| s.bodies.set_awake(b));
            }
            stack.iter().map(|&b| s.at(b)).collect::<Vec<_>>()
        };
        let settled = run(&mut s, 60);
        let end = run(&mut s, steps);
        println!("hull {hull}: top sank {} while settling", 9.5 - settled[9].y);
        for (i, at) in end.iter().enumerate() {
            let off = *at - v(0.3, settled[i].y, 0.2);
            assert!(off.length() < 0.01, "hull {hull}, box {i} drifted {off}");
        }
        assert_eq!(s.bodies.stats().awake, 10);
        s.run(60);
        assert_eq!(s.bodies.stats().awake, 0, "stack must fall asleep");
        let before: Vec<_> = stack.iter().map(|&b| s.at(b)).collect();
        s.run(100);
        assert_eq!(before, stack.iter().map(|&b| s.at(b)).collect::<Vec<_>>());
    }
}

#[test]
fn sleeping_stack_wakes_when_hit_and_when_support_goes() {
    let mut s = Sim::ground();
    let stack: Vec<_> = (0..4).map(|i| s.add(cube(0.5), 650.0, Pose::at(v(0.3, 0.5 + i as f32, 0.2)))).collect();
    s.run(120);
    assert!(stack.iter().all(|&b| s.asleep(b)));
    let ball = s.add(Shape::sphere(0.3).unwrap(), 5000.0, Pose::at(v(-3.0, 3.0, 0.2)));
    s.bodies.set_velocity(ball, v(12.0, 0.0, 0.0), Vec3::ZERO);
    s.run(30);
    assert!(stack.iter().all(|&b| !s.asleep(b)), "the whole stack wakes");
    s.run(600);
    assert!(s.at(stack[3]).y < 3.0, "knocked down");

    let mut s = Sim::ground();
    let stack: Vec<_> = (0..4).map(|i| s.add(cube(0.5), 650.0, Pose::at(v(0.3, 0.5 + i as f32, 0.2)))).collect();
    s.run(120);
    s.bodies.despawn(stack[0]);
    s.run(120);
    assert!((s.at(stack[3]).y - 2.5).abs() < 0.01, "the rest falls one box down: {}", s.at(stack[3]));
}

#[test]
fn another_world_wakes_everything() {
    let mut s = Sim::ground();
    let b = s.add(cube(0.5), 650.0, Pose::at(v(0.0, 0.5, 0.0)));
    s.run(120);
    assert!(s.asleep(b));
    s.world = StaticWorld::build(&grid(12, -1.0), &[]);
    s.run(120);
    assert!((s.at(b).y + 0.5).abs() < 0.01, "still at {}", s.at(b));
}

#[test]
fn slopes_hold_or_slide_by_friction() {
    // Friction 0.6 holds up to atan(0.6) = 31 degrees.
    for (degrees, holds) in [(29.0f32, true), (33.0, false)] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut t = Vec::new();
        for i in -10..10 {
            let (a, b) = (i as f32, i as f32 + 1.0);
            let z = v(0.0, 0.0, 5.0);
            let (a, b) = (v(a * cos, a * sin, 0.0), v(b * cos, b * sin, 0.0));
            quad(&mut t, a - z, a + z, b + z, b - z);
        }
        let mut s = Sim::new(StaticWorld::build(&t, &[]));
        let up = v(-sin, cos, 0.0);
        let b = s.add(cube(0.5), 650.0, Pose::new(up * 0.5, Quat::from_rotation_z(degrees.to_radians())));
        s.run(120);
        let slid = s.at(b).distance(up * 0.5);
        if holds {
            assert!(slid < 5e-3, "crept {slid} m at {degrees} degrees");
        } else {
            // a = g (sin - mu cos), 2 s.
            let expected = 0.5 * 9.81 * (sin - 0.6 * cos) * 4.0;
            assert!((slid - expected).abs() < 0.1 * expected, "slid {slid}, expected {expected}");
        }
    }
}

#[test]
fn sliding_over_seams_is_straight_and_smooth() {
    let ice = SurfaceId(3);
    for (name, shape, y) in [
        ("box", Shape::cuboid(v(0.3, 0.2, 0.3)).unwrap(), 0.2),
        ("hull", hull_box(v(0.3, 0.2, 0.3)), 0.2),
        ("ball", Shape::sphere(0.2).unwrap(), 0.2),
        ("capsule", Shape::capsule(0.2, 1.0).unwrap(), 0.2),
    ] {
        let mut t = grid(12, 0.0);
        t.iter_mut().for_each(|t| t.surface = ice);
        let mut s = Sim::new(StaticWorld::build(&t, &[]));
        s.bodies.set_material(ice, Material { friction: 0.0, bounce: 0.0 });
        let turn = if name == "capsule" { Quat::from_rotation_x(1.5707964) } else { Quat::from_rotation_y(0.4) };
        let b = s.add(shape, 650.0, Pose::new(v(-9.0, y, -3.0), turn));
        s.bodies.set_velocity(b, v(6.0, 0.0, 1.7), Vec3::ZERO);
        for i in 0..150 {
            s.step();
            let velocity = s.velocity(b);
            assert!(velocity.distance(v(6.0, 0.0, 1.7)) < 0.02, "{name} tripped at step {i}: {velocity}");
            assert!((s.at(b).y - y).abs() < 3e-3, "{name} hopped to {}", s.at(b).y);
        }
    }
}

#[test]
fn bounce_and_impact_event() {
    let rubber = SurfaceId(5);
    let mut s = Sim::ground();
    s.bodies.set_material(rubber, Material { friction: 0.5, bounce: 0.8 });
    let mut desc = BodyDesc::dynamic(Shape::sphere(0.2).unwrap(), 1000.0, Pose::at(v(0.0, 2.2, 0.0))).unwrap();
    desc.surface = rubber;
    let b = s.bodies.spawn(&desc).unwrap();
    let mass = s.bodies.get(b).unwrap().mass();
    let mut seen = None;
    let (mut top, mut bounced) = (0.0f32, false);
    for _ in 0..100 {
        s.step();
        seen = seen.or(s.hits.first().copied());
        bounced |= s.velocity(b).y > 1.0;
        if bounced {
            top = top.max(s.at(b).y);
        }
    }
    let hit = seen.expect("an impact is reported");
    let speed = (2.0f32 * 9.81 * 2.0).sqrt();
    assert!((hit.speed - speed).abs() < 0.2, "{hit:?}");
    assert!((hit.impulse - mass * speed * 1.8).abs() < 0.05 * mass * speed, "{hit:?} mass {mass}");
    assert!(hit.normal.distance(Vec3::Y) < 1e-3 && hit.point.length() < 0.15 && hit.surface == rubber);
    assert!(matches!(hit.other, ObjectId::Triangle(_)) && hit.body == b);
    // Height after the bounce: e^2 h = 1.28 m.
    assert!((top - 0.2 - 1.28).abs() < 0.08, "bounced to {top}");
}

#[test]
fn elastic_collision_keeps_momentum_and_energy() {
    let mut s = Sim::new(StaticWorld::default());
    s.bodies.gravity = Vec3::ZERO;
    s.bodies.set_material(SurfaceId(0), Material { friction: 0.0, bounce: 1.0 });
    let ball = Shape::sphere(0.5).unwrap();
    let a = s.add(ball.clone(), 1000.0, Pose::at(v(-2.0, 0.0, 0.0)));
    let b = s.add(ball, 1000.0, Pose::at(v(2.0, 0.0, 0.0)));
    s.bodies.set_velocity(a, v(5.0, 0.0, 0.0), Vec3::ZERO);
    s.run(120);
    assert!(s.velocity(a).length() < 0.05 && s.velocity(b).distance(v(5.0, 0.0, 0.0)) < 0.05);
}

/// Closed box full of mixed bodies.
fn closed_room(count: usize, seed: u64) -> Sim {
    let mut rng = Rng(seed);
    let mut t = grid(4, 0.0);
    t.extend(grid(4, 8.0));
    for (a, b) in
        [((-4.0, -4.0), (4.0, -4.0)), ((4.0, -4.0), (4.0, 4.0)), ((4.0, 4.0), (-4.0, 4.0)), ((-4.0, 4.0), (-4.0, -4.0))]
    {
        quad(&mut t, v(a.0, 0.0, a.1), v(b.0, 0.0, b.1), v(b.0, 8.0, b.1), v(a.0, 8.0, a.1));
    }
    let mut s = Sim::new(StaticWorld::build(&t, &[]));
    for i in 0..count {
        let at = v((i % 6) as f32 - 2.5, 0.9 + (i / 36) as f32 * 1.1, (i / 6 % 6) as f32 - 2.5);
        let shape = match i % 4 {
            0 => Shape::sphere(0.35).unwrap(),
            1 => Shape::capsule(0.25, 0.9).unwrap(),
            2 => Shape::cuboid(v(0.3, 0.4, 0.35)).unwrap(),
            _ => loop {
                let points: Vec<Vec3> = (0..12).map(|_| rng.vec(0.45)).collect();
                if let Ok(s) = Shape::hull(&points) {
                    break s;
                }
            },
        };
        let b = s.add(shape, rng.range(300.0, 3000.0), Pose::new(at, rng.pose(1.0).rotation()));
        s.bodies.set_velocity(b, rng.vec(6.0), rng.vec(8.0));
    }
    s
}

#[test]
fn energy_never_grows() {
    check_energy_never_grows(20, 200);
}

#[test]
#[ignore = "large: see docs/ai/physics.md"]
fn large_energy_never_grows() {
    check_energy_never_grows(60, 600);
}

fn check_energy_never_grows(bodies: usize, steps: usize) {
    // With gravity, friction and no bounce; and weightless with perfect bounce, the hardest case.
    for (gravity, bounce, friction) in [(true, 0.0, 0.6), (true, 0.5, 0.6), (false, 1.0, 0.0)] {
        let mut s = closed_room(bodies, 7);
        s.bodies.set_material(SurfaceId(0), Material { friction, bounce });
        if !gravity {
            s.bodies.gravity = Vec3::ZERO;
        }
        let start = s.bodies.energy();
        let (mut lowest, mut worst) = (start, 0.0f64);
        for _ in 0..steps {
            s.step();
            let e = s.bodies.energy();
            worst = worst.max((e - lowest) / start);
            lowest = lowest.min(e);
        }
        println!(
            "gravity {gravity} bounce {bounce}: {start:.0} J to {lowest:.0} J, largest growth {:.4} %",
            worst * 100.0
        );
        assert!(worst < 0.005, "energy grew by {:.3} % of the start", worst * 100.0);
        for (_, b) in s.bodies.iter() {
            let p = b.center();
            assert!(p.x.abs() < 4.0 && p.z.abs() < 4.0 && (0.0..8.0).contains(&p.y), "escaped to {p}");
        }
    }
}

#[test]
fn compound_body_rests_on_its_parts() {
    // A table: four shapes, stands on two boards.
    let top = Shape::cuboid(v(1.0, 0.05, 0.5)).unwrap();
    let leg = Shape::cuboid(v(0.05, 0.4, 0.45)).unwrap();
    let table = BodyDesc::dynamic(top, 650.0, Pose::at(v(0.2, 1.0, 0.3))).unwrap();
    let table =
        table.with(leg.clone(), Pose::at(v(-0.9, -0.45, 0.0))).unwrap().with(leg.clone(), Pose::at(v(0.9, -0.45, 0.0)));
    let table = table.unwrap();
    let mut s = Sim::ground();
    let b = s.bodies.spawn(&table).unwrap();
    let cup = s.add(Shape::cuboid(v(0.1, 0.1, 0.1)).unwrap(), 300.0, Pose::at(v(0.2, 1.3, 0.3)));
    s.run(240);
    assert!((s.at(b).y - 0.85).abs() < 3e-3 && (s.at(cup).y - 1.0).abs() < 5e-3, "{} {}", s.at(b), s.at(cup));
    let five = table.with(leg.clone(), Pose::at(Vec3::ZERO)).unwrap().with(leg, Pose::at(Vec3::ZERO));
    assert_eq!(five.unwrap_err().info.code, "E0503");
    let bad = BodyDesc::dynamic(cube(0.5), 0.0, Pose::at(Vec3::ZERO));
    assert!(bad.is_err_and(|e| e.info.code == "E0503"));
}

#[test]
fn door_hinge_limits_motor_and_friction() {
    let door = Shape::cuboid(v(0.45, 1.0, 0.03)).unwrap();
    let make = |desc: JointDesc| {
        let mut s = Sim::ground();
        let b = s.add(door.clone(), 650.0, Pose::at(v(0.45, 1.05, 0.0)));
        let j = s.bodies.join(b, None, desc).unwrap();
        (s, b, j)
    };
    let hinge = JointDesc::hinge(v(0.0, 1.05, 0.0), Vec3::Y);
    let limits = hinge.limits(Radians::from_degrees(-90.0), Radians::from_degrees(20.0));
    let edge = v(0.9, 1.05, 0.0);

    // Swings to its stops and never past them, and the hinge does not come apart.
    let (mut s, b, j) = make(limits);
    s.bodies.apply_impulse(b, v(0.0, 0.0, 60.0), edge);
    let (mut low, mut high) = (0.0f32, 0.0f32);
    for _ in 0..240 {
        s.step();
        let angle = s.bodies.hinge_angle(j).unwrap().to_degrees();
        (low, high) = (low.min(angle), high.max(angle));
        let pose = s.bodies.get(b).unwrap().pose();
        let pin = pose.position() + pose.rotation() * v(-0.45, 0.0, 0.0);
        assert!(pin.distance(v(0.0, 1.05, 0.0)) < 2e-3, "hinge came apart: {pin}");
        assert!((pose.rotation() * Vec3::Y).distance(Vec3::Y) < 2e-3, "door tilted");
    }
    assert!((-92.0..-85.0).contains(&low) && high < 22.0, "{low} {high}");

    // Friction stops it and holds it.
    let (mut s, b, j) = make(hinge.friction(4.0));
    s.bodies.apply_impulse(b, v(0.0, 0.0, 15.0), edge);
    s.run(300);
    let angle = s.bodies.hinge_angle(j).unwrap();
    assert!(angle.abs() > 0.05 && s.asleep(b), "{angle}");

    // The motor turns it at the asked speed.
    let (mut s, b, j) = make(hinge);
    s.bodies.set_motor(j, 1.5, 200.0);
    s.run(20);
    let before = s.bodies.hinge_angle(j).unwrap();
    s.run(60);
    let turned = s.bodies.hinge_angle(j).unwrap() - before;
    assert!((turned - 1.5).abs() < 0.01, "{turned}");

    s.bodies.despawn(b);
    assert_eq!(s.bodies.join(b, None, hinge).map(|_| ()).unwrap_err().info.code, "E0504");
    let bad = hinge.limits(Radians::from_degrees(10.0), Radians::from_degrees(20.0));
    let b = s.add(cube(0.5), 650.0, Pose::at(v(5.0, 5.0, 0.0)));
    assert!(s.bodies.join(b, None, bad).is_err() && s.bodies.join(b, Some(b), hinge).is_err());
}

#[test]
fn fixed_and_ball_joints_hold() {
    let mut s = Sim::new(StaticWorld::default());
    let mut last = None;
    // A chain of balls hanging from the world, and a rigid bar sticking out of it.
    let mut chain = Vec::new();
    for i in 0..6 {
        let b = s.add(
            Shape::capsule(0.05, 0.4).unwrap(),
            2000.0,
            Pose::new(v(0.2 + 0.4 * i as f32, 0.0, 0.0), Quat::from_rotation_z(1.5707964)),
        );
        s.bodies.join(b, last, JointDesc::ball(v(0.4 * i as f32, 0.0, 0.0))).unwrap();
        last = Some(b);
        chain.push(b);
    }
    let bar = s.add(Shape::cuboid(v(0.5, 0.05, 0.05)).unwrap(), 650.0, Pose::at(v(0.5, 5.0, 0.0)));
    s.bodies.join(bar, None, JointDesc::fixed(v(0.0, 5.0, 0.0))).unwrap();
    let start = s.bodies.energy();
    for _ in 0..600 {
        s.step();
        assert!(s.bodies.energy() < start + 0.01 * start.abs().max(10.0));
    }
    for w in chain.windows(2) {
        let end = |b: Handle<Body>, y: f32| {
            let p = s.bodies.get(b).unwrap().pose();
            p.position() + p.rotation() * v(0.0, y, 0.0)
        };
        let gap = [0.2, -0.2]
            .iter()
            .flat_map(|&a| [0.2, -0.2].map(|b| end(w[0], a).distance(end(w[1], b))))
            .fold(9.0, f32::min);
        assert!(gap < 5e-3, "chain came apart by {gap}");
    }
    assert!(s.at(bar).distance(v(0.5, 5.0, 0.0)) < 5e-3, "bar sagged to {}", s.at(bar));
}

#[test]
fn fast_bodies_do_not_tunnel() {
    check_fast_bodies_do_not_tunnel(60);
}

#[test]
#[ignore = "large: see docs/ai/physics.md"]
fn large_fast_bodies_do_not_tunnel() {
    check_fast_bodies_do_not_tunnel(600);
}

fn check_fast_bodies_do_not_tunnel(runs: usize) {
    let mut t = Vec::new();
    quad(&mut t, v(5.0, -5.0, -5.0), v(5.0, -5.0, 5.0), v(5.0, 5.0, 5.0), v(5.0, 5.0, -5.0));
    let world = StaticWorld::build(&t, &[]);
    let mut rng = Rng(12);
    for i in 0..runs {
        let mut s = Sim::new(world.clone());
        s.bodies.gravity = Vec3::ZERO;
        let shape =
            [Shape::sphere(0.05).unwrap(), Shape::cuboid(v(0.1, 0.02, 0.05)).unwrap(), hull_box(Vec3::splat(0.05))]
                [i % 3]
                .clone();
        let mut desc =
            BodyDesc::dynamic(shape, 2000.0, Pose::new(v(0.0, rng.range(-2.0, 2.0), 0.0), rng.pose(1.0).rotation()))
                .unwrap();
        desc.fast = true;
        desc.velocity = v(rng.range(20.0, 300.0), 0.0, rng.range(-5.0, 5.0));
        desc.spin = rng.vec(20.0);
        let b = s.bodies.spawn(&desc).unwrap();
        s.run(30);
        assert!(s.at(b).x < 5.0, "run {i} went through at {} m/s", desc.velocity.x);
    }
}

#[test]
fn pieces_recycle_the_oldest_sleeper_without_allocating() {
    let mut s = Sim::ground();
    s.bodies = Bodies::new(BodiesConfig { bodies: 40, ..Default::default() });
    let pieces: Vec<BodyDesc> = (0..32)
        .map(|i| {
            let at = v((i % 4) as f32 * 0.3, 0.3 + (i / 16) as f32 * 0.3, (i / 4 % 4) as f32 * 0.3);
            let mut d = BodyDesc::dynamic(hull_box(Vec3::splat(0.12)), 2400.0, Pose::at(at)).unwrap();
            d.piece = true;
            d.velocity = v(at.x - 0.45, 1.0, at.z - 0.45) * 2.0;
            d
        })
        .collect();
    let keeper = s.add(cube(0.5), 650.0, Pose::at(v(6.0, 0.5, 0.0)));
    let first: Vec<_> = pieces.iter().map(|p| s.bodies.spawn(p).unwrap()).collect();
    s.run(400);
    assert_eq!(s.bodies.stats().awake, 0);
    section_begin();
    let second: Vec<Option<Handle<Body>>> = {
        let mut list = [None; 32];
        for (slot, p) in list.iter_mut().zip(&pieces) {
            *slot = s.bodies.spawn(p);
        }
        for _ in 0..200 {
            s.bodies.step(&s.world, &mut s.impacts);
        }
        assert_eq!(section_end(), 0, "spawning or stepping allocated");
        list.to_vec()
    };
    assert!(second.iter().all(Option::is_some));
    assert_eq!(s.bodies.stats().recycled, 25);
    assert!(first[..25].iter().all(|&h| s.bodies.get(h).is_none()) && s.bodies.get(first[25]).is_some());
    assert!(s.bodies.get(keeper).is_some(), "only pieces are recycled");
    assert_eq!(s.bodies.stats().dropped_contacts, 0);
    // Awake pieces are not taken.
    let mut s = Sim::ground();
    s.bodies = Bodies::new(BodiesConfig { bodies: 2, ..Default::default() });
    assert!(s.bodies.spawn(&pieces[0]).is_some() && s.bodies.spawn(&pieces[1]).is_some());
    assert!(s.bodies.spawn(&pieces[2]).is_none() && s.bodies.stats().rejected == 1);
}

#[test]
fn layers_filter_body_pairs() {
    let mut s = Sim::ground();
    let mut d = BodyDesc::dynamic(cube(0.5), 650.0, Pose::at(v(0.0, 0.5, 0.0))).unwrap();
    d.layers = Layers(2);
    d.collides_with = Layers(1);
    let a = s.bodies.spawn(&d).unwrap();
    d.pose = Pose::at(v(0.0, 1.7, 0.0));
    let b = s.bodies.spawn(&d).unwrap();
    s.run(120);
    assert!((s.at(a).y - 0.5).abs() < 0.01 && (s.at(b).y - 0.5).abs() < 0.01, "pieces pass through each other");
}

fn track(bodies: usize, steps: usize) -> Vec<u32> {
    let mut s = closed_room(bodies, 3);
    let mut out = Vec::new();
    for i in 0..steps {
        s.step();
        if i % 50 == 0 {
            // Keeps the room busy, and exercises spawning and waking.
            let h = s.bodies.iter().nth(i / 50 % bodies).unwrap().0;
            s.bodies.apply_impulse(h, v(0.0, 900.0, 200.0), s.at(h));
        }
    }
    for (_, b) in s.bodies.iter() {
        out.extend(b.pose().position().to_array().map(f32::to_bits));
        out.extend(b.pose().rotation().to_array().map(f32::to_bits));
        out.extend(b.velocity().to_array().map(f32::to_bits));
    }
    out
}

#[test]
fn body_steps_are_bit_identical() {
    assert!(track(20, 200) == track(20, 200));
}

#[test]
#[ignore = "large: see docs/ai/physics.md"]
fn large_body_steps_are_bit_identical() {
    assert!(track(80, 10_000) == track(80, 10_000));
}

fn player(s: &mut Sim, at: Vec3) -> Character {
    Character::new(CharacterConfig::default(), at, &mut s.bodies).unwrap()
}

fn play(s: &mut Sim, c: &mut Character, x: f32, steps: usize) {
    for _ in 0..steps {
        s.step();
        c.step(&s.world, &mut s.bodies, CharacterInput { walk: glam::Vec2::new(x, 0.0), ..Default::default() });
    }
}

#[test]
fn character_pushes_light_bodies_only() {
    for (density, moves) in [(120.0, true), (5000.0, false)] {
        let mut s = Sim::ground();
        let crate_ = s.add(cube(0.3), density, Pose::at(v(1.5, 0.3, 0.0)));
        let mut c = player(&mut s, Vec3::ZERO);
        play(&mut s, &mut c, 1.0, 180);
        let (pushed, mass) = (s.at(crate_).x - 1.5, s.bodies.get(crate_).unwrap().mass());
        if moves {
            assert!(pushed > 3.0 && c.position.x > 3.5, "{mass} kg moved {pushed}, player {}", c.position);
            assert!(s.velocity(crate_).length() < 5.5, "kicked away at {}", s.velocity(crate_));
        } else {
            assert!(
                pushed.abs() < 0.01 && (c.position.x - 0.85).abs() < 0.02,
                "{mass} kg moved {pushed}, {}",
                c.position
            );
        }
    }
}

#[test]
fn character_stands_on_bodies_and_is_not_launched() {
    let mut s = Sim::ground();
    let crate_ = s.add(cube(0.5), 100.0, Pose::at(v(0.0, 0.5, 0.0)));
    let mut c = player(&mut s, v(0.0, 1.05, 0.0));
    let mut highest = 0.0f32;
    for i in 0..300 {
        play(&mut s, &mut c, 0.0, 1);
        if i > 30 {
            assert!(c.ground().is_some_and(|g| s.bodies.handle(g.object) == Some(crate_)));
            highest = highest.max(c.position.y);
        }
    }
    assert!((highest - 1.0).abs() < 0.01 && s.at(crate_).distance(v(0.0, 0.5, 0.0)) < 0.01, "{highest}");
    assert!(s.asleep(crate_), "standing still lets the crate sleep");
    // Bodies thrown at it bounce off; it moves at most a little.
    let before = c.position;
    for i in 0..5 {
        let ball = s.add(Shape::sphere(0.15).unwrap(), 2000.0, Pose::at(v(-3.0, 2.0 + 0.1 * i as f32, 0.0)));
        s.bodies.set_velocity(ball, v(15.0, 0.0, 0.0), Vec3::ZERO);
        play(&mut s, &mut c, 0.0, 30);
        assert!(c.velocity.length() < 1.0 && c.position.y < before.y + 0.05, "launched: {} {}", c.velocity, c.position);
    }
    assert!((c.position - before).length() < 0.3, "{before} to {}", c.position);
    // A body dropped on its head does not fall through it.
    let mut s = Sim::ground();
    let mut c = player(&mut s, Vec3::ZERO);
    let block = s.add(cube(0.3), 300.0, Pose::at(v(0.0, 3.0, 0.0)));
    let mut through = false;
    for _ in 0..120 {
        play(&mut s, &mut c, 0.0, 1);
        let at = s.at(block);
        through |= at.y < 1.5 && v(at.x, 0.0, at.z).length() < 0.3;
    }
    assert!(!through && c.position.y < 0.02, "{} {}", s.at(block), c.position);
}

#[test]
fn platforms_carry_the_character() {
    // A lift that goes up 3 m, sideways 3 m, turns, and comes down again.
    let mut s = Sim::ground();
    let slab = BodyDesc::kinematic(Shape::cuboid(v(1.0, 0.1, 1.0)).unwrap(), Pose::at(v(0.0, 0.1, 0.0)));
    let lift = s.bodies.spawn(&slab).unwrap();
    let mut c = player(&mut s, v(0.3, 0.25, 0.0));
    play(&mut s, &mut c, 0.0, 30);
    for i in 0..480 {
        let t = i as f32 / 120.0;
        let up = 3.0 * (t.min(1.0) - (t - 3.0).max(0.0));
        let along = 3.0 * (t - 1.0).clamp(0.0, 1.0);
        let turn = Quat::from_rotation_y((t - 2.0).clamp(0.0, 1.0) * 3.0);
        let pose = Pose::new(v(along, 0.1 + up, 0.0), turn);
        s.bodies.move_kinematic(lift, pose);
        play(&mut s, &mut c, 0.0, 1);
        assert!(c.ground().is_some(), "left the lift at step {i}: {}", c.position);
        let expected = pose.position() + turn * v(0.3, 0.1, 0.0);
        assert!(c.position.distance(expected) < 0.03, "step {i}: {} not {expected}", c.position);
    }
    // Jumping off a moving platform keeps its speed.
    for _ in 0..30 {
        let at = s.at(lift) + v(2.0 / 60.0, 0.0, 0.0);
        s.bodies.move_kinematic(lift, Pose::new(at, s.bodies.get(lift).unwrap().pose().rotation()));
        play(&mut s, &mut c, 0.0, 1);
    }
    s.step();
    c.step(&s.world, &mut s.bodies, CharacterInput { jump: true, ..Default::default() });
    assert!((c.velocity.x - 2.0).abs() < 0.05 && c.velocity.y > 4.0, "{}", c.velocity);
}

#[test]
fn crouching_shrinks_the_body_others_hit() {
    let mut s = Sim::ground();
    let mut c = player(&mut s, Vec3::ZERO);
    let ray = |s: &Sim| {
        let scene = Scene { world: &s.world, moving: s.bodies.colliders() };
        scene.raycast(v(-2.0, 1.5, 0.0), Vec3::X, 4.0, Filter::ALL).and_then(|h| s.bodies.handle(h.object))
    };
    play(&mut s, &mut c, 0.0, 5);
    assert_eq!(ray(&s), Some(c.body()));
    for _ in 0..3 {
        s.step();
        c.step(&s.world, &mut s.bodies, CharacterInput { crouch: true, ..Default::default() });
    }
    assert_eq!(ray(&s), None);
}

#[test]
fn snapshot_continues_stacks_motor_and_platform() {
    let mut s = Sim::ground();
    let stale = s.add(cube(0.3), 100., Pose::at(Vec3::ZERO));
    s.bodies.despawn(stale);
    let pile: Vec<_> = (0..4).map(|i| s.add(cube(0.4), 100., Pose::at(v(0., 1. + i as f32 * 0.81, 0.)))).collect();
    let door = s.add(cube(0.3), 100., Pose::at(v(4., 2., 0.)));
    let joint = s
        .bodies
        .join(
            door,
            None,
            JointDesc::hinge(v(4.3, 2., 0.), Vec3::Y).limits(Radians::from_degrees(-70.), Radians::from_degrees(70.)),
        )
        .unwrap();
    s.bodies.set_motor(joint, 1., 20.);
    let mut platform = BodyDesc::kinematic(cube(1.), Pose::at(v(-5., 1., 0.)));
    platform.velocity = Vec3::Z * 0.2;
    s.bodies.spawn(&platform).unwrap();
    let mut c = player(&mut s, v(-5., 2., 0.));
    let state = |s: &Sim, c: &Character| serde_json::to_string(&(s.bodies.save(), c.save())).unwrap();
    for step in [12, 14, 240] {
        play(&mut s, &mut c, 0., step);
        if step == 240 {
            assert!(s.asleep(pile[0]));
        }
        let text = state(&s, &c);
        let (save, character) = serde_json::from_str(&text).unwrap();
        let run = |s: &mut Sim, c: &mut Character| {
            s.bodies.set_motor(joint, -1., 15.);
            s.bodies.apply_impulse(pile[3], Vec3::X * 4., v(0., 3., 0.));
            play(s, c, 0., 35);
            state(s, c)
        };
        let expected = run(&mut s, &mut c);
        assert!(s.bodies.restore(&save, &StaticWorld::build(&[], &[])).is_err());
        assert_eq!(expected, state(&s, &c));
        s.bodies.restore(&save, &s.world).unwrap();
        c.restore(&character, &mut s.bodies).unwrap();
        assert!(s.bodies.get(stale).is_none());
        assert_eq!(text, state(&s, &c));
        assert_eq!(expected, run(&mut s, &mut c));
    }
}

/// Contacts are made a step ahead. A fast box that only passes a corner must not feel it.
#[test]
fn a_near_miss_does_not_push() {
    // A barrier whose end slants back, as on the vehicle road. The box passes 1.5 cm beside it.
    let corners: Vec<Vec3> =
        [(0., 0.), (1., 4.), (1., -14.), (0., -10.)].iter().flat_map(|&(x, z)| [v(x, -2., z), v(x, 2., z)]).collect();
    for start in 0..8 {
        let mut s = Sim::new(StaticWorld::build(&[], &[]));
        s.bodies.spawn(&BodyDesc::fixed(Shape::hull(&corners).unwrap(), Pose::at(Vec3::ZERO))).unwrap();
        let mover = s.add(cube(1.), 100., Pose::at(v(-1.015, 0., 8. + start as f32 * 0.07)));
        s.bodies.apply_impulse(mover, Vec3::NEG_Z * 32. * 800., s.at(mover));
        s.run(25);
        assert!(s.at(mover).z < -3.);
        let speed = s.velocity(mover);
        assert!(speed.z < -31.9 && speed.x.abs() < 0.01, "start {start}: {speed}");
    }
}
