//! F7 regressions using only the game-facing API and example data.
use glam::{Quat, Vec3};
use serde_json::{from_value, json, to_value};
use std::sync::OnceLock;
use story_engine::core::names::Names;
use story_engine::{
    core::{
        event::EventQueue,
        measure::{CountingAlloc, section_begin, section_end},
        pool::WhenFull,
    },
    physics::*,
    vehicle::*,
};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn data() -> &'static VehicleSet {
    static SET: OnceLock<VehicleSet> = OnceLock::new();
    SET.get_or_init(|| {
        let names = Names {
            models: &["car", "boat"],
            sounds: &[
                "car_engine",
                "tire_skid",
                "car_door_open",
                "car_door_close",
                "boat_engine",
                "water_spray",
                "boat_board",
                "boat_step",
            ],
            parts: &["driver_seat", "steering_wheel", "speed_needle", "rpm_needle"],
            ..Names::NONE
        };
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/vehicles");
        VehicleSet::load_dir(dir, &names).unwrap()
    })
}
fn car_def() -> &'static VehicleDef {
    data().get("car").unwrap()
}
fn boat_def() -> &'static VehicleDef {
    data().get("boat").unwrap()
}
fn solid(id: u32, p: Vec3, h: Vec3) -> Collider {
    Collider::new(id, Shape::cuboid(h).unwrap(), Pose::at(p))
}
fn floor() -> Collider {
    solid(1, -Vec3::Y, Vec3::new(500., 1., 2000.))
}
fn flat() -> StaticWorld {
    StaticWorld::build(&[], &[floor()])
}
fn gas() -> VehicleInput {
    VehicleInput { throttle: 1., ..Default::default() }
}
fn bodies() -> Bodies {
    Bodies::new(BodiesConfig { bodies: 32, ..Default::default() })
}
fn events() -> EventQueue<Impact> {
    EventQueue::new(64, WhenFull::RecycleOldest)
}
fn car_at(p: Pose) -> (Bodies, Vehicle<Wheeled>) {
    let mut b = bodies();
    let mut c = Vehicle::spawn_car(car_def(), p, &mut b).unwrap();
    c.set_occupied(true);
    (b, c)
}
fn start() -> Pose {
    Pose::at(Vec3::Y * 0.68)
}
fn finite(body: &Body) {
    assert!(
        body.pose().position().is_finite()
            && body.pose().rotation().is_normalized()
            && body.velocity().is_finite()
            && body.spin().is_finite()
    );
}
fn run<M: VehicleModel>(v: &mut Vehicle<M>, b: &mut Bodies, w: &StaticWorld, input: VehicleInput, n: usize) {
    let mut e = events();
    for _ in 0..n {
        v.step(w, None, b, input, None);
        b.step(w, &mut e);
        e.clear();
        finite(b.get(v.body()).unwrap());
    }
}

fn drive(seed: u64, n: usize) -> Vec<u8> {
    let w = StaticWorld::default();
    let (mut b, mut c) = car_at(start());
    let mut road = Road::new(data().road.as_ref().unwrap(), seed, Vec3::ZERO, &mut b).unwrap();
    let mut shift = OriginShifter::new(200.).unwrap();
    let mut e = events();
    c.set_camera_mode(CameraMode::Chase);
    let count = b.iter().count();
    let mut distance = 0.;
    for i in 0..n {
        section_begin();
        let before = b.get(c.body()).unwrap().pose().position();
        let global = shift.true_position(before);
        shift.step(c.body(), &mut b, Some(&mut road), None, None);
        let pose = b.get(c.body()).unwrap().pose();
        let p = pose.position();
        assert!(shift.true_position(p).distance(global) < 0.00001);
        road.step(p, &mut b);
        let nose = pose.rotation() * Vec3::NEG_Z;
        let target = (i as f32 * 0.004 + seed as f32).sin() * 1.5;
        let steer = (nose.x.atan2(-nose.z) + (p.x - target) * 0.08) * 2.2;
        c.step(&w, None, &mut b, VehicleInput { steer, ..gas() }, None);
        b.step(&w, &mut e);
        e.clear();
        let at = b.get(c.body()).unwrap().pose().position();
        let next = -shift.true_position(at).z;
        assert!((next - distance).abs() < 0.6 && at.x.abs() < 4.5 && (0.35..1.).contains(&at.y), "{i} {at}");
        distance = next;
        assert_eq!(b.iter().count(), count);
        assert!(c.camera_view(&b, &w, 0.5).position.is_finite());
        assert_eq!(section_end(), 0, "step {i}");
    }
    assert!(distance > n as f64 * 0.45);
    eprintln!("seed {seed}, {distance:.2} m, {} shifts, {count} bodies", shift.shifts());
    serde_json::to_vec(&(b.save(), c.save(), road.save(), shift.save())).unwrap()
}
#[test]
#[ignore = "36,000 road steps"]
fn five_reproducible_drives() {
    for seed in 0..5 {
        assert!(drive(seed, 3600) == drive(seed, 3600), "seed {seed}");
    }
}
#[test]
#[ignore = "two simulated hours"]
fn two_hours() {
    drive(2026, 2 * 60 * 60 * 60);
}

#[test]
fn straight_line() {
    let w = flat();
    let (mut b, mut c) = car_at(start());
    run(&mut c, &mut b, &w, gas(), 1200);
    let d = c.model.def();
    let speed = -b.get(c.body()).unwrap().velocity().z;
    let thrust = d.engine_force * (1. - (speed / d.max_speed).powi(4));
    eprintln!("top {speed} m/s, net force {}", thrust - d.air_drag * speed * speed);
    assert!(speed <= d.max_speed && (thrust - d.air_drag * speed * speed).abs() < 50.);
    let ideal = 25. * 25. * car_def().mass / (2. * d.brake_force);
    b.set_velocity(c.body(), Vec3::NEG_Z * 25., Vec3::ZERO);
    let z = b.get(c.body()).unwrap().pose().position().z;
    run(&mut c, &mut b, &w, VehicleInput { brake: 1., ..Default::default() }, 300);
    let body = b.get(c.body()).unwrap();
    let distance = z - body.pose().position().z;
    eprintln!("braking {distance} m, nominal {ideal} m");
    assert!(body.velocity().length() < 0.05 && (distance - ideal).abs() < ideal * 0.15);
}
#[test]
fn rear_lock_from_25() {
    let w = flat();
    let (mut b, mut c) = car_at(start());
    run(&mut c, &mut b, &w, VehicleInput::default(), 120);
    b.set_velocity(c.body(), Vec3::NEG_Z * 25., Vec3::ZERO);
    let mut e = events();
    let mut expected = 25.;
    for _ in 0..300 {
        let speed = -b.get(c.body()).unwrap().velocity().z;
        c.step(&w, None, &mut b, VehicleInput { handbrake: true, ..Default::default() }, None);
        let d = c.model.def();
        let load = |i: usize| c.model.wheels()[i].load;
        // Saturated rear tyres slide. Front tyres only coast.
        let rear = (load(2) + load(3)) * d.grip * d.handbrake_grip_factor * d.slide_grip_factor;
        let front = (load(0) + load(1)) * d.rolling_resistance + speed * d.coast_drag * 0.5;
        expected -= (front + rear + d.air_drag * speed * speed) / (60. * car_def().mass);
        b.step(&w, &mut e);
        e.clear();
    }
    let speed = -b.get(c.body()).unwrap().velocity().z;
    eprintln!("handbrake {speed} m/s, predicted {expected}");
    assert!((speed - expected).abs() < 0.1);
}

#[test]
#[ignore = "five minutes on a hill"]
fn park_five_minutes() {
    let r = Quat::from_rotation_x(12_f32.to_radians());
    let hill = Collider::new(2, Shape::cuboid(Vec3::new(100., 1., 100.)).unwrap(), Pose::new(r * -Vec3::Y, r));
    let w = StaticWorld::build(&[], &[hill]);
    let (mut b, mut c) = car_at(Pose::new(r * Vec3::Y * 0.68, r));
    c.set_occupied(false);
    run(&mut c, &mut b, &w, gas(), 300);
    let parked = b.get(c.body()).unwrap().pose().position();
    run(&mut c, &mut b, &w, gas(), 18000);
    let body = b.get(c.body()).unwrap();
    assert!(body.is_asleep() && parked.distance(body.pose().position()) < 0.005);
}
#[test]
fn mirror_lock() {
    let w = flat();
    for speed in -11..=34 {
        let turn = |steer| {
            let (mut b, mut c) = car_at(start());
            b.set_velocity(c.body(), Vec3::NEG_Z * speed as f32, Vec3::ZERO);
            run(&mut c, &mut b, &w, VehicleInput { steer, ..Default::default() }, 45);
            let p = b.get(c.body()).unwrap().pose().position();
            assert!(c.gauges().steer_angle * steer > 0.);
            p * Vec3::new(steer, 1., 1.)
        };
        let (l, r) = (turn(1.), turn(-1.));
        assert!(l.distance(r) < 0.02, "{speed}: {l} {r}");
        if speed > 3 {
            assert!(l.x < 0.);
        }
    }
}
#[test]
fn drop_and_recover() {
    let w = flat();
    for (y, a) in [(5., 0.), (1., 90.), (0.55, 180.)] {
        let (mut b, mut c) = car_at(Pose::new(Vec3::Y * y, Quat::from_rotation_z(f32::to_radians(a))));
        run(&mut c, &mut b, &w, VehicleInput::default(), 480);
        let pose = b.get(c.body()).unwrap().pose();
        assert!((pose.rotation() * Vec3::Y).y > 0.95 && (0.4..0.8).contains(&pose.position().y), "{a} {pose:?}");
    }
}

#[test]
fn wall_pile_and_wedge() {
    for pile in [false, true] {
        let wall = solid(2, Vec3::new(0., 2., -16.), Vec3::new(12., 6., 0.1));
        let side = solid(3, Vec3::new(-1.1, 1., 0.), Vec3::new(0.1, 2., 30.));
        let kerb = solid(4, Vec3::new(1.1, 0.14, 0.), Vec3::new(0.1, 0.14, 30.));
        let w = StaticWorld::build(&[], &[floor(), wall, side, kerb]);
        let (mut b, mut c) = car_at(start());
        if pile {
            for x in [-0.36, 0.36] {
                for y in [0.36, 1.08, 1.8] {
                    let desc = BodyDesc::dynamic(
                        Shape::cuboid(Vec3::splat(0.35)).unwrap(),
                        30.,
                        Pose::at(Vec3::new(x, y, -9.)),
                    )
                    .unwrap();
                    b.spawn(&desc).unwrap();
                }
            }
        }
        b.set_velocity(c.body(), Vec3::NEG_Z * 40., Vec3::ZERO);
        let mut e = events();
        let mut hit = false;
        let mut closest = 0_f32;
        for _ in 0..90 {
            c.step(&w, None, &mut b, VehicleInput { steer: 0.1, ..gas() }, None);
            b.step(&w, &mut e);
            e.clear();
            for (id, body) in b.iter() {
                finite(body);
                let p = body.pose().position();
                assert!(p.z > -16. && p.y > 0., "{p}");
                if id == c.body() {
                    closest = closest.min(p.z);
                }
                if id != c.body() && body.velocity().length() > 5. {
                    hit = true;
                }
            }
        }
        assert!(!pile || hit);
        eprintln!("pile {pile}, closest {closest}, final {:?}", b.get(c.body()).unwrap().pose().position());
        assert!(closest < -13. && b.get(c.body()).unwrap().velocity().z > -5.);
    }
}

fn head_on<M: VehicleModel>(
    spawn: impl Fn(&VehicleDef, Pose, &mut Bodies) -> Result<Vehicle<M>, story_engine::core::error::Errors>,
    def: &VehicleDef,
    w: StaticWorld,
    mut water: Option<Water>,
    height: f32,
) {
    let mut b = bodies();
    let mut e = events();
    let mut a = spawn(def, Pose::at(Vec3::new(0., height, 10.)), &mut b).unwrap();
    let mut other =
        spawn(def, Pose::new(Vec3::new(0., height, -10.), Quat::from_rotation_y(std::f32::consts::PI)), &mut b)
            .unwrap();
    b.set_velocity(a.body(), Vec3::NEG_Z * 20., Vec3::ZERO);
    b.set_velocity(other.body(), Vec3::Z * 20., Vec3::ZERO);
    let mut closest = f32::MAX;
    for _ in 0..90 {
        if let Some(t) = &mut water {
            t.tick();
        }
        for v in [&mut a, &mut other] {
            v.set_occupied(true);
            v.step(&w, water.as_ref(), &mut b, gas(), None);
        }
        b.step(&w, &mut e);
        e.clear();
        for (_, body) in b.iter() {
            finite(body);
        }
        let gap = b.get(a.body()).unwrap().pose().position().z - b.get(other.body()).unwrap().pose().position().z;
        closest = closest.min(gap);
    }
    assert!((3.0..4.7).contains(&closest), "{closest}");
}
#[test]
fn opposing_vehicles() {
    head_on(Vehicle::spawn_car, car_def(), flat(), None, 0.68);
    head_on(Vehicle::spawn_boat, boat_def(), StaticWorld::default(), Some(calm()), 0.1);
}
fn calm() -> Water {
    Water::new(&WaterDef { base_height: 0., waves: vec![] })
}
#[test]
#[ignore = "five minutes of maximum waves"]
fn storm() {
    let mut def = data().water.clone().unwrap();
    def.waves.push(def.waves[0]);
    for wave in &mut def.waves {
        wave.amplitude = 20.;
        wave.wavelength = 1000.;
        wave.speed = 100.;
    }
    let mut water = Water::new(&def);
    let mut b = bodies();
    let mut boat = Vehicle::spawn_boat(boat_def(), Pose::at(Vec3::Y * water.sample(0., 0.).height), &mut b).unwrap();
    let w = StaticWorld::default();
    let mut e = events();
    boat.set_occupied(true);
    section_begin();
    for _ in 0..18000 {
        water.tick();
        boat.step(&w, Some(&water), &mut b, gas(), None);
        b.step(&w, &mut e);
        e.clear();
        let body = b.get(boat.body()).unwrap();
        finite(body);
        assert!(body.pose().position().y.abs() < 200.);
    }
    assert_eq!(section_end(), 0);
}
#[test]
fn jetty_and_shore() {
    for jetty in [false, true] {
        let slope = Quat::from_rotation_x(0.20);
        let shore = Collider::new(
            5,
            Shape::cuboid(Vec3::new(8., 1., 20.)).unwrap(),
            Pose::new(Vec3::NEG_Z * 10. - slope * Vec3::Y, slope),
        );
        let w = StaticWorld::build(
            &[],
            &[if jetty { solid(5, Vec3::new(0., -1., -15.), Vec3::new(8., 4., 5.)) } else { shore }],
        );
        let mut b = bodies();
        let mut boat = Vehicle::spawn_boat(boat_def(), Pose::at(Vec3::Y * 0.1), &mut b).unwrap();
        boat.set_occupied(true);
        let mut water = calm();
        let mut e = events();
        let mut far = 0_f32;
        for i in 0..480 {
            water.tick();
            boat.step(
                &w,
                Some(&water),
                &mut b,
                VehicleInput { throttle: if i < 92 { 1. } else { -1. }, ..Default::default() },
                None,
            );
            b.step(&w, &mut e);
            e.clear();
            let body = b.get(boat.body()).unwrap();
            finite(body);
            let p = body.pose().position();
            far = far.max(-p.z);
            if jetty {
                assert!(p.z > -10.);
            }
        }
        let z = b.get(boat.body()).unwrap().pose().position().z;
        eprintln!("jetty {jetty}, far {far}, final {z}");
        assert!(far > if jetty { 7. } else { 8. } && z > 0.);
    }
}

fn driver(b: &mut Bodies) -> Character {
    Character::new(CharacterConfig::default(), Vec3::X * 1.3, b).unwrap()
}
fn clear(p: &Character, b: &Bodies, w: &StaticWorld) {
    let mut hits = [Overlap::NONE; 8];
    let scene = Scene { world: w, moving: b.colliders() };
    let filter = Filter { layers: Layers::ALL, exclude: Some(Bodies::object(p.body())) };
    let n = scene.overlap(p.shape(), p.pose(), filter, &mut hits);
    assert!(hits[..n].iter().all(|h| h.depth <= 0.03), "{:?}", &hits[..n]);
}
#[test]
fn blocked_doors() {
    for mask in 0..16 {
        let mut walls = vec![floor()];
        for (i, exit) in car_def().seat.exits.iter().enumerate() {
            if mask & (1 << i) == 0 {
                continue;
            }
            walls.push(solid(i as u32 + 2, start().position() + *exit + Vec3::Y * 0.6, Vec3::splat(0.4)));
        }
        let w = StaticWorld::build(&[], &walls);
        let (mut b, mut c) = car_at(start());
        c.set_occupied(false);
        let mut p = Character::new(CharacterConfig::default(), Vec3::new(0., 0., 2.3), &mut b).unwrap();
        assert!(c.try_enter(&mut b, &mut p));
        let at = p.position;
        let out = c.try_exit(&w, &mut b, &mut p);
        assert_eq!(out.is_none(), mask == 15, "{mask}: {out:?}");
        if mask == 15 {
            assert!(c.is_occupied() && p.position == at);
        } else {
            clear(&p, &b, &w);
            assert_eq!(Some(p.position), out);
        }
    }
}
#[test]
fn exits_moving_inverted_and_afloat() {
    for rotation in [Quat::IDENTITY, Quat::from_rotation_z(std::f32::consts::PI)] {
        let (mut b, mut c) = car_at(Pose::new(start().position(), rotation));
        c.set_occupied(false);
        b.set_velocity(c.body(), Vec3::NEG_Z * 25., Vec3::ZERO);
        let mut p = driver(&mut b);
        assert!(c.try_enter(&mut b, &mut p));
        let w = flat();
        c.try_exit(&w, &mut b, &mut p).unwrap();
        clear(&p, &b, &w);
    }
    let mut b = bodies();
    let mut boat = Vehicle::spawn_boat(boat_def(), Pose::at(Vec3::ZERO), &mut b).unwrap();
    let mut p = driver(&mut b);
    assert!(boat.try_enter(&mut b, &mut p));
    let w = StaticWorld::default();
    boat.try_exit(&w, &mut b, &mut p).unwrap();
    clear(&p, &b, &w);
}
#[test]
fn missing_car() {
    let (mut b, mut c) = car_at(start());
    c.set_occupied(false);
    let mut p = driver(&mut b);
    b.despawn(c.body());
    assert!(!c.try_enter(&mut b, &mut p));
}
#[test]
fn lost_driver() {
    let (mut b, mut c) = car_at(start());
    c.set_occupied(false);
    let mut p = driver(&mut b);
    assert!(c.try_enter(&mut b, &mut p));
    b.despawn(c.body());
    let w = flat();
    c.step(&w, None, &mut b, gas(), Some(&mut p));
    assert!(!c.is_occupied() || c.try_exit(&w, &mut b, &mut p).is_some());
    clear(&p, &b, &w);
}
#[test]
fn input_cleaning() {
    let w = flat();
    let sample = |throttle, steer, brake| {
        let (mut b, mut c) = car_at(start());
        c.add_look(f32::NAN, f32::INFINITY);
        run(&mut c, &mut b, &w, VehicleInput { throttle, steer, brake, handbrake: false }, 90);
        serde_json::to_vec(&(c.save(), b.save())).unwrap()
    };
    assert!(sample(f32::NAN, f32::NEG_INFINITY, f32::INFINITY) == sample(0., 0., 0.));
    assert!(sample(f32::MAX, -99., -1.) == sample(1., -1., 0.));
    assert!(sample(-2., 99., 2.) == sample(-1., 1., 1.));
}

#[test]
fn seated_jump_across_shift() {
    let w = StaticWorld::default();
    let setup = || {
        let (mut b, mut c) = car_at(start());
        c.set_occupied(false);
        let mut p = driver(&mut b);
        assert!(c.try_enter(&mut b, &mut p));
        let road = Road::new(data().road.as_ref().unwrap(), 42, Vec3::ZERO, &mut b).unwrap();
        (b, c, p, road, OriginShifter::new(10.).unwrap(), calm())
    };
    let (mut b, mut c, mut p, mut road, mut s, mut water) = setup();
    b.set_velocity(c.body(), Vec3::new(0., 10., -25.), Vec3::ZERO);
    let mut e = events();
    for _ in 0..30 {
        water.tick();
        c.step(&w, None, &mut b, gas(), Some(&mut p));
        b.step(&w, &mut e);
        e.clear();
    }
    assert!(b.get(c.body()).unwrap().pose().position().y > 3.);
    assert_ne!(s.step(c.body(), &mut b, Some(&mut road), Some(&mut water), Some(&mut p)), Vec3::ZERO);
    let bytes = serde_json::to_vec(&(b.save(), c.save(), p.save(), road.save(), s.save(), water.save())).unwrap();
    let (bs, cs, ps, rs, ss, ws) = serde_json::from_slice(&bytes).unwrap();
    let (mut b2, mut c2, mut p2, mut r2, mut s2, mut w2) = setup();
    b2.restore(&bs, &w).unwrap();
    c2.adopt(&cs, &b2).unwrap();
    r2.adopt(&rs, &b2).unwrap();
    w2.restore(&ws).unwrap();
    s2.restore(&ss).unwrap();
    p2.adopt(&ps, p.body(), &b2).unwrap();
    let resume = |mut b: Bodies,
                  mut c: Vehicle<Wheeled>,
                  mut p: Character,
                  mut r: Road,
                  mut s: OriginShifter,
                  mut water: Water| {
        let mut e = events();
        for _ in 0..300 {
            s.step(c.body(), &mut b, Some(&mut r), Some(&mut water), Some(&mut p));
            r.step(b.get(c.body()).unwrap().pose().position(), &mut b);
            water.tick();
            c.step(&w, None, &mut b, gas(), Some(&mut p));
            b.step(&w, &mut e);
            e.clear();
        }
        serde_json::to_vec(&(b.save(), c.save(), p.save(), r.save(), s.save(), water.save())).unwrap()
    };
    assert!(resume(b, c, p, road, s, water) == resume(b2, c2, p2, r2, s2, w2));
}

#[test]
fn truncated_and_stale() {
    let (mut b, mut c) = car_at(start());
    let save = c.save();
    let bytes = serde_json::to_vec(&save).unwrap();
    for end in 0..bytes.len() {
        assert!(serde_json::from_slice::<VehicleSave<WheeledSave>>(&bytes[..end]).is_err());
    }
    let mut bad = to_value(&save).unwrap();
    bad["model"]["gear"] = json!(99);
    assert_eq!(c.adopt(&from_value(bad).unwrap(), &b).unwrap_err().info.code, "E1105");
    b.despawn(c.body());
    Vehicle::spawn_car(car_def(), start(), &mut b).unwrap();
    assert_eq!(c.adopt(&save, &b).unwrap_err().info.code, "E1105");
    assert_eq!(save, c.save());
}
#[test]
fn stale_seat_save() {
    let (mut b, mut c) = car_at(start());
    c.set_occupied(false);
    let mut p = driver(&mut b);
    assert!(c.try_enter(&mut b, &mut p));
    let saved = c.save();
    c.try_exit(&flat(), &mut b, &mut p).unwrap();
    b.despawn(p.body());
    let before = c.save();
    assert_eq!(c.adopt(&saved, &b).unwrap_err().info.code, "E1105");
    assert_eq!(before, c.save());
}
#[test]
fn foreign_save() {
    let (_, mut c) = car_at(start());
    let saved = c.save();
    let mut other = bodies();
    let boat = Vehicle::spawn_boat(boat_def(), start(), &mut other).unwrap();
    assert_eq!(boat.body(), c.body());
    c.set_occupied(false);
    let before = c.save();
    assert_eq!(c.adopt(&saved, &other).unwrap_err().info.code, "E1105");
    assert_eq!(before, c.save());
}
#[test]
fn corrupt_gauges() {
    let (b, mut c) = car_at(start());
    let before = c.save();
    let mut bad = to_value(&before).unwrap();
    bad["shell"]["gauges"][1]["slip"] = json!(2.);
    assert_eq!(c.adopt(&from_value(bad).unwrap(), &b).unwrap_err().info.code, "E1105");
    assert_eq!(before, c.save());
}
fn reject_road(edit: impl FnOnce(&mut serde_json::Value)) {
    let mut b = bodies();
    let mut road = Road::new(data().road.as_ref().unwrap(), 1, Vec3::ZERO, &mut b).unwrap();
    let before = road.save();
    let mut bad = to_value(&before).unwrap();
    edit(&mut bad);
    let result = road.adopt(&from_value(bad).unwrap(), &b);
    if result.is_ok() {
        road.step(Vec3::NEG_Z * 50., &mut b);
    }
    assert_eq!(result.unwrap_err().info.code, "E1105");
    assert_eq!(before, road.save());
}
#[test]
fn missing_slab() {
    reject_road(|v| v["active"][0]["bodies"][0] = json!(null));
}
#[test]
fn exhausted_sequence() {
    reject_road(|v| v["next_sequence"] = json!(u64::MAX));
}
#[test]
fn exhausted_shifts() {
    let mut s = OriginShifter::new(10.).unwrap();
    let before = s.save();
    let mut bad = to_value(before).unwrap();
    bad["shifts"] = json!(u64::MAX);
    let result = s.restore(&from_value(bad).unwrap());
    if result.is_ok() {
        let (mut b, c) = car_at(Pose::at(Vec3::Z * 11.));
        s.step(c.body(), &mut b, None, None, None);
    }
    assert_eq!(result.unwrap_err().info.code, "E1105");
    assert_eq!(s.save(), before);
}

// Check endpoints and their immediate f32 neighbours. Angles allow 0.001° conversion error.
fn bounds(name: &str, lo: f32, hi: f32, mut accepts: impl FnMut(f32) -> bool) {
    for (v, ok) in [(lo, true), (hi, true), (lo.next_down(), false), (hi.next_up(), false), (f32::NAN, false)] {
        assert_eq!(accepts(v), ok, "{name} {v}");
    }
}
#[test]
fn vehicle_limits() {
    macro_rules! common {
        ($($field:ident $(.$sub:ident)* : $lo:expr, $hi:expr;)*) => {
            $(bounds(stringify!($field $(.$sub)*), $lo, $hi, |x| {
                let mut v = boat_def().clone();
                v.$field $(.$sub)* = x;
                v.check().is_ok()
            });)*
        };
    }
    common! {
        mass: 10., 100000.;
        half_extents.x: 0.1, 30.;
        center_of_mass.y: -30., 30.;
        seat.offset.x: -30., 30.;
        seat.eye.z: -30., 30.;
        seat.enter_radius: 0.5, 20.;
        camera.chase_distance: 1., 50.;
        camera.chase_height: -5., 25.;
        camera.chase_pivot.x: -30., 30.;
        camera.probe_radius: 0.05, 1.5;
        camera.chase_follow_rate: 0.5, 60.;
    }
    macro_rules! drive {
        ($base:expr, $kind:ident, $($field:ident: $lo:expr, $hi:expr;)*) => {
            $(bounds(stringify!($field), $lo, $hi, |x| {
                let mut v = $base.clone();
                let DriveDef::$kind(d) = &mut v.drive else { unreachable!() };
                d.$field = x;
                v.check().is_ok()
            });)*
        };
    }
    let least = car_def().mass * 9.81 / 4. / 0.3 * 1.1;
    drive! { car_def(), Wheeled,
        wheel_radius: 0.08, 2.5;
        spring_stiffness: least, 720000.;
        spring_damping: 50., 1e6;
        anti_roll: 0., 2e5;
        engine_force: 50., 1e6;
        reverse_force: 50., 1e6;
        max_speed: 1., 100.;
        max_reverse_speed: 1., 60.;
        brake_force: 50., 1e6;
        handbrake_force: 50., 1e6;
        high_speed_steer_factor: 0.05, 1.;
        steer_speed_ref: 1., 150.;
        steer_rate: 0.5, 30.;
        grip: 0.2, 5.;
        slide_grip_factor: 0.2, 1.;
        handbrake_grip_factor: 0.1, 1.;
        roll_arm: 0., 2.;
        air_drag: 0., 200.;
        rolling_resistance: 0., 0.5;
        coast_drag: 0., 5000.;
        idle_rpm: 100., 5000.;
        redline_rpm: 1050., 25000.;
        steering_wheel_ratio: 0.5, 30.;
        auto_right_delay: 0., 30.;
    }
    drive! { boat_def(), Boat,
        submerge_depth: 0.05, 5.;
        buoyancy_scale: 1.1, 10.;
        water_vertical_damping: 10., 1e6;
        thrust: 50., 5e5;
        reverse_thrust: 50., 5e5;
        max_speed: 1., 80.;
        rudder_rate: 0.5, 30.;
        rudder_force: 0., 5e4;
        drag_forward: 1., 5e4;
        drag_lateral: 1., 1e5;
        angular_damping: 0., 2e5;
        righting_stiffness: 0., 2e5;
        idle_rpm: 100., 5000.;
        redline_rpm: 900., 25000.;
        steering_wheel_ratio: 0.5, 30.;
    }
    bounds("suspension_rest", 0.05, 2., |x| {
        let mut v = car_def().clone();
        let DriveDef::Wheeled(d) = &mut v.drive else { unreachable!() };
        d.spring_stiffness = 100000.;
        d.suspension_rest = x;
        v.check().is_ok()
    });
    bounds("gear", 0.1, 20., |x| {
        let mut v = car_def().clone();
        let DriveDef::Wheeled(d) = &mut v.drive else { unreachable!() };
        d.gears = vec![x];
        v.check().is_ok()
    });
    for field in 0..4 {
        bounds("local offset", -30., 30., |x| {
            let mut v = boat_def().clone();
            let DriveDef::Boat(d) = &mut v.drive else { unreachable!() };
            match field {
                0 => v.seat.exits[0].x = x,
                1 => d.propeller_offset.y = x,
                2 => d.pontoons[0].z = x,
                _ => {
                    v = car_def().clone();
                    let DriveDef::Wheeled(c) = &mut v.drive else { unreachable!() };
                    c.wheel_mounts[0].y = x;
                }
            }
            v.check().is_ok()
        });
    }
    for (field, lo, hi) in [("fov", 25_f32, 120_f32), ("steer", 5., 65.), ("slip", 5., 75.), ("rudder", 5., 65.)] {
        for x in [lo - 0.01, lo, hi, hi + 0.01] {
            let mut v = if field == "rudder" { boat_def() } else { car_def() }.clone();
            let angle = x.to_radians();
            match &mut v.drive {
                DriveDef::Boat(d) => d.max_rudder = angle,
                DriveDef::Wheeled(d) => match field {
                    "steer" => d.max_steer = angle,
                    "slip" => d.max_slip = angle,
                    _ => v.camera.fov_y = angle,
                },
            }
            assert_eq!(v.check().is_ok(), (lo..=hi).contains(&x), "{field} {x}");
        }
    }
}
#[test]
fn array_limits() {
    for n in 0..=9 {
        let mut v = car_def().clone();
        v.seat.exits.resize(n, Vec3::ZERO);
        assert_eq!(v.check().is_ok(), (1..=6).contains(&n));
        let mut v = boat_def().clone();
        let DriveDef::Boat(d) = &mut v.drive else { unreachable!() };
        d.pontoons.resize(n, Vec3::ZERO);
        assert_eq!(v.check().is_ok(), (4..=MAX_PONTOONS).contains(&n));
        let mut v = car_def().clone();
        let DriveDef::Wheeled(d) = &mut v.drive else { unreachable!() };
        d.gears = (1..=n).rev().map(|i| i as f32).collect();
        assert_eq!(v.check().is_ok(), (1..=8).contains(&n));
        let mut v = car_def().clone();
        let DriveDef::Wheeled(d) = &mut v.drive else { unreachable!() };
        d.wheel_mounts.resize(n, Vec3::ZERO);
        assert_eq!(v.check().is_ok(), n == 4);
    }
}

#[test]
fn mixed_tile_origin() {
    let mut def = data().road.clone().unwrap();
    def.active_tiles = 4;
    def.tiles.truncate(2);
    def.tiles[0].length = 100.;
    def.tiles[1].length = 10.;
    for seed in 0..64 {
        let mut b = bodies();
        let road = Road::new(&def, seed, Vec3::ZERO, &mut b).unwrap();
        let end = road.iter_active().last().unwrap().end_z;
        assert!(end <= 0., "seed {seed}, road ends at z={end}");
    }
}

#[test]
fn chase_camera_clearance() {
    let (mut b, mut c) = car_at(start());
    c.set_camera_mode(CameraMode::Chase);
    let w = StaticWorld::build(&[], &[floor(), solid(2, Vec3::new(0., 2., 3.), Vec3::new(8., 5., 0.1))]);
    run(&mut c, &mut b, &w, VehicleInput::default(), 1);
    for i in 0..=60 {
        let view = c.camera_view(&b, &w, i as f32 / 60.);
        assert!(view.rotation.is_normalized() && view.position.z <= 2.9 - car_def().camera.probe_radius);
    }
}

#[test]
fn road_capacity_failure() {
    let mut b = Bodies::new(BodiesConfig { bodies: 3, ..Default::default() });
    assert!(Road::new(data().road.as_ref().unwrap(), 1, Vec3::ZERO, &mut b).is_err());
    assert_eq!(b.iter().count(), 0);
}

#[test]
fn bystander_exit() {
    let (mut b, mut c) = car_at(start());
    c.set_occupied(false);
    let mut p = driver(&mut b);
    assert!(c.try_enter(&mut b, &mut p));
    let at = Vec3::X * 10.;
    let mut stranger = Character::new(CharacterConfig::default(), at, &mut b).unwrap();
    assert_eq!(c.try_exit(&flat(), &mut b, &mut stranger), None);
    assert!(c.is_occupied() && stranger.position == at);
}

#[test]
fn twenty_seconds_on_the_road() {
    assert!(drive(8, 1200) == drive(8, 1200));
}

#[test]
fn water_and_road_limits() {
    let valid = |base: f32, amplitude: f32, wavelength: f32, speed: f32, phase: f32| {
        WaterDef::parse(&format!("(base_height:{base:?},waves:[(amplitude:{amplitude:?},wavelength:{wavelength:?},speed:{speed:?},phase:{phase:?},direction:(1.,0.))])")).is_ok()
    };
    bounds("base_height", -10000., 10000., |x| valid(x, 1., 10., 1., 0.));
    bounds("amplitude", 0., 20., |x| valid(0., x, 10., 1., 0.));
    bounds("wavelength", 0.5, 1000., |x| valid(0., 1., x, 1., 0.));
    bounds("speed", 0., 100., |x| valid(0., 1., 10., x, 0.));
    bounds("phase", -1000., 1000., |x| valid(0., 1., 10., 1., x));
    for (field, lo, hi) in [
        ("length", 2., 500.),
        ("width", 2., 100.),
        ("curb_height", 0., 2.),
        ("curb_width", 0.2, 20.),
        ("wall_height", 0., 20.),
    ] {
        bounds(field, lo, hi, |x| {
            let mut r = data().road.clone().unwrap();
            let t = &mut r.tiles[0];
            match field {
                "length" => t.length = x,
                "width" => t.width = x,
                "curb_height" => t.curb_height = x,
                "curb_width" => t.curb_width = x,
                _ => t.wall_height = x,
            }
            r.check().is_ok()
        });
    }
}
