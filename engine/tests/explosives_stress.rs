//! Black-box blast regressions. Run ignored cases individually to reproduce reported bugs.
use angine_engine::{
    combat::{BlastScene, Charge, Damage, ExplosiveNames, ExplosiveSet, Explosives, NOBODY},
    core::{
        event::EventQueue,
        measure::{CountingAlloc, section_begin, section_end},
        pool::{Handle, WhenFull},
    },
    fracture::{Definition, Fractures, Material, Record},
    physics::{Bodies, BodiesConfig, Body, BodyDesc, Collider, Impact, ObjectId, Pose, Shape, StaticWorld},
};
use glam::Vec3 as V;
use std::fs;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;
const NAMES: ExplosiveNames<'static> =
    ExplosiveNames { kinds: &["blast"], effects: &["flash"], sounds: &["boom", "crack"], events: &["alarm"] };
const BARREL: &str = include_str!("../examples/explosives/barrel.ron");
const GRENADE: &str = include_str!("../examples/explosives/grenade.ron");

fn wall(id: u32, p: V, h: V) -> Collider {
    Collider::new(id, Shape::cuboid(h).unwrap(), Pose::at(p))
}
fn ball(p: V, v: V) -> BodyDesc {
    let mut d = BodyDesc::dynamic(Shape::sphere(0.05).unwrap(), 1000., Pose::at(p)).unwrap();
    d.velocity = v;
    d
}
struct Game {
    e: Explosives,
    b: Bodies,
    f: Fractures,
    w: StaticWorld,
    d: EventQueue<Damage>,
    imp: EventQueue<Impact>,
}
impl Game {
    fn new(n: usize) -> Self {
        let set = ExplosiveSet::load_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/explosives"), &NAMES).unwrap();
        Self {
            e: Explosives::new(set, n),
            b: Bodies::new(BodiesConfig { bodies: n, ..Default::default() }),
            f: Fractures::new(32),
            w: StaticWorld::build(&[], &[]),
            d: EventQueue::new(2048, WhenFull::Reject),
            imp: EventQueue::new(128, WhenFull::Reject),
        }
    }
    fn spawn(&mut self, p: V) -> Handle<Body> {
        self.b.spawn(&BodyDesc::kinematic(Shape::sphere(0.1).unwrap(), Pose::at(p))).unwrap()
    }
    fn barrel(&mut self, p: V) -> Handle<Charge> {
        let h = self.spawn(p);
        self.e.place(self.e.set().id("barrel").unwrap(), &self.b, h).unwrap()
    }
    fn hold(&mut self, p: V, source: ObjectId) -> Handle<Charge> {
        self.e.hold(self.e.set().id("grenade").unwrap(), source, p).unwrap()
    }
    fn fire(&mut self, p: V, source: ObjectId) {
        let h = self.hold(p, source);
        self.e.detonate(h)
    }
    fn blast(&mut self, player: ObjectId) -> V {
        self.e.step(BlastScene {
            world: &self.w,
            bodies: &mut self.b,
            fractures: &mut self.f,
            damage: &mut self.d,
            player,
        })
    }
    fn step(&mut self) {
        self.b.step(&self.w, &mut self.imp);
        for i in self.imp.drain() {
            self.e.impact(&self.b, &i);
            self.f.impact(&mut self.b, &i, 0.3);
        }
        assert!(self.blast(NOBODY).is_finite());
        for d in self.d.drain() {
            assert!(d.amount.is_finite() && d.impulse.is_finite() && d.point.is_finite() && d.direction.is_finite());
            self.e.damage(&self.b, &d);
            self.f.damage(&mut self.b, &d, 0.3);
        }
        self.f.step(&mut self.b);
    }
    fn state(&self) -> Vec<u8> {
        serde_json::to_vec(&(self.b.save(), self.f.save_with_bodies(&self.b), self.e.save())).unwrap()
    }
}

#[test]
fn coincident_player_body_and_two_charges() {
    let mut g = Game::new(8);
    let p = g.b.spawn(&BodyDesc::kinematic(Shape::capsule(0.35, 1.8).unwrap(), Pose::at(V::ZERO))).unwrap();
    let h = g.b.spawn(&ball(V::ZERO, V::ZERO)).unwrap();
    g.fire(V::ZERO, NOBODY);
    g.fire(V::ZERO, NOBODY);
    assert_eq!(g.blast(Bodies::object(p)), V::Y * 400.);
    assert_eq!(g.d.len(), 4);
    for d in g.d.drain() {
        assert_eq!(d.direction, V::Y);
        assert_eq!(d.amount, 100.);
        assert!(d.point.is_finite());
    }
    assert!(g.b.get(h).unwrap().velocity().is_finite());
}
fn hit(walls: &[Collider], from: V, to: V, half: V) -> f32 {
    let mut g = Game::new(2);
    g.w = StaticWorld::build(&[], walls);
    g.b.spawn(&BodyDesc::kinematic(Shape::cuboid(half).unwrap(), Pose::at(to))).unwrap();
    g.fire(from, NOBODY);
    g.blast(NOBODY);
    g.d.drain().next().map_or(0., |d| d.amount)
}

#[test]
fn cover_and_openings() {
    let x = V::X;
    let far = x * 2.;
    let small = V::splat(0.1);
    let full = hit(&[], V::ZERO, far, small);
    let slab = |z: f32, width: f32| wall(0, V::new(1., 0., z), V::new(0.01, 2., width));
    assert!(full > 0.);
    assert_eq!(hit(&[slab(0., 2.)], V::ZERO, far, small), 0.);
    assert_eq!(hit(&[slab(0., 2.)], V::ZERO, x * 1.11, small), 0.);
    assert_eq!(hit(&[slab(0., 2.)], x * 0.94, far, small), 0.);
    let corner = wall(1, V::new(1.5, 0., 0.5), V::new(0.5, 2., 0.02));
    assert_eq!(hit(&[slab(0., 0.5), corner], V::ZERO, far + V::Z * 0.8, small), 0.);
    for gap in [0.03, 0.9] {
        let z = 1. + gap / 2.;
        let right = wall(1, V::new(1., 0., z), V::new(0.01, 2., 1.));
        assert_eq!(hit(&[slab(-z, 1.), right], V::ZERO, far, small), full);
    }
    let large = V::new(0.1, 1., 1.);
    for panel in [slab(-0.95, 1.), slab(0., 0.15)] {
        let partial = hit(&[panel], V::ZERO, far, large);
        assert!(partial > 0. && partial < hit(&[], V::ZERO, far, large), "{partial}");
    }
    let floor = wall(2, -V::Y * 0.5, V::new(4., 0.5, 4.));
    assert_eq!(hit(std::slice::from_ref(&floor), V::Y * 0.05, -V::Y * 2., small), 0.);
    assert!(hit(std::slice::from_ref(&floor), V::Y * 0.05, far + V::Y * 0.1, small) > 0.);
}

#[test]
#[ignore = "bug: 6 mm wall leaks full blast to a touching target"]
fn very_thin_wall_touching_target() {
    let panel = wall(0, V::X, V::new(0.003, 1., 1.));
    assert_eq!(hit(&[panel], V::ZERO, V::X * 1.103, V::splat(0.1)), 0.);
}

#[test]
fn grid_ring_and_two_simultaneous_sources() {
    for ring in [false, true] {
        let mut g = Game::new(110);
        let mut points = Vec::new();
        for i in 0..100 {
            let a = i as f32 * std::f32::consts::TAU / 100.;
            let p =
                if ring { V::new(a.cos(), 0., a.sin()) * 10. } else { V::new((i % 10) as f32, 0., (i / 10) as f32) };
            g.barrel(p);
            points.push(p);
        }
        let source = ObjectId::Moving(500);
        let start = points[0];
        g.fire(start, source);
        for tick in 0..13 {
            g.blast(NOBODY);
            let blasts = g.e.blasts();
            assert_eq!(blasts.len(), if tick == 12 { 5 } else { 8 });
            if tick == 0 {
                assert!(
                    blasts.windows(2).all(|w| w[0].position.distance(start) <= w[1].position.distance(start) + 1e-5)
                );
            }
            for b in &blasts[usize::from(tick == 0)..] {
                assert_eq!(b.source, source);
                let i = points.iter().position(|p| *p == b.position).unwrap();
                points.swap_remove(i);
            }
            for d in g.d.drain() {
                assert_eq!(d.source, source);
                g.e.damage(&g.b, &d);
            }
        }
        assert!(points.is_empty());
        assert_eq!(g.e.waiting(), 0);
        assert_eq!(g.e.stats().damage_lost, 0);
    }
    let mut g = Game::new(32);
    for i in 0..2 {
        let p = V::X * (i as f32 * 30.);
        for j in 1..=10 {
            g.barrel(p + V::Z * (j as f32 * 0.4));
        }
        g.fire(p, ObjectId::Moving(100 + i));
    }
    let mut counts = [0; 2];
    for tick in 0..3 {
        g.blast(NOBODY);
        if tick == 0 {
            assert_eq!(g.e.blasts()[1].position, V::X * 30.);
        }
        for b in g.e.blasts() {
            let i = usize::from(b.position.x > 15.);
            counts[i] += 1;
            assert_eq!(b.source, ObjectId::Moving(100 + i as u32));
        }
        g.d.clear();
    }
    assert_eq!(counts, [11, 11]);
}

#[test]
fn capacities_and_nearest_first() {
    let mut g = Game::new(520);
    for i in (1..=260).rev() {
        g.spawn(V::X * (0.2 + i as f32 * 0.02));
    }
    g.d = EventQueue::new(3, WhenFull::Reject);
    g.fire(V::ZERO, NOBODY);
    g.blast(NOBODY);
    assert_eq!(g.e.stats().truncated, 1);
    assert_eq!(g.e.stats().damage_lost, 253);
    assert_eq!(
        g.d.drain().map(|d| d.target).collect::<Vec<_>>(),
        [ObjectId::Moving(259), ObjectId::Moving(258), ObjectId::Moving(257)]
    );
    let mut g = Game::new(520);
    for i in 0..513 {
        g.b.spawn(&BodyDesc::fixed(Shape::sphere(0.1).unwrap(), Pose::at(V::X * (10. + i as f32)))).unwrap();
    }
    g.fire(V::ZERO, NOBODY);
    g.blast(NOBODY);
    assert_eq!(g.e.stats().truncated, 1);
}

#[test]
#[ignore = "bug: damage_lost misses recycled damage"]
fn recycling_damage_queue_reports_displaced_hits() {
    let mut g = Game::new(4);
    g.d = EventQueue::new(1, WhenFull::RecycleOldest);
    g.spawn(V::X);
    g.spawn(-V::X);
    g.fire(V::ZERO, NOBODY);
    g.blast(NOBODY);
    assert_eq!(g.d.len(), 1);
    assert_eq!(g.d.stats().recycled, 1);
    assert_eq!(g.e.stats().damage_lost, 1);
}

#[test]
fn full_pools_and_hand_fuse() {
    let mut g = Game::new(1);
    let h = g.hold(V::ZERO, NOBODY);
    assert!(g.e.hold(g.e.set().id("grenade").unwrap(), NOBODY, V::ZERO).is_none());
    assert_eq!(g.e.stats().rejected, 1);
    g.spawn(V::X);
    assert!(!g.e.throw(h, &mut g.b, &ball(V::ZERO, V::X * 40.)));
    assert_eq!(g.b.stats().rejected, 1);
    assert!(g.e.get(h).unwrap().body.is_none());
    g.e.arm(h);
    for i in 1..=90 {
        g.e.carry(h, V::Y * i as f32);
        g.step();
        assert_eq!(g.e.blasts().len(), usize::from(i == 90));
    }
    assert_eq!(g.e.blasts()[0].position, V::Y * 90.);
}

#[test]
fn orphan_and_reused_slots() {
    for wait in [0, 1, 2] {
        let mut g = Game::new(10);
        if wait == 2 {
            for _ in 0..8 {
                g.fire(V::ZERO, NOBODY);
            }
        }
        let h = g.hold(V::ZERO, NOBODY);
        assert!(g.e.throw(h, &mut g.b, &ball(V::ZERO, V::ZERO)));
        let body = g.e.get(h).unwrap().body.unwrap();
        if wait > 0 {
            g.e.detonate(h);
        }
        if wait != 1 {
            g.step();
        }
        if wait == 2 {
            assert_eq!(g.e.waiting(), 1);
        }
        g.b.despawn(body);
        let new = g.spawn(V::X);
        assert_eq!(Bodies::object(body), Bodies::object(new));
        g.step();
        assert_eq!(g.e.stats().orphaned, 1);
        assert!(g.e.blasts().is_empty());
        assert!(g.b.get(new).is_some());
        let replacement = g.hold(V::Y, NOBODY);
        g.e.detonate(h);
        g.step();
        assert!(g.e.get(replacement).is_some());
        assert!(g.e.blasts().is_empty());
    }
}
fn room() -> StaticWorld {
    let mut walls = Vec::new();
    for axis in [V::X, V::Y, V::Z] {
        for sign in [-1., 1.] {
            walls.push(wall(walls.len() as u32, axis * sign * 4.25, V::splat(4.5) - axis * 4.25));
        }
    }
    StaticWorld::build(&[], &walls)
}

#[test]
fn close_fast_throws() {
    for axis in [V::X, -V::Y] {
        let mut g = Game::new(2);
        g.w = StaticWorld::build(&[], &[wall(0, axis * 0.11, V::splat(5.) - axis.abs() * 4.99)]);
        let h = g.hold(V::ZERO, NOBODY);
        assert!(g.e.throw(h, &mut g.b, &ball(V::ZERO, axis * 40.)));
        let b = g.e.get(h).unwrap().body.unwrap();
        for _ in 0..10 {
            g.step();
            let p = g.b.get(b).unwrap().center();
            assert!(p.dot(axis) < 0.1, "{axis} {p}");
        }
    }
}

#[test]
fn restore_in_flight_and_waiting_chain() {
    let mut g = Game::new(32);
    g.w = room();
    for i in 0..16 {
        g.barrel(V::X * (i as f32 * 0.3 - 2.));
    }
    let h = g.hold(V::Y, NOBODY);
    g.e.arm(h);
    assert!(g.e.throw(h, &mut g.b, &ball(V::Y, V::X * 3.)));
    g.fire(V::ZERO, ObjectId::Moving(100));
    g.step();
    assert!(g.e.waiting() > 0);
    let save = g.state();
    let replay = |g: &mut Game| {
        let mut trace = Vec::new();
        for _ in 0..100 {
            g.step();
            trace.push((g.e.blasts().to_vec(), g.state()));
        }
        trace
    };
    let expected = replay(&mut g);
    let (b, f, e) = serde_json::from_slice(&save).unwrap();
    g.b.restore(&b, &g.w).unwrap();
    g.f.adopt(&g.b, &f).unwrap();
    g.e.restore(&e, &g.b).unwrap();
    assert!(g.e.blasts().is_empty());
    for (i, (a, b)) in expected.iter().zip(replay(&mut g)).enumerate() {
        assert!(*a == b, "step {i}");
    }
}

#[test]
fn damaged_saves_are_atomic() {
    let mut g = Game::new(4);
    let h = g.hold(V::Y, NOBODY);
    g.e.arm(h);
    g.e.detonate(h);
    let original = g.state();
    for field in ["kind", "fuse", "waiting", "kinds"] {
        let mut s = serde_json::to_value(g.e.save()).unwrap();
        match field {
            "kind" => s["charges"]["items"][0]["kind"] = 999.into(),
            "fuse" => s["charges"]["items"][0]["fuse"] = 999.into(),
            "waiting" => s["waiting"] = serde_json::json!([s["waiting"][0], s["waiting"][0]]),
            _ => s["kinds"][0] = "changed".into(),
        }
        let err = g.e.restore(&serde_json::from_value(s).unwrap(), &g.b).unwrap_err();
        assert!(err.to_string().contains("E1302"));
        assert!(original == g.state());
    }
}
struct Files(std::path::PathBuf);
impl Files {
    fn new(label: &str) -> Self {
        let p = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("angine-explosives-{label}-{}", std::process::id()));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn write(&self, name: &str, data: &str) {
        fs::write(self.0.join(name), data).unwrap();
    }
}
impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "bug: restore accepts changed damage with unchanged file names"]
fn changed_damage_same_names() {
    let mut g = Game::new(4);
    let h = g.hold(V::ZERO, NOBODY);
    g.e.arm(h);
    let dir = Files::new("changed");
    dir.write("barrel.ron", BARREL);
    dir.write("grenade.ron", &GRENADE.replace("100.0", "900.0"));
    let mut other = Explosives::new(ExplosiveSet::load_dir(&dir.0, &NAMES).unwrap(), 4);
    let err = other.restore(&g.e.save(), &g.b).unwrap_err();
    assert!(err.to_string().contains("E1302"));
    assert_eq!(other.iter().count(), 0);
}

#[test]
fn different_set_rejected_without_mutation() {
    let mut g = Game::new(4);
    let h = g.hold(V::ZERO, NOBODY);
    g.e.arm(h);
    let dir = Files::new("different");
    dir.write("mine.ron", BARREL);
    let mut other = Explosives::new(ExplosiveSet::load_dir(&dir.0, &NAMES).unwrap(), 4);
    let before = serde_json::to_vec(&other.save()).unwrap();
    let err = other.restore(&g.e.save(), &g.b).unwrap_err();
    assert!(err.to_string().contains("E1302"));
    assert_eq!(before, serde_json::to_vec(&other.save()).unwrap());
}

#[test]
fn file_errors_in_one_pass() {
    let dir = Files::new("errors");
    let missing = ExplosiveSet::load_dir(dir.0.join("missing"), &NAMES).unwrap_err();
    assert!(missing[0].to_string().contains("E0560"));
    dir.write("missing.ron", "(inner: 1.0)");
    dir.write("swapped.ron", &GRENADE.replace("1.0, outer: 6.0", "6.0, outer: 1.0"));
    dir.write(
        "bad.ron",
        &BARREL
            .replace("120.0", "NaN")
            .replace("300.0", "1e20")
            .replace("[Damage", "[Damage, Damage")
            .replace("blast", "blst")
            .replace("flash\"", "flsh\"")
            .replace("boom", "bom")
            .replace("alarm", "alrm"),
    );
    let errors = ExplosiveSet::load_dir(&dir.0, &NAMES).unwrap_err();
    let report = errors.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n");
    for field in [
        "missing.ron",
        "swapped.ron",
        "inner",
        "damage",
        "impulse",
        "triggers",
        "blast",
        "flash",
        "boom",
        "alarm",
        "E0561",
        "E0562",
        "E0563",
    ] {
        assert!(report.contains(field), "{field}: {report}");
    }
    assert_eq!(errors.len(), 9, "{report}");
    for e in errors {
        let msg = e.to_string();
        assert!(msg.lines().any(|l| l.trim().strip_prefix("düzelt:").is_some_and(|s| !s.trim().is_empty())));
    }
}
fn panel(g: &mut Game, p: V) {
    let b = g.b.spawn(&BodyDesc::fixed(Shape::cuboid(V::new(0.2, 0.1, 0.1)).unwrap(), Pose::at(p))).unwrap();
    let centers = [-V::X * 0.1, V::X * 0.1];
    let hulls = centers.map(|c| {
        std::array::from_fn::<_, 8, _>(|i| {
            let a = |bit: usize| if i & (1 << bit) == 0 { -0.1 } else { 0.1 };
            c + V::new(a(0), a(1), a(2))
        })
    });
    let pieces = [0, 1].map(|i| Record {
        mesh: i as u32,
        hull: &hulls[i],
        center: centers[i],
        radius: 0.18,
        mass: 1.,
        neighbours: 1 << (1 - i),
    });
    g.f.add(
        &g.b,
        b,
        Definition {
            mesh: 0,
            material: Material::Ceramic,
            threshold: Some(1.),
            anchors: 0,
            break_event: None,
            pieces: &pieces,
        },
    )
    .unwrap();
}

#[test]
fn fracture_body_pressure() {
    let mut g = Game::new(1);
    panel(&mut g, V::Y);
    g.fire(V::ZERO, NOBODY);
    g.blast(NOBODY);
    g.d.clear();
    assert_eq!(g.f.detached(0), 3);
    g.f.step(&mut g.b);
    assert_eq!(g.b.iter().count(), 1);
    assert!(g.b.stats().rejected + g.b.stats().recycled > 0);
}

#[test]
#[ignore = "bug: 512-piece pool evictions have no loss counter"]
fn fracture_capacity_counts_evictions() {
    let mut g = Game::new(600);
    // 514 loose pieces in 600 body slots isolate the fracture limit.
    for i in 0..257 {
        let p = V::X * (i as f32 * 20.);
        panel(&mut g, p);
        g.fire(p, NOBODY);
        g.blast(NOBODY);
        g.d.clear();
        assert_eq!(g.f.step(&mut g.b), 2);
    }
    assert_eq!(g.b.iter().count(), 512);
    assert_eq!(g.b.stats().recycled + g.b.stats().rejected, 2);
}
fn play(mut seed: u32) -> Vec<u8> {
    let mut g = Game::new(16);
    g.w = room();
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216. * 2. - 1.
    };
    let mut trace = Vec::new();
    for tick in 0u32..3600 {
        section_begin();
        if tick % 20 == 0 {
            let p = V::new(random(), random(), random()) * 2.;
            let v = V::new(random(), random(), random()) * 6.;
            let h = g.hold(p, ObjectId::Moving(42));
            assert!(g.e.throw(h, &mut g.b, &ball(p, v)));
        }
        g.step();
        for (_, b) in g.b.iter() {
            let p = b.center();
            let v = b.velocity();
            assert!(p.is_finite() && v.is_finite() && b.spin().is_finite() && b.pose().rotation().is_finite());
            assert!(p.abs().max_element() <= 4., "escaped at {tick}: {p}");
            // A throw starts below 11 m/s. At most four preceding grenades add 15 m/s each.
            assert!(v.length() < 80., "speed at {tick}: {v}");
        }
        assert_eq!(section_end(), 0);
        for (_, b) in g.b.iter() {
            for x in b.pose().rotation().to_array() {
                trace.extend(x.to_le_bytes());
            }
            for a in [b.center(), b.velocity(), b.spin()] {
                for x in a.to_array() {
                    trace.extend(x.to_le_bytes());
                }
            }
        }
        for b in g.e.blasts() {
            trace.extend(tick.to_le_bytes());
            for x in b.position.to_array() {
                trace.extend(x.to_le_bytes());
            }
        }
    }
    trace.extend(g.state());
    trace
}

#[test]
#[ignore = "slow: five one-minute trajectories twice"]
fn random_replay() {
    for seed in 1..=5 {
        assert!(play(seed) == play(seed), "seed {seed}");
    }
}

#[test]
#[ignore = "bug: queued charge detonates at origin after fracture despawns its body"]
fn queued_charge_loses_body_during_earlier_blast() {
    let mut g = Game::new(4);
    let p = V::X * 3.;
    panel(&mut g, p);
    let body = g.b.iter().next().unwrap().0;
    g.fire(p, NOBODY);
    let h = g.e.place(g.e.set().id("grenade").unwrap(), &g.b, body).unwrap();
    g.e.detonate(h);
    g.blast(NOBODY);
    assert_eq!(g.f.detached(0), 3);
    assert_eq!(g.e.blasts().len(), 1, "{:?}", g.e.blasts());
    assert_eq!(g.e.stats().orphaned, 1);
}

#[test]
fn maximum_values_and_equal_radii() {
    let dir = Files::new("limits");
    dir.write(
        "max.ron",
        &BARREL
            .replace("0.8, outer: 4.0", "100.0, outer: 100.0")
            .replace("120.0", "1000000.0")
            .replace("300.0", "1000000.0"),
    );
    let mut g = Game::new(4);
    g.e = Explosives::new(ExplosiveSet::load_dir(&dir.0, &NAMES).unwrap(), 4);
    let h = g.e.hold(g.e.set().id("max").unwrap(), NOBODY, V::ZERO).unwrap();
    g.e.detonate(h);
    let target = g.b.spawn(&ball(V::X, V::ZERO)).unwrap();
    g.spawn(V::X * 101.);
    g.blast(NOBODY);
    assert_eq!(g.d.len(), 1);
    assert_eq!(g.d.drain().next().unwrap().amount, 1e6);
    assert!(g.b.get(target).unwrap().velocity().length() <= 15.0001);
}
