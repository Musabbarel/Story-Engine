use glam::{DVec3, Mat4, Quat, Vec3};

use super::*;
use crate::core::event::EventQueue;
use crate::core::measure;
use crate::core::names::Names;
use crate::core::pool::WhenFull;
use crate::physics::{Collider, ObjectId, Pose, Scene, Shape, StaticWorld, Triangle};

fn clips() -> Vec<ClipInfo<'static>> {
    let clip = |name, seconds, m: &[Marker]| ClipInfo { name, seconds, markers: Markers::of(m) };
    use Marker::*;
    vec![
        clip("pistol_draw", 0.3, &[]),
        clip("pistol_idle", 1.0, &[]),
        clip("pistol_fire", 0.25, &[Eject]),
        clip("pistol_reload", 1.2, &[ReloadDone]),
        clip("pistol_holster", 0.3, &[]),
        clip("rifle_draw", 0.5, &[]),
        clip("rifle_idle", 1.0, &[]),
        clip("rifle_fire", 0.1, &[]),
        clip("rifle_reload", 2.0, &[]),
        clip("rifle_holster", 0.5, &[]),
        clip("sword_draw", 0.4, &[]),
        clip("sword_idle", 1.0, &[]),
        clip("sword_swing", 0.6, &[HitStart, HitEnd]),
        clip("sword_holster", 0.4, &[]),
    ]
}

fn with_names<T>(f: impl FnOnce(&Names) -> T) -> T {
    let clips = clips();
    f(&Names {
        models: &["pistol", "rifle", "sword"],
        sockets: &["hand_r", "hip"],
        sounds: &["shot", "magazine", "click", "swish"],
        clips: &clips,
        kinds: &["bullet", "blade"],
        events: &["open_door"],
        ..Names::NONE
    })
}

fn items() -> ItemSet {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/items");
    with_names(|n| ItemSet::load_dir(dir, n)).unwrap_or_else(|e| panic!("{e:?}"))
}

/// An item from a `use:` line, with the pistol's clips.
fn item(action: &str) -> Item {
    let text = format!(
        r#"(model: "pistol", socket: "hand_r", clips: {{ "draw": "pistol_draw", "idle": "pistol_idle",
        "use": "pistol_fire", "reload": "pistol_reload", "holster": "pistol_holster" }}, use: {action})"#
    );
    with_names(|n| ItemSet::parse(&[("t", "t.ron", &text)], n)).unwrap_or_else(|e| panic!("{e:?}")).all()[0].clone()
}

fn queue<T>() -> EventQueue<T> {
    EventQueue::new(1024, WhenFull::Reject)
}

fn ball(id: u32, at: Vec3, radius: f32) -> Collider {
    Collider::new(id, Shape::sphere(radius).unwrap(), Pose::at(at))
}

/// A square of side `2 * h` facing Z at `z`.
fn wall(z: f32, h: f32) -> [Triangle; 2] {
    let [a, b, c, d] = [(-h, -h), (h, -h), (h, h), (-h, h)].map(|(x, y)| Vec3::new(x, y, z));
    [Triangle::new(a, b, c), Triangle::new(a, c, d)]
}

#[test]
fn pistol_rifle_and_sword_come_from_ron_only() {
    let set = items();
    let names: Vec<_> = set.all().iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["pistol", "rifle", "sword"]);
    let pistol = set.get("pistol").unwrap();
    assert_eq!(pistol.sound(SoundName::Dry), Some(2));
    assert_eq!(pistol.clip(ClipName::Reload), Some(3));
    assert!(matches!(set.get("rifle").unwrap().action, ActionDef::Shoot { automatic: true, .. }));
    assert!(matches!(set.get("sword").unwrap().action, ActionDef::Melee(_)));
}

#[test]
fn all_problems_are_reported_with_the_closest_name() {
    let bad = r#"(model: "pistl", socket: "hand_r", clips: { "drwa": "pistol_draw", "idle": "pistol_idl" },
        use: Shoot(damage: -1.0, kind: "bulet", interval: 0.0, magazine: 0))"#;
    let typo = r#"(model: "pistol", socket: "hand_r", clips: {}, use: Inspekt)"#;
    let errors = with_names(|n| ItemSet::parse(&[("a", "a.ron", bad), ("b", "b.ron", typo)], n)).unwrap_err();
    let text: String = errors.iter().map(|e| format!("{e}\n")).collect();
    for part in [
        "E0551",
        "E0552",
        "E0553",
        "E0554",
        "sınır: pistol",
        "sınır: draw",
        "sınır: pistol_idle",
        "sınır: bullet",
        "b.ron",
        "interval",
        "magazine",
        "no `reload`",
    ] {
        assert!(text.contains(part), "missing {part}:\n{text}");
    }
    assert_eq!(with_names(|n| ItemSet::load_dir("/nonexistent-items", n)).unwrap_err()[0].info.code, "E0550");
}

/// Steps until `want` steps passed, returning how often each output happened.
#[derive(Default, Debug)]
struct Count {
    fire: u32,
    eject: u32,
    reloaded: u32,
    swing_started: u32,
    swinging: u32,
    consumed: u32,
    used: u32,
    dry: u32,
}

impl Count {
    fn add(&mut self, o: WeaponOut) {
        self.fire += u32::from(o.fire);
        self.eject += u32::from(o.eject);
        self.reloaded += u32::from(o.reloaded);
        self.swing_started += u32::from(o.swing_started);
        self.swinging += u32::from(o.swinging);
        self.consumed += u32::from(o.consumed);
        self.used += u32::from(o.used);
        self.dry += u32::from(o.dry);
    }
}

fn run(w: &mut Weapon, item: &Item, steps: u32, input: WeaponInput) -> Count {
    let mut count = Count::default();
    for i in 0..steps {
        // Edges only on the first step.
        let now = if i == 0 { input } else { WeaponInput { use_held: input.use_held, ..Default::default() } };
        count.add(w.step(item, now));
    }
    count
}

const DRAW: WeaponInput = WeaponInput {
    draw: true,
    holster: false,
    use_pressed: false,
    use_held: false,
    reload: false,
    markers: Markers::NONE,
};

fn press() -> WeaponInput {
    WeaponInput { use_pressed: true, use_held: true, ..Default::default() }
}

#[test]
fn one_press_fires_once_and_automatic_repeats_while_held() {
    let set = items();
    let (pistol, rifle) = (set.get("pistol").unwrap(), set.get("rifle").unwrap());
    let mut w = Weapon::new(pistol, 1);
    run(&mut w, pistol, 30, DRAW);
    assert_eq!(w.state(), WeaponState::Idle);
    let c = run(&mut w, pistol, 120, press());
    assert_eq!((c.fire, c.eject, w.ammo()), (1, 1, 11));
    let mut w = Weapon::new(rifle, 1);
    run(&mut w, rifle, 60, DRAW);
    // 0.1 s interval: one shot every 6 steps.
    let c = run(&mut w, rifle, 60, press());
    assert_eq!((c.fire, c.eject, w.ammo()), (10, 10, 20));
    assert!(w.recoil().pitch > 0.0);
    run(&mut w, rifle, 200, WeaponInput::default());
    assert!(w.recoil().pitch.abs() < 1e-6);
}

#[test]
fn a_press_is_buffered_only_shortly() {
    let set = items();
    let pistol = set.get("pistol").unwrap();
    let mut w = Weapon::new(pistol, 1);
    // Draw takes 18 steps, the buffer 15: a press at step 10 fires, one at step 0 has expired.
    w.step(pistol, DRAW);
    assert_eq!(run(&mut w, pistol, 60, press()).fire, 0);
    let mut w = Weapon::new(pistol, 1);
    run(&mut w, pistol, 10, DRAW);
    assert_eq!(run(&mut w, pistol, 60, press()).fire, 1);
    // Two presses during one shot: one more shot, not two.
    let mut total = Count::default();
    total.add(w.step(pistol, press()));
    for _ in 0..2 {
        total.add(w.step(pistol, press()));
    }
    total.fire += run(&mut w, pistol, 60, WeaponInput::default()).fire;
    assert_eq!(total.fire, 2);
    // A press while holstered is forgotten.
    let mut w = Weapon::new(pistol, 1);
    w.step(pistol, press());
    assert_eq!(run(&mut w, pistol, 60, DRAW).fire, 0);
}

#[test]
fn reload_waits_for_the_event_and_can_be_interrupted() {
    let set = items();
    let pistol = set.get("pistol").unwrap();
    let mut w = Weapon::new(pistol, 1);
    run(&mut w, pistol, 30, DRAW);
    run(&mut w, pistol, 30, press());
    let reload = WeaponInput { reload: true, ..Default::default() };
    run(&mut w, pistol, 20, reload);
    // Holster before `reload_done`: nothing was moved.
    run(&mut w, pistol, 60, WeaponInput { holster: true, ..Default::default() });
    assert_eq!((w.state(), w.ammo(), w.reserve()), (WeaponState::Holstered, 11, 36));
    run(&mut w, pistol, 30, DRAW);
    w.step(pistol, reload);
    assert_eq!(w.state(), WeaponState::Reloading);
    let done = WeaponInput { markers: Markers::of(&[Marker::ReloadDone]), ..Default::default() };
    assert_eq!(w.step(pistol, done).reloaded, 1);
    assert_eq!((w.ammo(), w.reserve(), w.state()), (12, 35, WeaponState::Reloading));
    // Without the event (a dropped one, or a clip without it) the rounds move at the end.
    let mut w = Weapon::new(pistol, 1);
    run(&mut w, pistol, 30, DRAW);
    run(&mut w, pistol, 30, press());
    assert_eq!(run(&mut w, pistol, 100, reload).reloaded, 1);
    // An empty magazine clicks and reloads.
    let gun = item(r#"Shoot(damage: 1.0, kind: "bullet", interval: 0.1, magazine: 1, reserve: 1)"#);
    let mut w = Weapon::new(&gun, 1);
    run(&mut w, &gun, 30, DRAW);
    run(&mut w, &gun, 30, press());
    let c = run(&mut w, &gun, 100, press());
    assert_eq!((c.dry, c.fire, c.reloaded, w.ammo()), (1, 0, 1, 1));
}

#[test]
fn melee_window_from_events_and_from_time() {
    let set = items();
    let sword = set.get("sword").unwrap();
    let mut w = Weapon::new(sword, 1);
    run(&mut w, sword, 30, DRAW);
    w.step(sword, press());
    let mark = |m| WeaponInput { markers: Markers::of(&[m]), ..Default::default() };
    assert!(!w.step(sword, WeaponInput::default()).swinging);
    let start = w.step(sword, mark(Marker::HitStart));
    assert!(start.swinging && start.swing_started);
    assert!(w.step(sword, WeaponInput::default()).swinging);
    assert!(w.step(sword, mark(Marker::HitEnd)).swinging);
    assert!(!w.step(sword, WeaponInput::default()).swinging);
    // Holster during a swing waits for its end.
    w.step(sword, WeaponInput { holster: true, ..Default::default() });
    assert_eq!(w.state(), WeaponState::Using);
    run(&mut w, sword, 100, WeaponInput::default());
    assert_eq!(w.state(), WeaponState::Holstered);
    // The pistol clips have no hit events: the window is 30 % to 60 % of 15 steps.
    let club = item(r#"Melee(damage: 1.0, kind: "blade", base: (0.0, 0.0, 0.0), tip: (0.0, 0.0, -1.0))"#);
    let mut w = Weapon::new(&club, 1);
    run(&mut w, &club, 30, DRAW);
    let c = run(&mut w, &club, 60, press());
    assert_eq!((c.swing_started, c.swinging), (1, 5));
}

#[test]
fn consume_inspect_and_event_actions() {
    let drink = item("Consume(amount: 20.0, uses: 2)");
    let mut w = Weapon::new(&drink, 1);
    run(&mut w, &drink, 30, DRAW);
    assert_eq!(run(&mut w, &drink, 60, press()).consumed, 1);
    assert_eq!(run(&mut w, &drink, 60, press()).consumed, 1);
    let c = run(&mut w, &drink, 60, press());
    assert_eq!((c.consumed, c.dry), (0, 1));
    let map = item("Inspect");
    let mut w = Weapon::new(&map, 1);
    run(&mut w, &map, 30, DRAW);
    assert_eq!(run(&mut w, &map, 3, press()).used, 1);
    assert_eq!(w.state(), WeaponState::Using);
    w.step(&map, press());
    assert_eq!(w.state(), WeaponState::Idle);
    let key = item(r#"Event("open_door")"#);
    let mut w = Weapon::new(&key, 1);
    run(&mut w, &key, 30, DRAW);
    assert_eq!(run(&mut w, &key, 60, press()).used, 1);
}

#[test]
fn random_input_never_reaches_an_illegal_state() {
    let set = items();
    let extra = [item("Consume(amount: 1.0, uses: 100)"), item("Inspect")];
    for item in set.all().iter().chain(&extra) {
        let mut w = Weapon::new(item, 7);
        let total = u32::from(w.ammo()) + u32::from(w.reserve());
        let mut rng = Rng::new(99);
        let (mut presses, mut fired, mut held) = (0u32, 0u32, false);
        let mut seen = [0u32; 6];
        for step in 0..100_000 {
            let roll = |r: &mut Rng, p: f32| r.unit() < p;
            held = if held { !roll(&mut rng, 0.1) } else { roll(&mut rng, 0.1) };
            let mut markers = Markers::NONE;
            for m in [Marker::HitStart, Marker::HitEnd, Marker::Eject, Marker::ReloadDone] {
                if roll(&mut rng, 0.05) {
                    markers.insert(m);
                }
            }
            let input = WeaponInput {
                draw: roll(&mut rng, 0.03),
                holster: roll(&mut rng, 0.01),
                use_pressed: roll(&mut rng, 0.08),
                use_held: held,
                reload: roll(&mut rng, 0.02),
                markers,
            };
            let before = w.state();
            let out = w.step(item, input);
            presses += u32::from(input.use_pressed);
            fired += u32::from(out.fire);
            seen[w.state() as usize] += 1;
            assert!(!out.fire || (w.state() == WeaponState::Using && out.entered == Some(WeaponState::Using)));
            assert!(!out.swinging || matches!(item.action, ActionDef::Melee(_)));
            assert!(out.entered.is_some() || before == w.state(), "step {step}: silent change");
            if let ActionDef::Shoot { magazine, automatic, .. } = item.action {
                assert!(w.ammo() <= magazine);
                assert_eq!(u32::from(w.ammo()) + u32::from(w.reserve()) + fired, total, "step {step}");
                assert!(automatic || fired <= presses, "step {step}: {fired} shots for {presses} presses");
                if w.reserve() == 0 && w.ammo() == 0 {
                    w.add_reserve(5);
                    fired -= 5;
                }
            }
        }
        // Only shooting items reload.
        let shoots = matches!(item.action, ActionDef::Shoot { .. });
        for (i, &n) in seen.iter().enumerate() {
            let reachable = shoots || i != WeaponState::Reloading as usize;
            assert_eq!(n > 100, reachable, "{}: {seen:?}", item.name);
        }
    }
}

fn shooter(extra: &str) -> Item {
    let range = if extra.contains("range") { "" } else { "range: 200.0, " };
    item(&format!(r#"Shoot(damage: 10.0, kind: "bullet", interval: 0.1, magazine: 9, {range}{extra})"#))
}

fn flight(ballistics: &mut Ballistics, scene: Scene, damage: &mut EventQueue<Damage>) {
    for _ in 0..600 {
        ballistics.step(scene, damage);
    }
    assert!(ballistics.bullets.is_empty());
}

#[test]
fn fast_bullets_never_pass_a_thin_wall() {
    // 1 cm thick, as a solid box, at many distances including step boundaries (1000 m/s = 16.66 m).
    let mut damage = queue();
    for (speed, k) in [1000.0, 700.0, 400.0].into_iter().flat_map(|s| (0..400).map(move |k| (s, k))) {
        let step = speed / 60.0;
        let z = -(step * (1 + k % 5) as f32 + (k as f32 - 200.0) * 1e-5);
        let slab =
            Collider::new(5, Shape::cuboid(Vec3::new(2.0, 2.0, 0.005)).unwrap(), Pose::at(Vec3::new(0.0, 0.0, z)));
        for (world, moving) in
            [(StaticWorld::build(&wall(z, 2.0), &[]), &[][..]), (StaticWorld::default(), std::slice::from_ref(&slab))]
        {
            let scene = Scene { world: &world, moving };
            let mut b = Ballistics::new(k);
            let gun = shooter(&format!("speed: {speed:?}"));
            let aim = Vec3::new(0.001 * (k % 7) as f32, 0.002, -1.0);
            b.fire(scene, &gun, Vec3::ZERO, aim, NOBODY, &mut damage);
            flight(&mut b, scene, &mut damage);
            assert_eq!(damage.drain().count(), 1, "speed {speed} wall at {z}");
        }
    }
}

/// Möller-Trumbore in f64, independent of the physics code.
fn brute(triangles: &[Triangle], origin: DVec3, dir: DVec3, max: f64) -> Option<(f64, usize)> {
    let mut best: Option<(f64, usize)> = None;
    for (i, t) in triangles.iter().enumerate() {
        let [a, b, c] = t.points.map(|p| p.as_dvec3());
        let (e1, e2) = (b - a, c - a);
        let p = dir.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-12 {
            continue;
        }
        let s = origin - a;
        let u = s.dot(p) / det;
        let q = s.cross(e1);
        let v = dir.dot(q) / det;
        let d = e2.dot(q) / det;
        if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && d >= 0.0 && d <= max && best.is_none_or(|h| d < h.0) {
            best = Some((d, i));
        }
    }
    best
}

#[test]
fn a_hundred_thousand_shots_match_brute_force() {
    let mut rng = Rng::new(3);
    let mut point = |scale: f32| (Vec3::new(rng.unit(), rng.unit(), rng.unit()) * 2.0 - 1.0) * scale;
    let triangles: Vec<Triangle> = (0..96)
        .map(|_| {
            let at = point(30.0);
            Triangle::new(at + point(4.0), at + point(4.0), at + point(4.0))
        })
        .collect();
    let world = StaticWorld::build(&triangles, &[]);
    let scene = Scene { world: &world, moving: &[] };
    let (instant, flying) = (shooter("speed: 0.0"), shooter("speed: 900.0"));
    let mut b = Ballistics::new(1);
    let mut damage = queue();
    let mut hits = 0;
    for shot in 0..100_000 {
        let origin = point(5.0);
        // Aim near a triangle so that about half of the shots hit.
        let aim = if shot % 2 == 0 { point(1.0) } else { triangles[shot / 2 % 96].points[0] + point(2.0) - origin };
        let Some(dir) = aim.try_normalize() else { continue };
        let expected = brute(&triangles, origin.as_dvec3(), dir.as_dvec3(), 200.0);
        let gun = if shot % 4 < 2 { &instant } else { &flying };
        b.fire(scene, gun, origin, dir, NOBODY, &mut damage);
        while !b.bullets.is_empty() {
            b.step(scene, &mut damage);
        }
        let got = damage.drain().next();
        match (expected, got) {
            (None, None) => {}
            (Some((d, i)), Some(got)) => {
                hits += 1;
                assert_eq!(got.target, ObjectId::Triangle(i as u32), "shot {shot}");
                let along = f64::from((got.point - origin).dot(dir));
                assert!((along - d).abs() < 2e-3, "shot {shot}: {along} not {d}");
            }
            (e, g) => panic!("shot {shot}: brute force {e:?}, got {g:?}"),
        }
    }
    assert!(hits > 10_000, "{hits}");
}

#[test]
fn penetration_ricochet_gravity_range_and_lifetime() {
    let mut triangles = wall(-5.0, 2.0).to_vec();
    triangles.extend(wall(-6.0, 2.0));
    triangles.extend(wall(-7.0, 2.0));
    let world = StaticWorld::build(&triangles, &[]);
    let scene = Scene { world: &world, moving: &[] };
    let mut damage = queue();
    for (gun, walls) in [("penetration: 0", 1), ("penetration: 1", 2), ("penetration: 9, speed: 100.0", 3)] {
        let mut b = Ballistics::new(1);
        b.fire(scene, &shooter(gun), Vec3::new(0.1, 0.2, 0.0), Vec3::NEG_Z, NOBODY, &mut damage);
        flight(&mut b, scene, &mut damage);
        assert_eq!(damage.drain().count(), walls, "{gun}");
        assert_eq!(b.marks.len(), walls);
    }
    // A floor at a grazing angle bounces, a steep hit does not.
    let [a, b_, c, d] = [(-50.0, -50.0), (-50.0, 50.0), (50.0, 50.0), (50.0, -50.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    let floor = StaticWorld::build(&[Triangle::new(a, b_, c), Triangle::new(a, c, d)], &[]);
    let scene = Scene { world: &floor, moving: &[] };
    let gun = shooter("speed: 100.0, ricochet: 0.3");
    for (aim, bounces) in [(Vec3::new(0.0, -0.1, -1.0), true), (Vec3::new(0.0, -1.0, -1.0), false)] {
        let mut b = Ballistics::new(1);
        b.fire(scene, &gun, Vec3::new(0.0, 1.0, 0.0), aim, NOBODY, &mut damage);
        for _ in 0..12 {
            b.step(scene, &mut damage);
        }
        assert_eq!(damage.drain().count(), 1);
        assert_eq!(b.bullets.len(), usize::from(bounces));
        if bounces {
            assert!(b.bullets.as_slice()[0].velocity.y > 0.0);
        }
    }
    // Gravity drops the bullet; range and lifetime end it.
    let empty = StaticWorld::default();
    let scene = Scene { world: &empty, moving: &[] };
    for (gun, steps) in [("speed: 60.0, range: 30.0", 30), ("speed: 60.0, lifetime: 0.25, gravity: 9.81", 15)] {
        let mut b = Ballistics::new(1);
        b.fire(scene, &shooter(gun), Vec3::ZERO, Vec3::NEG_Z, NOBODY, &mut damage);
        let mut flown = 0i32;
        let mut y = 0.0;
        while !b.bullets.is_empty() {
            y = b.bullets.as_slice()[0].position.y;
            b.step(scene, &mut damage);
            flown += 1;
        }
        assert!((flown - steps).abs() <= 1, "{gun}: {flown}");
        assert_eq!(y < -0.1, gun.contains("gravity"));
    }
}

#[test]
fn the_shooter_is_not_hit_and_pools_overflow_by_recycling() {
    let balls = [ball(1, Vec3::ZERO, 0.4), ball(2, Vec3::new(0.0, 0.0, -10.0), 0.4)];
    let world = StaticWorld::default();
    let scene = Scene { world: &world, moving: &balls };
    let mut damage = queue();
    let mut b = Ballistics::new(1);
    b.fire(scene, &shooter("speed: 0.0"), Vec3::ZERO, Vec3::NEG_Z, ObjectId::Moving(1), &mut damage);
    let got: Vec<_> = damage.drain().collect();
    assert_eq!((got.len(), got[0].target, got[0].source), (1, ObjectId::Moving(2), ObjectId::Moving(1)));
    assert!(b.marks.is_empty(), "no marks on moving things");

    let gun = shooter("speed: 1.0, pellets: 32");
    for _ in 0..10 {
        b.fire(scene, &gun, Vec3::Y * 5.0, Vec3::X, NOBODY, &mut damage);
    }
    assert_eq!((b.bullets.len(), b.bullets.stats().recycled), (SHOTS, 320 - SHOTS as u64));
    for i in 0..SHELLS as u16 + 3 {
        b.eject(Casing { position: Vec3::ZERO, velocity: Vec3::X, item: i });
    }
    assert_eq!((b.casings.len(), b.casings.stats().recycled), (SHELLS, 3));
}

/// A blade of 1 m turning about Y through `from` to `to` radians.
fn swing(melee: &mut Melee, scene: Scene, rate: f32, damage: &mut EventQueue<Damage>) {
    let pose = |angle: f32| melee_pose(angle);
    let (from, to) = (-1.6f32, 1.6f32);
    let mut angle = from;
    let mut first = true;
    melee.step(scene, pose(angle), false, false, NOBODY, damage);
    while angle < to {
        angle += rate / 60.0;
        melee.step(scene, pose(angle), first, true, NOBODY, damage);
        first = false;
    }
}

fn melee_pose(angle: f32) -> (Vec3, Vec3) {
    let socket = Mat4::from_rotation_translation(Quat::from_rotation_y(angle), Vec3::ZERO);
    (socket.transform_point3(Vec3::new(0.0, 0.0, -0.15)), socket.transform_point3(Vec3::new(0.0, 0.0, -1.0)))
}

#[test]
fn a_fast_swing_hits_a_thin_target_exactly_once() {
    let ActionDef::Melee(def) = items().get("sword").unwrap().action else { panic!() };
    let world = StaticWorld::default();
    let mut damage = queue();
    for (rate, k) in [5.0f32, 30.0, 60.0].into_iter().flat_map(|r| (0..60).map(move |k| (r, k))) {
        // A 2 mm ball anywhere in the swept ring sector, also near the tip and between two poses.
        let angle = -1.3 + k as f32 * 0.043;
        let radius = 0.2 + (k % 9) as f32 * 0.099;
        let at = Quat::from_rotation_y(angle) * Vec3::new(0.0, 0.0, -radius);
        let targets = [ball(9, at, 0.002)];
        let scene = Scene { world: &world, moving: &targets };
        let mut melee = Melee::new(def).unwrap();
        swing(&mut melee, scene, rate, &mut damage);
        let got: Vec<_> = damage.drain().collect();
        assert_eq!(got.len(), 1, "rate {rate} at angle {angle} radius {radius}");
        assert!(got[0].direction.dot(Quat::from_rotation_y(angle) * Vec3::NEG_X) > 0.8, "{:?}", got[0]);
        // The next swing hits again.
        swing(&mut melee, scene, rate, &mut damage);
        assert_eq!(damage.drain().count(), 1);
    }
}

#[test]
fn death_happens_once_and_invulnerability_holds() {
    let mut deaths = queue();
    let hit = |amount| Damage {
        source: NOBODY,
        target: ObjectId::Moving(4),
        amount,
        point: Vec3::ZERO,
        direction: Vec3::X,
        impulse: 0.0,
        kind: 0,
    };
    let mut h = Health::new(30.0, 0.05);
    assert_eq!(h.apply(&hit(f32::NAN), &mut deaths), Outcome::Ignored);
    assert_eq!(h.apply(&hit(10.0), &mut deaths), Outcome::Hurt);
    assert_eq!(h.apply(&hit(10.0), &mut deaths), Outcome::Ignored);
    (0..3).for_each(|_| h.tick());
    h.heal(5.0);
    assert_eq!(h.current(), 25.0);
    assert_eq!(h.apply(&hit(100.0), &mut deaths), Outcome::Died);
    (0..3).for_each(|_| h.tick());
    h.heal(50.0);
    assert_eq!(h.apply(&hit(100.0), &mut deaths), Outcome::Ignored);
    assert_eq!((h.current(), deaths.drain().count()), (0.0, 1));
}

/// A rifle and a sword against moving and static targets.
fn play(seed: u64) -> (Vec<u32>, u64) {
    let set = items();
    let (rifle, sword) = (set.get("rifle").unwrap(), set.get("sword").unwrap());
    let ActionDef::Melee(def) = sword.action else { panic!() };
    let world = StaticWorld::build(&wall(-20.0, 10.0), &[]);
    let targets = [ball(1, Vec3::new(0.3, 0.0, -8.0), 0.5), ball(2, Vec3::new(0.0, 0.0, -0.7), 0.1)];
    let scene = Scene { world: &world, moving: &targets };
    let mut b = Ballistics::new(seed);
    let (mut gun, mut blade) = (Weapon::new(rifle, seed), Weapon::new(sword, seed));
    let mut melee = Melee::new(def).unwrap();
    let mut damage = queue::<Damage>();
    let mut trace = Vec::with_capacity(20_000);
    let mut allocs = 0;
    for step in 0..900u32 {
        measure::section_begin();
        let input = WeaponInput { draw: step == 0, use_held: true, use_pressed: step % 40 == 0, ..Default::default() };
        let shot = gun.step(rifle, input);
        if shot.fire {
            b.fire(scene, rifle, Vec3::ZERO, Vec3::NEG_Z, NOBODY, &mut damage);
        }
        if shot.eject {
            b.eject(Casing { position: Vec3::X, velocity: Vec3::Y, item: 1 });
        }
        b.step(scene, &mut damage);
        let marker = match step % 40 {
            10 => Markers::of(&[Marker::HitStart]),
            20 => Markers::of(&[Marker::HitEnd]),
            _ => Markers::NONE,
        };
        let out = blade.step(sword, WeaponInput { markers: marker, ..input });
        let pose = melee_pose((step as f32 * 0.3).sin());
        melee.step(scene, pose, out.swing_started, out.swinging, NOBODY, &mut damage);
        allocs += measure::section_end();
        for d in damage.drain() {
            trace.extend([step, d.point.x.to_bits(), d.point.z.to_bits(), d.direction.y.to_bits()]);
        }
    }
    (trace, allocs)
}

#[test]
fn same_seed_same_result_and_steps_do_not_allocate() {
    let (a, allocs) = play(5);
    assert_eq!(allocs, 0);
    assert!(a.len() > 200);
    assert_eq!(a, play(5).0);
    assert_ne!(a, play(6).0);
}

/// Why `Melee` turns the blade between poses: a shape sweep only moves it.
#[test]
fn a_straight_sweep_misses_targets_that_the_turning_blade_hits() {
    let blade = Shape::capsule(0.04, 0.93).unwrap();
    let middle = |angle: f32| Quat::from_rotation_y(angle) * Vec3::NEG_Z * 0.575;
    let world = StaticWorld::default();
    let mut missed = 0;
    for k in 0..100 {
        // Targets near the tip, inside one 30 rad/s step of 0.5 rad.
        let at = Quat::from_rotation_y(k as f32 * 0.005) * Vec3::new(0.0, 0.0, -1.0);
        let targets = [ball(9, at, 0.002)];
        let scene = Scene { world: &world, moving: &targets };
        let turned = Quat::from_rotation_arc(Vec3::Y, Vec3::NEG_Z);
        let delta = middle(0.5) - middle(0.0);
        let from = Pose::new(middle(0.0), turned);
        missed += u32::from(scene.sweep(&blade, from, delta, delta.length(), crate::physics::Filter::ALL).is_none());
    }
    assert!(missed > 0, "a plain sweep would be enough");
    println!("plain sweep missed {missed} of 100");
}
