use super::*;
use crate::physics::{Collider, StaticWorld};

fn cube(c: Vec3, s: f32) -> [Vec3; 8] {
    std::array::from_fn(|j| {
        c + (Vec3::new((j & 1) as f32, ((j >> 1) & 1) as f32, (j >> 2) as f32) - Vec3::splat(0.5)) * s
    })
}
fn scene(mat: Material, anchors: u32) -> (Bodies, Fractures, Id) {
    let mut b = Bodies::new(BodiesConfig::default());
    let pose = Pose::at(Vec3::Y * 2.0);
    let shape = Shape::cuboid(Vec3::new(0.3, 0.1, 0.1)).unwrap();
    let desc = if mat == Material::Wood {
        BodyDesc::dynamic(shape, 125.0, pose).unwrap()
    } else {
        BodyDesc::fixed(shape, pose)
    };
    let h = b.spawn(&desc).unwrap();
    let mut f = Fractures::new(64);
    let centers = [-Vec3::X * 0.2, Vec3::ZERO, Vec3::X * 0.2];
    let tiny = mat == Material::Ceramic;
    let hulls = centers.map(|c| cube(c, if tiny && c == Vec3::ZERO { 0.02 } else { 0.2 }));
    let pieces: [Record; 3] = std::array::from_fn(|i| Record {
        mesh: i as u32,
        hull: &hulls[i],
        center: centers[i],
        mass: 1.0,
        radius: if tiny && i == 1 { 0.018 } else { 0.174 },
        neighbours: [2, 5, 2][i],
    });
    f.add(
        &b,
        h,
        Definition { mesh: 3, material: mat, threshold: None, anchors, break_event: Some("open"), pieces: &pieces },
    )
    .unwrap();
    (b, f, h)
}
fn shot(h: Id, x: f32) -> Damage {
    Damage {
        source: crate::combat::NOBODY,
        target: Bodies::object(h),
        amount: 0.0,
        point: Vec3::new(x, 2.0, 0.0),
        direction: Vec3::Z,
        impulse: 9.0,
        kind: 0,
    }
}
#[test]
fn anchored_glass_loses_unsupported_end() {
    let (mut b, mut f, h) = scene(Material::Glass, 1);
    let mut d = shot(h, 0.0);
    d.impulse = 0.5;
    assert!(!f.damage(&mut b, &d, 0.01));
    assert_eq!(b.iter().count(), 1);
    d.impulse = 1.0;
    assert!(f.damage(&mut b, &d, 0.01));
    assert_eq!(f.detached(0), 6);
    assert_eq!(f.masses(0), (1.0, 2.0));
    assert_eq!(f.step(&mut b), 3);
    assert_eq!(b.iter().filter(|(_, body)| body.mass() > 0.0).count(), 2);
    let mut events = EventQueue::new(16, WhenFull::RecycleOldest);
    b.step(&StaticWorld::build(&[], &[]), &mut events);
    assert!(b.get(f.objects[0].pieces[2].body.unwrap()).unwrap().center().y < 2.0);
}
#[test]
fn brick_wall_can_be_hit_twice() {
    let (mut b, mut f, h) = scene(Material::Brick, 1);
    assert!(f.damage(&mut b, &shot(h, 0.2), 0.01));
    assert_eq!(f.detached(0), 4);
    f.step(&mut b);
    let fixed = f.objects[0].pieces[0].body.unwrap();
    assert!(f.damage(&mut b, &shot(fixed, -0.2), 0.01));
    assert_eq!(f.detached(0), 7);
    assert_eq!(f.step(&mut b), 2);
    assert_eq!(f.masses(0), (0.0, 3.0));
}
#[test]
fn falling_crate_breaks_on_real_impact() {
    let (mut b, mut f, _) = scene(Material::Wood, 0);
    let floor = Collider::new(0, Shape::cuboid(Vec3::new(4.0, 0.1, 4.0)).unwrap(), Pose::at(-Vec3::Y * 0.1));
    let world = StaticWorld::build(&[], &[floor]);
    let mut impacts = EventQueue::new(32, WhenFull::RecycleOldest);
    for _ in 0..90 {
        b.step(&world, &mut impacts);
        for hit in impacts.drain() {
            f.impact(&mut b, &hit, 0.25);
        }
        if f.step(&mut b) > 0 {
            break;
        }
    }
    assert_eq!(f.detached(0), 7);
    assert!((b.iter().map(|(_, p)| p.mass()).sum::<f32>() - 3.0).abs() < 1e-5);
}
#[test]
fn save_restores_motion_and_delayed_spawns_deterministically() {
    let run = || {
        let (mut b, mut f, h) = scene(Material::Wood, 0);
        b.set_velocity(h, Vec3::X, Vec3::Y);
        f.damage(&mut b, &shot(h, 0.0), 0.01);
        assert_eq!(f.step_with_limit(&mut b, 1), 1);
        let mut impacts = EventQueue::new(8, WhenFull::RecycleOldest);
        b.step(&StaticWorld::build(&[], &[]), &mut impacts);
        f.save(&b)
    };
    let saved = run();
    assert_eq!(saved, run());
    let (mut b, mut f, _) = scene(Material::Wood, 0);
    let decoded: Vec<Saved> = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
    f.restore(&decoded, &mut b).unwrap();
    assert_eq!(f.step(&mut b), 3);
    assert_eq!(f.save(&b), saved);
    let p = b.iter().map(|(_, p)| p.velocity() * p.mass()).sum::<Vec3>();
    assert!((p - Vec3::new(3.0, -9.81 / 60.0, 9.0)).length() < 0.001);
}
#[test]
fn ceramic_and_particle_only() {
    let (mut b, mut f, h) = scene(Material::Ceramic, 7);
    f.damage(&mut b, &shot(h, 0.0), 0.01);
    assert_eq!(f.step(&mut b), 2);
    assert_eq!(f.detached(0), 7);
    assert_eq!(f.events.drain().filter(|e| e.effect == Effect::Particle).count(), 1);
}
#[test]
fn bad_records_are_reported_together() {
    let (b, mut f, h) = scene(Material::Wood, 0);
    let p = Record { mesh: 0, hull: &[], center: Vec3::NAN, radius: -1.0, mass: 0.0, neighbours: 1 };
    let errors = f
        .add(
            &b,
            h,
            Definition {
                mesh: 0,
                material: Material::Glass,
                threshold: Some(-1.0),
                anchors: 8,
                break_event: None,
                pieces: &[p],
            },
        )
        .unwrap_err();
    assert!(errors.len() >= 8);
    assert!(errors.iter().all(|e| e.to_string().starts_with("E0802")));
}

#[test]
fn full_pool_recycles_sleeping_then_oldest_live() {
    let mut b = Bodies::new(BodiesConfig { bodies: 540, ..Default::default() });
    let mut f = Fractures::new(20);
    let hull = cube(Vec3::ZERO, 0.1);
    let pieces: [Record; 32] = std::array::from_fn(|i| Record {
        mesh: i as u32,
        hull: &hull,
        center: Vec3::ZERO,
        mass: 1.0,
        radius: 0.087,
        neighbours: 0,
    });
    for i in 0..17 {
        let h = b.spawn(&BodyDesc::fixed(Shape::cuboid(Vec3::ONE).unwrap(), Pose::at(Vec3::X * i as f32))).unwrap();
        f.add(
            &b,
            h,
            Definition {
                mesh: 32,
                material: Material::Concrete,
                threshold: None,
                anchors: 0,
                break_event: Some("all"),
                pieces: &pieces,
            },
        )
        .unwrap();
    }
    assert_eq!(f.break_event(&mut b, "all"), 17);
    for _ in 0..16 {
        assert_eq!(f.step_with_limit(&mut b, 32), 32);
    }
    let p = &mut f.objects[2].pieces[0];
    b.despawn(p.body.take().unwrap());
    p.state = State::Rest;
    assert_eq!(f.step_with_limit(&mut b, 2), 2);
    assert_eq!(f.objects[2].pieces[0].state, State::Gone);
    assert_eq!(f.objects[0].pieces[0].state, State::Gone);
    assert_eq!(b.iter().count(), 512);
    assert_eq!(f.pool.len(), 512);
}

#[test]
fn solved_impact_does_not_add_momentum_twice() {
    use crate::physics::{ObjectId, SurfaceId};
    let (mut b, mut f, h) = scene(Material::Wood, 0);
    b.set_velocity(h, Vec3::Y, Vec3::ZERO);
    let hit = Impact {
        body: h,
        other: ObjectId::Solid(0),
        point: Vec3::Y * 2.0,
        normal: Vec3::Y,
        impulse: 6.0,
        speed: 5.0,
        surface: SurfaceId(0),
        other_surface: SurfaceId(0),
    };
    assert!(f.impact(&mut b, &hit, 0.01));
    f.step(&mut b);
    let momentum = b.iter().map(|(_, body)| body.velocity() * body.mass()).sum::<Vec3>();
    assert!((momentum - Vec3::Y * 3.0).length() < 0.001);
}

#[test]
fn an_object_that_fits_the_limit_is_never_spawned_in_two_ticks() {
    let mut b = Bodies::new(BodiesConfig::default());
    let mut f = Fractures::new(20);
    let hull = cube(Vec3::ZERO, 0.1);
    let pieces: [Record; 24] = std::array::from_fn(|i| Record {
        mesh: i as u32,
        hull: &hull,
        center: Vec3::ZERO,
        mass: 1.0,
        radius: 0.087,
        neighbours: 0,
    });
    for i in 0..3 {
        let h = b.spawn(&BodyDesc::fixed(Shape::cuboid(Vec3::ONE).unwrap(), Pose::at(Vec3::X * i as f32))).unwrap();
        let d = Definition {
            mesh: 24,
            material: Material::Glass,
            threshold: None,
            anchors: 0,
            break_event: Some("all"),
            pieces: &pieces,
        };
        f.add(&b, h, d).unwrap();
    }
    f.break_event(&mut b, "all");
    assert_eq!([0; 4].map(|_| f.step_with_limit(&mut b, 32)), [24, 24, 24, 0]);
}

#[test]
fn restore_in_flight_preserves_handles_and_pending_spawns() {
    let world = StaticWorld::build(&[], &[]);
    let (mut b, mut f, h) = scene(Material::Wood, 0);
    f.damage(&mut b, &shot(h, 0.), 0.01);
    f.step_with_limit(&mut b, 1);
    let mut impacts = EventQueue::new(16, WhenFull::RecycleOldest);
    b.step(&world, &mut impacts);
    let (mut other, mut pieces, _) = scene(Material::Wood, 0);
    other.restore(&b.save(), &world).unwrap();
    let json = serde_json::to_string(&f.save_with_bodies(&b)).unwrap();
    pieces.adopt(&serde_json::from_str(&json).unwrap(), &other).unwrap();
    for _ in 0..50 {
        assert_eq!(f.step(&mut b), pieces.step(&mut other));
        b.step(&world, &mut impacts);
        other.step(&world, &mut impacts);
    }
    assert_eq!(f.save(&b), pieces.save(&other));
    assert_eq!(serde_json::to_string(&b.save()).unwrap(), serde_json::to_string(&other.save()).unwrap());
}

/// Boxes in the x/y plane: (centre, half size, neighbours).
fn build(boxes: &[(Vec3, Vec3, u32)], anchors: u32) -> (Bodies, Fractures, Id) {
    let mut b = Bodies::new(BodiesConfig::default());
    let h = b.spawn(&BodyDesc::fixed(Shape::cuboid(Vec3::splat(2.0)).unwrap(), Pose::at(Vec3::ZERO))).unwrap();
    let hulls: Vec<[Vec3; 8]> = boxes.iter().map(|&(c, half, _)| cube(Vec3::ZERO, 2.0).map(|v| c + v * half)).collect();
    let pieces: Vec<Record> = boxes
        .iter()
        .zip(&hulls)
        .enumerate()
        .map(|(i, (&(center, half, neighbours), hull))| Record {
            mesh: i as u32,
            hull,
            center,
            mass: half.x * half.y * half.z * 1000.0,
            radius: half.length(),
            neighbours,
        })
        .collect();
    let mut f = Fractures::new(64);
    let d =
        Definition { mesh: 9, material: Material::Glass, threshold: None, anchors, break_event: None, pieces: &pieces };
    f.add(&b, h, d).unwrap();
    (b, f, h)
}
fn strike(b: &mut Bodies, f: &mut Fractures, h: Id, at: Vec3) {
    let mut d = shot(h, 0.0);
    d.point = at;
    assert!(f.damage(b, &d, 0.01));
}
/// A foot, a spare bit to shoot, and a plate above the foot reaching `reach` to the side.
fn plate(foot: f32, reach: f32, anchors: u32) -> (Bodies, Fractures, Id) {
    let v = Vec3::new;
    build(
        &[
            (v(0.0, 0.25, 0.0), v(foot, 0.25, 0.02), 4),
            (v(-1.0, 0.25, 0.0), v(0.1, 0.25, 0.02), 4),
            (v(reach, 0.75, 0.0), v(0.5, 0.25, 0.02), 3),
        ],
        anchors,
    )
}
#[test]
fn a_plate_on_a_thin_foot_falls_with_it() {
    let (mut b, mut f, h) = plate(0.03, 0.4, 3);
    strike(&mut b, &mut f, h, Vec3::new(-1.0, 0.25, 0.0));
    assert_eq!(f.detached(0), 7);
}
#[test]
fn a_centred_plate_on_a_thin_foot_falls_too() {
    // Centre of mass right above the foot: only the contact length says no.
    let (mut b, mut f, h) = plate(0.03, 0.0, 3);
    strike(&mut b, &mut f, h, Vec3::new(-1.0, 0.25, 0.0));
    assert_eq!(f.detached(0), 7);
}
#[test]
fn a_wide_foot_and_a_side_anchor_keep_the_plate() {
    let (mut b, mut f, h) = plate(0.45, 0.4, 3);
    strike(&mut b, &mut f, h, Vec3::new(-1.0, 0.25, 0.0));
    assert_eq!(f.detached(0), 2);
    // The plate itself is anchored above the floor: its foot does not matter.
    let (mut b, mut f, h) = plate(0.03, 0.4, 7);
    strike(&mut b, &mut f, h, Vec3::new(-1.0, 0.25, 0.0));
    assert_eq!(f.detached(0), 2);
}
#[test]
fn a_piece_asleep_on_a_standing_one_wakes_when_that_one_breaks() {
    let (mut b, mut f, h) = plate(0.45, 0.0, 3);
    strike(&mut b, &mut f, h, Vec3::new(0.0, 0.75, 0.0));
    f.step(&mut b);
    // Put it to sleep where it is, as if wedged.
    let body = f.objects[0].pieces[2].body.take().unwrap();
    b.despawn(body);
    f.objects[0].pieces[2].state = State::Rest;
    let foot = f.objects[0].pieces[0].body.unwrap();
    strike(&mut b, &mut f, foot, Vec3::new(0.0, 0.25, 0.0));
    assert!(matches!(f.objects[0].pieces[2].state, State::Moving { .. }));
    f.step(&mut b);
    assert_eq!(f.pool.iter().filter(|&&(_, i)| i == 2).count(), 1);
    let world = StaticWorld::build(&[], &[]);
    let mut events = EventQueue::new(16, WhenFull::RecycleOldest);
    let piece = f.objects[0].pieces[2].body.unwrap();
    let before = b.get(piece).unwrap().center().y;
    for _ in 0..30 {
        b.step(&world, &mut events);
    }
    assert!(b.get(piece).unwrap().center().y < before - 0.5);
}
