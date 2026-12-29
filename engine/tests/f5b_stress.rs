//! Independent 60 Hz rigid-body regressions through the public API.
use angine_engine::core::{
    event::EventQueue,
    measure::{CountingAlloc, section_begin, section_end},
    pool::{Handle, WhenFull},
};
use angine_engine::physics::*;
use glam::{Vec2, Vec3};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn sim(n: usize, gravity: Vec3) -> Bodies {
    Bodies::new(BodiesConfig { bodies: n, gravity, ..Default::default() })
}
const G: Vec3 = Vec3::new(0., -9.81, 0.);
fn events() -> EventQueue<Impact> {
    EventQueue::new(64, WhenFull::RecycleOldest)
}
fn block(half: Vec3) -> Shape {
    Shape::cuboid(half).unwrap()
}
fn cube(p: Vec3) -> BodyDesc {
    BodyDesc::dynamic(block(Vec3::splat(0.5)), 10., Pose::at(p)).unwrap()
}
fn floor() -> StaticWorld {
    StaticWorld::build(&[], &[Collider::new(1, block(Vec3::new(30., 0.5, 30.)), Pose::at(-Vec3::Y * 0.5))])
}
fn advance(b: &mut Bodies, w: &StaticWorld, n: usize) {
    let mut q = events();
    for _ in 0..n {
        b.step(w, &mut q);
        assert_eq!(b.stats().dropped_contacts, 0);
    }
}
#[test]
fn bad_inputs_and_stationary_origin() {
    let mut b = sim(1, Vec3::ZERO);
    for x in [0., f32::NAN] {
        assert!(Shape::sphere(x).is_err());
        assert!(Shape::cuboid(Vec3::new(1., x, 1.)).is_err());
        assert!(Shape::capsule(x, 2.).is_err());
        assert!(BodyDesc::dynamic(block(Vec3::ONE), x, Pose::at(Vec3::ZERO)).is_err());
    }
    let mut d = cube(Vec3::ZERO);
    d.velocity = Vec3::NAN;
    assert!(b.spawn(&d).is_none());
    d.velocity = Vec3::ZERO;
    d.pose = Pose::at(Vec3::NAN);
    assert!(b.spawn(&d).is_none());
    let h = b.spawn(&cube(Vec3::ZERO)).unwrap();
    b.set_velocity(h, Vec3::NAN, Vec3::ZERO);
    b.teleport(h, Pose::at(Vec3::NAN));
    advance(&mut b, &StaticWorld::build(&[], &[]), 2);
    assert_eq!(b.get(h).unwrap().center(), Vec3::ZERO);
    assert_eq!(b.get(h).unwrap().velocity(), Vec3::ZERO);
}
#[test]
fn nonfinite_damping() {
    let mut d = cube(Vec3::ZERO);
    d.spin_damping = f32::INFINITY;
    assert!(sim(1, G).spawn(&d).is_none());
}
#[test]
fn full_and_reused() {
    let mut b = sim(1, G);
    let d = cube(Vec3::ZERO);
    let old = b.spawn(&d).unwrap();
    let j = b.join(old, None, JointDesc::hinge(Vec3::ZERO, Vec3::Y)).unwrap();
    assert!(b.spawn(&d).is_none());
    b.despawn(old);
    let new = b.spawn(&d).unwrap();
    assert_eq!(old.slot(), new.slot());
    assert_ne!(old, new);
    assert!(b.get(old).is_none());
    assert!(b.hinge_angle(j).is_none());
    b.apply_impulse(old, Vec3::X, Vec3::ZERO);
    b.teleport(old, Pose::at(Vec3::ONE));
    b.despawn(old);
    assert_eq!(b.get(new).unwrap().center(), Vec3::ZERO);
    assert_eq!(b.get(new).unwrap().velocity(), Vec3::ZERO);
}
fn shot(radius: f32, speed: f32) -> BodyDesc {
    let mut d = BodyDesc::dynamic(Shape::sphere(radius).unwrap(), 1000., Pose::at(-Vec3::X)).unwrap();
    d.velocity = Vec3::X * speed;
    d.fast = true;
    d
}
fn wall() -> Shape {
    block(Vec3::new(0.002, 0.1, 0.1))
}
fn fire(d: BodyDesc, gravity: Vec3) {
    let w = StaticWorld::build(&[], &[Collider::new(1, wall(), Pose::at(Vec3::ZERO))]);
    let mut b = sim(1, gravity);
    let h = b.spawn(&d).unwrap();
    for _ in 0..3 {
        advance(&mut b, &w, 1);
        let body = b.get(h).unwrap();
        assert!(body.center().is_finite() && body.velocity().is_finite());
        // The part that meets the wall. The rest of a compound body may swing around the wall's edge.
        let part = b.colliders().last().unwrap().pose().position();
        assert!(part.x < 0., "{part:?}");
    }
}
#[test]
fn thin_wall() {
    fire(shot(0.01, 300.), Vec3::ZERO);
}
// Acceleration from rest bypasses speculative contacts based on initial velocity.
// A 60 Hz step crosses the wall without the final sweep.
const LAUNCH: Vec3 = Vec3::new(36000., 0., 0.);
#[test]
fn accelerated_sphere() {
    fire(shot(0.01, 0.), LAUNCH);
}
#[test]
fn minimum_radius() {
    fire(shot(0.001, 0.), LAUNCH);
}
#[test]
fn huge_speed() {
    fire(shot(0.01, 1e20), Vec3::ZERO);
}
#[test]
fn compound_offset() {
    let mut d = shot(0.01, 0.);
    d.pose = Pose::at(Vec3::Y - Vec3::X);
    fire(d.with(Shape::sphere(0.01).unwrap(), Pose::at(-Vec3::Y)).unwrap(), LAUNCH);
}
#[test]
fn mutual_masks() {
    let mut b = sim(2, Vec3::ZERO);
    let mut obstacle = BodyDesc::fixed(wall(), Pose::at(Vec3::ZERO));
    obstacle.collides_with = Layers(0);
    b.spawn(&obstacle).unwrap();
    let h = b.spawn(&shot(0.01, 300.)).unwrap();
    advance(&mut b, &StaticWorld::build(&[], &[]), 1);
    let x = b.get(h).unwrap().center().x;
    assert!((x - 4.).abs() < 0.001, "{x}");
}

fn pile(b: &mut Bodies, n: usize, offset: f32) -> Vec<Handle<Body>> {
    (0..n).map(|i| b.spawn(&cube(Vec3::new(offset * i as f32, i as f32 + 0.5, 0.))).unwrap()).collect()
}
#[test]
fn tall_stack() {
    let mut b = sim(10, G);
    let hs = pile(&mut b, 10, 0.);
    advance(&mut b, &floor(), 240);
    for (i, h) in hs.iter().enumerate() {
        let p = b.get(*h).unwrap().center();
        assert!(p.distance(Vec3::Y * (i as f32 + 0.5)) < 0.01, "{i} {p:?}");
    }
}
#[test]
fn wake_by_support_removal_and_impulse() {
    let w = floor();
    let mut b = sim(4, G);
    let hs = pile(&mut b, 4, 0.);
    advance(&mut b, &w, 180);
    assert!(b.iter().all(|(_, v)| v.is_asleep()));
    b.despawn(hs[0]);
    advance(&mut b, &w, 12);
    for (i, &h) in hs.iter().enumerate().skip(1) {
        let v = b.get(h).unwrap();
        assert!(!v.is_asleep() && v.center().y < i as f32 + 0.4);
    }
    advance(&mut b, &w, 240);
    let top = hs[3];
    let v = b.get(top).unwrap();
    assert!(v.is_asleep());
    b.apply_impulse(top, Vec3::Y * 20., v.center());
    advance(&mut b, &w, 1);
    let v = b.get(top).unwrap();
    assert!(!v.is_asleep() && v.velocity().y > 1.);
}
#[test]
fn leaning_stack_replay() {
    let run = || {
        let mut b = sim(5, G);
        let hs = pile(&mut b, 5, 0.27);
        let w = floor();
        let mut q = events();
        let mut trace = Vec::new();
        for _ in 0..150 {
            b.step(&w, &mut q);
            for h in hs.iter() {
                let v = b.get(*h).unwrap();
                let p = v.center();
                assert!(p.is_finite() && p.y > 0.3 && p.length() < 15., "{p:?}");
                for a in [p, v.velocity(), v.spin()] {
                    trace.extend(a.to_array().map(f32::to_bits));
                }
                trace.extend(v.pose().rotation().to_array().map(f32::to_bits));
                trace.push(v.is_asleep() as u32);
            }
        }
        assert!(b.get(hs[4]).unwrap().center().y < 3.);
        trace
    };
    assert_eq!(run(), run());
}

#[test]
fn pendulum_energy_for_sixty_seconds() {
    let mut b = sim(1, G);
    let w = StaticWorld::build(&[], &[]);
    let mut q = events();
    let r = 0.2;
    let mut d = BodyDesc::dynamic(Shape::sphere(r).unwrap(), 100., Pose::at(Vec3::X)).unwrap();
    d.spin_damping = 0.;
    let h = b.spawn(&d).unwrap();
    b.join(h, None, JointDesc::ball(Vec3::ZERO)).unwrap();
    for i in 1..=3600 {
        b.step(&w, &mut q);
        let v = b.get(h).unwrap();
        // Specific energy relative to the lowest point. Solid sphere I/m = 2r²/5.
        let energy =
            9.81 * (v.center().y + 1.) + 0.5 * v.velocity().length_squared() + 0.2 * r * r * v.spin().length_squared();
        assert!((-0.1..=9.81 * 1.01).contains(&energy), "step {i}, {energy} J/kg");
    }
}
#[test]
fn loaded_hinge_both_stops() {
    let mut b = sim(1, G);
    let w = StaticWorld::build(&[], &[]);
    let mut q = events();
    let h = b.spawn(&cube(Vec3::X)).unwrap();
    let j = b
        .join(
            h,
            None,
            JointDesc::hinge(Vec3::ZERO, Vec3::Z).limits(Radians::from_degrees(-30.), Radians::from_degrees(30.)),
        )
        .unwrap();
    for sign in [-1., 1.] {
        b.set_motor(j, sign * 2., 200.);
        for i in 0..90 {
            b.step(&w, &mut q);
            let deg = b.hinge_angle(j).unwrap().to_degrees();
            assert!(deg.abs() < 32. && (i < 60 || sign * deg > 29.), "step {i}, {deg} degrees");
        }
    }
}
#[test]
fn hanging_chain() {
    let mut b = sim(8, G);
    let mut prev = None;
    let mut hs = Vec::new();
    for i in 0..8 {
        let joint = -Vec3::Y * i as f32;
        let h = b.spawn(&cube(joint - Vec3::Y * 0.5)).unwrap();
        b.join(h, prev, JointDesc::ball(joint)).unwrap();
        prev = Some(h);
        hs.push(h);
    }
    b.apply_impulse(hs[7], Vec3::X * 20., -Vec3::Y * 7.5);
    let w = StaticWorld::build(&[], &[]);
    let mut q = events();
    for _ in 0..180 {
        b.step(&w, &mut q);
        let mut anchor = Vec3::ZERO;
        for &h in &hs {
            let v = b.get(h).unwrap();
            let half = v.pose().rotation() * Vec3::Y * 0.5;
            let gap = (v.center() + half).distance(anchor);
            assert!(gap < 0.03, "gap {gap}");
            anchor = v.center() - half;
        }
    }
}
#[test]
fn character_on_dynamic_crate() {
    let mut b = sim(2, G);
    let w = floor();
    let mut q = events();
    let h = b.spawn(&cube(Vec3::Y * 0.5)).unwrap();
    let mut c = Character::new(CharacterConfig::default(), Vec3::Y * 1.2, &mut b).unwrap();
    for i in 0..120 {
        b.step(&w, &mut q);
        c.step(&w, &mut b, CharacterInput::default());
        if i > 30 {
            assert_eq!(c.ground().map(|g| g.object), Some(Bodies::object(h)));
            assert!((c.position.y - 1.).abs() < 0.03, "{:?}", c.position);
        }
    }
}
#[test]
fn push_without_allocations() {
    let mut b = sim(2, G);
    let w = floor();
    let mut q = events();
    let h = b.spawn(&cube(Vec3::new(1., 0.5, 0.))).unwrap();
    let mut c = Character::new(CharacterConfig::default(), Vec3::ZERO, &mut b).unwrap();
    for i in 0..60 {
        section_begin();
        b.step(&w, &mut q);
        c.step(&w, &mut b, CharacterInput { walk: Vec2::X, ..Default::default() });
        let count = section_end();
        assert_eq!(count, 0, "step {i}");
    }
    let x = b.get(h).unwrap().center().x;
    assert!(x > 2. && c.position.x > 1. && c.position.x < x, "crate {x}, feet {:?}", c.position);
}
