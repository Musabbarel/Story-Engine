//! Runtime breakage through the same API as game code.
use angine_engine::{
    combat::{Damage, NOBODY},
    core::{
        event::EventQueue,
        measure::{CountingAlloc, section_begin, section_end},
        pool::{Handle, WhenFull},
    },
    fracture::{CAPACITY, Definition, Fractures, Material, Record},
    physics::*,
};
use glam::Vec3;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

type Id = Handle<Body>;
fn floor() -> StaticWorld {
    let shape = Shape::cuboid(Vec3::new(50., 0.5, 50.)).unwrap();
    StaticWorld::build(&[], &[Collider::new(1, shape, Pose::at(-Vec3::Y * 0.5))])
}
fn impacts() -> EventQueue<Impact> {
    EventQueue::new(64, WhenFull::RecycleOldest)
}
fn center(i: usize, n: usize) -> Vec3 {
    Vec3::X * (i as f32 - (n - 1) as f32 * 0.5) * 0.25
}
// A row of 1 kg cubes. Mesh numbers identify both object and local piece.
fn scene(count: usize, n: usize, anchors: u32, dynamic: bool) -> (Bodies, Fractures, Vec<Id>) {
    let mut b = Bodies::new(BodiesConfig {
        bodies: (count * n).max(8),
        joints: 1,
        contacts: (count * n * 5).max(64),
        ..Default::default()
    });
    let mut f = Fractures::new(64);
    let hulls: Vec<_> = (0..n)
        .map(|i| {
            std::array::from_fn::<_, 8, _>(|j| {
                center(i, n)
                    + (Vec3::new((j & 1) as f32, ((j >> 1) & 1) as f32, (j >> 2) as f32) - Vec3::splat(0.5)) * 0.25
            })
        })
        .collect();
    let mut ids = vec![];
    for k in 0..count {
        let shape = Shape::cuboid(Vec3::new(n as f32, 1., 1.) * 0.125).unwrap();
        let pose = Pose::at(Vec3::new(0., 2., k as f32));
        let desc = if dynamic { BodyDesc::dynamic(shape, 64., pose).unwrap() } else { BodyDesc::fixed(shape, pose) };
        let h = b.spawn(&desc).unwrap();
        ids.push(h);
        let pieces: Vec<_> = hulls
            .iter()
            .enumerate()
            .map(|(i, hull)| Record {
                mesh: (k * n + i) as u32,
                hull,
                center: center(i, n),
                radius: 0.217,
                mass: 1.,
                neighbours: ((1u32 << i) >> 1) | if i + 1 < n { 2u32 << i } else { 0 },
            })
            .collect();
        assert_eq!(
            f.add(
                &b,
                h,
                Definition {
                    mesh: 1000 + k as u32,
                    material: Material::Wood,
                    threshold: None,
                    anchors,
                    break_event: Some("drop"),
                    pieces: &pieces
                }
            )
            .unwrap(),
            k
        );
    }
    (b, f, ids)
}
fn hit(h: Id, x: f32) -> Damage {
    Damage {
        source: NOBODY,
        target: Bodies::object(h),
        amount: 1.,
        point: Vec3::new(x, 2., 0.),
        direction: Vec3::Z,
        impulse: 4.,
        kind: 0,
    }
}
fn meshes(f: &Fractures, b: &Bodies) -> Vec<u32> {
    let mut ids = vec![];
    f.draw(b, 1., |m, _| ids.push(m));
    ids
}

#[test]
fn burst_keeps_whole_rows_visible_and_spawns_together() {
    let (mut b, mut f, ids) = scene(8, 24, 0, false);
    section_begin();
    assert_eq!(f.break_event(&mut b, "drop"), 8);
    assert_eq!(f.break_event(&mut b, "drop"), 0);
    assert_eq!(section_end(), 0);
    assert!(ids.iter().all(|&h| b.get(h).is_none()));
    assert!(f.events.drain().map(|e| e.object).eq(0..8));
    for tick in 1..=4 {
        section_begin();
        assert_eq!(f.step(&mut b), 48);
        assert_eq!(section_end(), 0);
        assert_eq!(b.iter().count(), 48 * tick);
        assert!(meshes(&f, &b).into_iter().eq(0..192));
        for (_, body) in b.iter() {
            assert!(body.center().z < (tick * 2) as f32);
        }
    }
    assert_eq!(f.step(&mut b), 0);
    assert_eq!(f.evicted(), 0);
}

#[test]
fn threshold_corner_outside_and_repeat() {
    for point in [Vec3::new(0.375, 2.125, 0.125), Vec3::new(50., 2., 0.)] {
        let (mut b, mut f, ids) = scene(1, 3, 1, false);
        let mut d = hit(ids[0], 0.);
        d.point = point;
        for impulse in [0., 3.5f32.next_down(), 3.5, f32::NAN, f32::INFINITY] {
            d.impulse = impulse;
            assert!(!f.damage(&mut b, &d, 0.));
        }
        d.impulse = 10000.;
        for dir in [Vec3::NAN, Vec3::INFINITY] {
            d.direction = dir;
            assert!(!f.damage(&mut b, &d, 0.));
        }
        assert!(f.events.is_empty());
        d.direction = Vec3::ZERO;
        assert!(f.damage(&mut b, &d, 0.));
        assert!(!f.damage(&mut b, &d, 0.));
        assert_eq!(f.detached(0), 4);
        assert_eq!(f.events.len(), 1);
        assert_eq!(f.step(&mut b), 3);
        assert!(b.iter().all(|(_, body)| body.velocity() == Vec3::ZERO));
    }
}
#[test]
fn severed_chain_drops_then_anchor_can_break() {
    let (mut b, mut f, ids) = scene(1, 5, 1, false);
    assert!(f.damage(&mut b, &hit(ids[0], 0.), 0.01));
    assert_eq!(f.detached(0), 0b11100);
    assert_eq!(f.masses(0), (2., 3.));
    assert_eq!(f.step(&mut b), 5);
    b.step(&floor(), &mut impacts());
    let mut falling = 0;
    for (_, body) in b.iter() {
        if body.center().x > 0.1 {
            assert!(body.center().y < 2.);
            falling += 1;
        }
    }
    assert_eq!(falling, 2);
    let h = b.iter().find(|(h, _)| f.part(*h).is_some()).unwrap().0;
    assert!(f.damage(&mut b, &hit(h, -0.5), 0.));
    assert_eq!(f.step(&mut b), 2);
    assert_eq!(f.masses(0), (0., 5.));
}
#[test]
fn moving_spinning_parent_transfers_linear_momentum() {
    let (mut b, mut f, ids) = scene(1, 5, 0, true);
    let h = ids[0];
    b.set_velocity(h, Vec3::new(1., 2., 3.), Vec3::Y);
    let parent = b.get(h).unwrap();
    let mass = parent.mass();
    let d = hit(h, -0.5);
    let expected = parent.velocity() * mass + d.direction * d.impulse;
    assert!(f.damage(&mut b, &d, 0.));
    assert_eq!(f.step(&mut b), 5);
    assert!((b.iter().map(|(_, p)| p.mass()).sum::<f32>() - mass).abs() < 1e-5);
    let momentum: Vec3 = b.iter().map(|(_, p)| p.velocity() * p.mass()).sum();
    assert!(momentum.distance(expected) < 1e-4);
}
#[test]
fn sleeping_load_falls_when_support_breaks() {
    let (mut b, mut f, _) = scene(1, 3, 0, false);
    let desc = BodyDesc::dynamic(Shape::cuboid(Vec3::splat(0.1)).unwrap(), 125., Pose::at(Vec3::Y * 2.23)).unwrap();
    let h = b.spawn(&desc).unwrap();
    let (w, mut q) = (floor(), impacts());
    for _ in 0..180 {
        b.step(&w, &mut q);
    }
    assert!(b.get(h).unwrap().is_asleep());
    f.break_event(&mut b, "drop");
    f.step(&mut b);
    for _ in 0..30 {
        b.step(&w, &mut q);
        f.step(&mut b);
    }
    assert!(b.get(h).unwrap().center().y < 1.5);
}
#[test]
fn sleeping_owner_releases_all_pieces() {
    let (mut b, mut f, ids) = scene(1, 3, 0, true);
    let (w, mut q) = (floor(), impacts());
    for _ in 0..240 {
        b.step(&w, &mut q);
    }
    assert!(b.get(ids[0]).unwrap().is_asleep());
    assert_eq!(f.break_event(&mut b, "drop"), 1);
    assert_eq!(f.step(&mut b), 3);
    assert!(b.iter().all(|(_, p)| !p.is_asleep()));
}

#[test]
fn full_pool_counts_each_eviction_and_prefers_sleepers() {
    for sleepers in [false, true] {
        let (mut b, mut f, ids) = scene(17, 32, 0, false);
        if sleepers {
            b.teleport(ids[0], Pose::at(Vec3::Y * 100.));
            for &h in &ids[..2] {
                let mut d = hit(h, 0.);
                d.direction = Vec3::ZERO;
                assert!(f.damage(&mut b, &d, 0.));
            }
            assert_eq!(f.step(&mut b), 64);
            let (w, mut q) = (floor(), impacts());
            for _ in 0..150 {
                b.step(&w, &mut q);
                f.step(&mut b);
                q.clear();
            }
            assert_eq!(b.iter().count(), 32 + 15);
            assert!(b.iter().all(|(_, p)| p.mass() == 0. || p.center().y > 40.));
        }
        f.break_event(&mut b, "drop");
        while f.step(&mut b) > 0 {}
        assert_eq!(f.evicted(), 32);
        assert_eq!(b.iter().count(), CAPACITY);
        let first = if sleepers { 32 } else { 0 };
        assert!(meshes(&f, &b).into_iter().eq((0..544).filter(|i| !(first..first + 32).contains(i))));
    }
}
#[test]
fn checkpoint_with_pending_spawns_continues_exactly() {
    let (mut b, mut f, _) = scene(3, 24, 0, false);
    let (w, mut q) = (floor(), impacts());
    b.step(&w, &mut q);
    f.break_event(&mut b, "drop");
    assert_eq!(f.step(&mut b), 48);
    let (mut copy, mut other, _) = scene(3, 24, 0, false);
    let bytes = serde_json::to_vec(&f.save_with_bodies(&b)).unwrap();
    copy.restore(&b.save(), &w).unwrap();
    other.adopt(&copy, &serde_json::from_slice(&bytes).unwrap()).unwrap();
    for _ in 0..120 {
        b.step(&w, &mut q);
        q.clear();
        copy.step(&w, &mut q);
        q.clear();
        assert_eq!(f.step(&mut b), other.step(&mut copy));
        assert_eq!(f.save(&b), other.save(&copy));
    }
    assert_eq!(serde_json::to_vec(&b.save()).unwrap(), serde_json::to_vec(&copy.save()).unwrap());
    assert_eq!(
        serde_json::to_vec(&f.save_with_bodies(&b)).unwrap(),
        serde_json::to_vec(&other.save_with_bodies(&copy)).unwrap()
    );
}
#[test]
fn rejected_saves_are_atomic() {
    let (mut b, mut f, _) = scene(2, 3, 0, false);
    f.break_event(&mut b, "drop");
    f.step(&mut b);
    let saved = f.save(&b);
    let (mut copy, mut other, _) = scene(2, 3, 0, false);
    let before = other.save(&copy);
    let mut corrupt = serde_json::to_value(&saved).unwrap();
    corrupt[1]["origin"][1] = serde_json::json!([0., 0., 0., 0.]);
    for bad in [saved[..1].to_vec(), serde_json::from_value(corrupt).unwrap()] {
        let errors = other.restore(&mut copy, &bad).unwrap_err();
        assert_eq!(errors[0].info.code, "E0802");
        assert_eq!(before, other.save(&copy));
    }
    let (mut changed, mut scene4, _) = scene(2, 4, 0, false);
    assert_eq!(scene4.restore(&mut changed, &saved).unwrap_err()[0].info.code, "E0802");
    let mut checkpoint = serde_json::to_value(f.save_with_bodies(&b)).unwrap();
    checkpoint["pool"][1] = checkpoint["pool"][0].clone();
    assert_eq!(other.adopt(&b, &serde_json::from_value(checkpoint).unwrap()).unwrap_err()[0].info.code, "E0802");
    assert_eq!(before, other.save(&copy));
}

#[test]
fn swapped_piece_handles_are_rejected() {
    let (mut b, mut f, _) = scene(1, 3, 1, false);
    let h = b.iter().next().unwrap().0;
    assert!(f.damage(&mut b, &hit(h, 0.25), 0.));
    f.step(&mut b);
    let mut checkpoint = serde_json::to_value(f.save_with_bodies(&b)).unwrap();
    checkpoint["handles"][0].as_array_mut().unwrap().swap(0, 2);
    let (_, mut other, _) = scene(1, 3, 1, false);
    assert_eq!(other.adopt(&b, &serde_json::from_value(checkpoint).unwrap()).unwrap_err()[0].info.code, "E0802");
}

#[test]
fn far_hit_still_detaches_nearest() {
    let (mut b, mut f, ids) = scene(1, 3, 1, false);
    assert!(f.damage(&mut b, &hit(ids[0], 1e20), 0.));
    assert_eq!(f.detached(0), 4);
}

fn run(seed: u32) -> Vec<[Pose; 3]> {
    let (mut b, mut f, ids) = scene(1, 3, 0, false);
    let (w, mut q) = (floor(), impacts());
    let mut trace = Vec::with_capacity(3600);
    let mut d = hit(ids[0], center(seed as usize % 3, 3).x);
    d.direction = Vec3::new(seed as f32 - 2., 1., 2.).normalize();
    d.impulse = 4. + seed as f32;
    for tick in 0..3600 {
        section_begin();
        b.step(&w, &mut q);
        for impact in q.drain() {
            f.impact(&mut b, &impact, 0.1);
        }
        if tick == seed {
            assert!(f.damage(&mut b, &d, 0.));
        }
        f.step(&mut b);
        f.events.clear();
        let mut poses = [Pose::at(Vec3::ZERO); 3];
        let mut count = 0;
        f.draw(&b, 1., |mesh, pose| {
            assert!(pose.rotation().is_normalized());
            let i = if mesh == 1000 { 1 } else { mesh as usize };
            let p = pose.position() + pose.rotation() * center(i, 3);
            assert!(p.is_finite() && p.y > 0., "seed {seed} tick {tick} mesh {mesh} {p:?}");
            poses[i] = pose;
            count += 1;
        });
        assert_eq!(count, if tick < seed { 1 } else { 3 });
        for (_, p) in b.iter() {
            assert!(p.velocity().is_finite() && p.spin().is_finite());
        }
        trace.push(poses);
        assert_eq!(section_end(), 0);
    }
    trace
}
#[test]
fn five_reproducible_minutes_without_allocations() {
    std::thread::scope(|scope| {
        for seed in 0..5 {
            scope.spawn(move || assert!(run(seed) == run(seed), "seed {seed}"));
        }
    });
}

#[test]
fn one_contact_releases_both_owners_without_reapplying_impulse() {
    let (mut b, mut f, ids) = scene(2, 3, 0, true);
    let impact = Impact {
        body: ids[0],
        other: Bodies::object(ids[1]),
        impulse: 6.,
        speed: 4.,
        point: Vec3::new(0., 2., 0.5),
        normal: -Vec3::Z,
        surface: SurfaceId(0),
        other_surface: SurfaceId(0),
    };
    for (&h, sign) in ids.iter().zip([-1., 1.]) {
        b.set_velocity(h, Vec3::Z * sign * 2., Vec3::ZERO);
    }
    assert!(f.impact(&mut b, &impact, 0.));
    assert!(!f.impact(&mut b, &impact, 0.));
    assert_eq!(f.step(&mut b), 6);
    let mut momentum = [Vec3::ZERO; 2];
    for (_, p) in b.iter() {
        momentum[usize::from(p.center().z > 0.5)] += p.mass() * p.velocity();
    }
    assert!(momentum[0].distance(-Vec3::Z * 6.) < 1e-5);
    assert!(momentum[1].distance(Vec3::Z * 6.) < 1e-5);
}

#[test]
fn changed_anchors_cannot_leave_floating_pieces_on_restore() {
    let (mut b, mut f, ids) = scene(1, 3, 1, false);
    assert!(f.damage(&mut b, &hit(ids[0], 0.25), 0.));
    f.step(&mut b);
    let (mut copy, mut other, _) = scene(1, 3, 4, false);
    assert_eq!(other.restore(&mut copy, &f.save(&b)).unwrap_err()[0].info.code, "E0802");
}

#[test]
fn mismatched_motion_is_rejected() {
    let (mut b, mut f, _) = scene(1, 3, 0, false);
    f.break_event(&mut b, "drop");
    f.step(&mut b);
    let mut checkpoint = serde_json::to_value(f.save_with_bodies(&b)).unwrap();
    let velocity = &mut checkpoint["objects"][0]["pieces"][0][0]["Moving"]["velocity"];
    assert_eq!(*velocity, serde_json::json!([0.0, 0.0, 0.0]));
    *velocity = serde_json::json!([10., 0., 0.]);
    let (_, mut other, _) = scene(1, 3, 0, false);
    assert_eq!(other.adopt(&b, &serde_json::from_value(checkpoint).unwrap()).unwrap_err()[0].info.code, "E0802");
}
