use std::f32::consts::PI;

use glam::{Quat, Vec3};
use serde::de::DeserializeOwned;
use serde_json::json;

use super::*;
use crate::core::event::EventQueue;
use crate::core::measure::{section_begin, section_end};
use crate::core::names::Names;
use crate::core::pool::WhenFull;
use crate::physics::{
    Bodies, BodiesConfig, BodiesSave, BodyDesc, Character, CharacterConfig, Collider, Impact, Pose, Shape, StaticWorld,
    Triangle,
};

fn flat_world(half_x: f32, half_z: f32) -> StaticWorld {
    let [a, b, c, d] =
        [(-half_x, -half_z), (-half_x, half_z), (half_x, half_z), (half_x, -half_z)].map(|(x, z)| Vec3::new(x, 0.0, z));
    StaticWorld::build(&[Triangle::new(a, b, c), Triangle::new(a, c, d)], &[])
}

fn slope_world(angle_rad: f32) -> StaticWorld {
    let tan = angle_rad.tan();
    let [a, b, c, d] =
        [(-30.0, -80.0), (-30.0, 80.0), (30.0, 80.0), (30.0, -80.0)].map(|(x, z)| Vec3::new(x, -z * tan, z));
    StaticWorld::build(&[Triangle::new(a, b, c), Triangle::new(a, c, d)], &[])
}

/// The waves of the example.
fn water() -> Water {
    Water::new(&WaterDef::parse(include_str!("../../examples/vehicles/water.ron")).unwrap())
}

fn road() -> RoadDef {
    RoadDef::parse(include_str!("../../examples/vehicles/road.ron")).unwrap()
}

fn step_car(
    world: &StaticWorld,
    bodies: &mut Bodies,
    impacts: &mut EventQueue<Impact>,
    car: &mut Vehicle<Wheeled>,
    input: VehicleInput,
) -> Gauges {
    let g = car.step(world, None, bodies, input, None);
    bodies.step(world, impacts);
    impacts.clear();
    g
}

fn bits3(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}

#[test]
fn ron_reports_all_errors_and_closest_typo_in_one_run() {
    let names = Names {
        models: &["sedan", "skiff", "truck"],
        sounds: &["v6_loop", "tire_skid", "door_open"],
        parts: &["driver_seat", "steer_bone", "speed_bone"],
        ..Names::NONE
    };
    let bad_car = r#"(
        model: "sedna",
        mass: -5.0,
        half_extents: (0.9, 0.02, 2.0),
        seat: (enter_radius: 0.1, exits: []),
        sounds: (engine: "v6_lop"),
        parts: (steering_wheel: "ster_bone"),
        drive: Wheeled(
            wheel_mounts: [(0.0, 0.0, 0.0), (1.0, 0.0, 0.0)],
            max_steer_deg: 95.0,
            idle_rpm: 3000.0,
            redline_rpm: 2000.0,
            gears: [],
        ),
    )"#;
    let bad_water = r#"(
        base_height: 0.0,
        waves: [
            (amplitude: -1.0, wavelength: 0.1, speed: 2.0, direction: (0.0, 0.0)),
        ],
    )"#;

    let err =
        VehicleSet::parse_files(&[("car", bad_car), ("water", bad_water)], &names).expect_err("invalid RON must fail");
    assert!(err.len() >= 10, "expected all problems in one run, got {}: {err:?}", err.len());
    let rendered: Vec<String> = err.iter().map(ToString::to_string).collect();
    let joined = rendered.join("\n");
    assert!(joined.contains("E1102"), "missing E1102 unknown name:\n{joined}");
    assert!(joined.contains("did you mean `sedan`?"), "missing closest model hint:\n{joined}");
    assert!(joined.contains("did you mean `v6_loop`?"), "missing closest sound hint:\n{joined}");
    assert!(joined.contains("did you mean `steer_bone`?"), "missing closest socket hint:\n{joined}");
    assert!(joined.contains("E1103"), "missing E1103 value error:\n{joined}");
    assert!(joined.contains("E1104"), "missing E1104 limit error:\n{joined}");

    // Example vehicles folder loads cleanly with `core::data_ron` (implicit Some).
    let ex_names = Names {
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
    let ex_dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/vehicles");
    let set = VehicleSet::load_dir(ex_dir, &ex_names).expect("examples/vehicles must load cleanly");
    assert!(set.get("car").is_some() && set.get("boat").is_some());
    assert!(set.water.is_some() && set.road.is_some());
    // Left-out fields take the same values as the files show.
    for (file, built_in) in [("car", VehicleDef::default_car()), ("boat", VehicleDef::default_boat())] {
        let def = set.get(file).unwrap();
        let known = VehicleDef { model: 0, sounds: def.sounds, parts: def.parts, ..built_in };
        assert_eq!(VehicleDef { model: 0, ..def.clone() }, known);
    }
}

#[test]
fn flat_road_top_speed_braking_distance_and_zero_alloc_readback() {
    let world = flat_world(40.0, 600.0);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let def = VehicleDef::default_car();
    let mut car = Vehicle::spawn_car(&def, Pose::at(Vec3::new(0.0, 0.75, 0.0)), &mut bodies).unwrap();
    car.set_occupied(true);

    for _ in 0..60 {
        step_car(&world, &mut bodies, &mut impacts, &mut car, VehicleInput::default());
    }
    let mut gauges = Gauges::default();
    section_begin();
    for _ in 0..600 {
        gauges =
            step_car(&world, &mut bodies, &mut impacts, &mut car, VehicleInput { throttle: 1.0, ..Default::default() });
        let body_pose = car.body_pose(&bodies, 0.5);
        for i in 0..WHEEL_COUNT {
            let wp = car.model.wheel_pose(body_pose, i, 0.5);
            assert!(wp.position().is_finite());
        }
        assert!(car.steering_wheel_rotation(0.5).is_finite());
        assert!(car.speed_needle_rotation(0.5, 34.0).is_finite());
        assert!(car.rpm_needle_rotation(0.5).is_finite());
        let _g = car.gauges_between(0.5);
    }
    let allocs = section_end();
    assert_eq!(allocs, 0, "vehicle step, wheel poses and gauge reads must allocate 0 bytes");

    let top_speed = gauges.speed_mps;
    assert!(
        (25.0..=34.5).contains(&top_speed),
        "expected realistic top speed 25..=34.5 m/s, got {top_speed:.2} m/s ({:.1} km/h)",
        gauges.speed_kmh()
    );
    assert!(gauges.rpm > 3_500.0 && gauges.gear >= 4);

    let brake_start = bodies.get(car.body()).unwrap().pose().position();
    let mut stopped_at = None;
    for step in 0..300 {
        let g =
            step_car(&world, &mut bodies, &mut impacts, &mut car, VehicleInput { brake: 1.0, ..Default::default() });
        if g.speed_mps.abs() < 0.15 {
            stopped_at = Some((step, bodies.get(car.body()).unwrap().pose().position()));
            break;
        }
    }
    let (_, end_pos) = stopped_at.expect("car must stop under full braking");
    let stop_dist = brake_start.distance(end_pos);
    assert!(
        (15.0..=55.0).contains(&stop_dist),
        "expected realistic braking distance 15..=55 m from {top_speed:.1} m/s, got {stop_dist:.2} m"
    );
}

#[test]
fn speed_sensitive_steering_cornering_and_bounded_arcade_drift() {
    let world = flat_world(250.0, 250.0);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let def = VehicleDef::default_car();
    let mut car = Vehicle::spawn_car(&def, Pose::at(Vec3::new(0.0, 0.75, 0.0)), &mut bodies).unwrap();
    car.set_occupied(true);

    for _ in 0..60 {
        step_car(&world, &mut bodies, &mut impacts, &mut car, VehicleInput { steer: 1.0, ..Default::default() });
    }
    let low_speed_steer = car.gauges().steer_angle;

    for _ in 0..300 {
        step_car(
            &world,
            &mut bodies,
            &mut impacts,
            &mut car,
            VehicleInput { throttle: 1.0, steer: 0.0, ..Default::default() },
        );
    }
    let mut max_high_steer = 0.0f32;
    let mut peak_lateral_speed = 0.0f32;
    let mut peak_slip_angle = 0.0f32;
    for step in 0..180 {
        let g = step_car(
            &world,
            &mut bodies,
            &mut impacts,
            &mut car,
            VehicleInput { throttle: 0.9, steer: 1.0, handbrake: step < 25, ..Default::default() },
        );
        if g.speed_mps > 20.0 {
            max_high_steer = max_high_steer.max(g.steer_angle.abs());
        }
        let b = bodies.get(car.body()).unwrap();
        let right = b.pose().rotation() * Vec3::X;
        let fwd = b.pose().rotation() * Vec3::NEG_Z;
        let v_lat = b.velocity().dot(right).abs();
        let v_fwd = b.velocity().dot(fwd).abs();
        peak_lateral_speed = peak_lateral_speed.max(v_lat);
        if v_fwd > 4.0 {
            peak_slip_angle = peak_slip_angle.max(v_lat.atan2(v_fwd));
        }
    }

    assert!(
        max_high_steer < low_speed_steer * 0.65,
        "high-speed steer ({max_high_steer:.3} rad) must decrease below low-speed steer ({low_speed_steer:.3} rad)"
    );
    assert!(
        peak_lateral_speed > 1.2,
        "arcade cornering with handbrake entry should allow real lateral slide, got {peak_lateral_speed:.2} m/s"
    );
    assert!(
        peak_slip_angle < 65.0_f32.to_radians(),
        "arcade lateral slip must remain bounded without uncontrolled spin-out, got {:.1} deg",
        peak_slip_angle.to_degrees()
    );
    let final_pos = bodies.get(car.body()).unwrap().pose().position();
    assert!(final_pos.x < -8.0, "left cornering should turn trajectory toward -X, got {final_pos}");
}

#[test]
fn ramp_jump_and_curb_climb() {
    let [a, b, c, d] =
        [(-25.0, -150.0), (-25.0, 30.0), (25.0, 30.0), (25.0, -150.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    let r0 = Vec3::new(-4.0, 0.15, -25.0);
    let r1 = Vec3::new(4.0, 0.15, -25.0);
    let r2 = Vec3::new(4.0, 2.20, -37.0);
    let r3 = Vec3::new(-4.0, 2.20, -37.0);
    let tris = [Triangle::new(a, b, c), Triangle::new(a, c, d), Triangle::new(r0, r1, r2), Triangle::new(r0, r2, r3)];
    let curb =
        Collider::new(1, Shape::cuboid(Vec3::new(6.0, 0.075, 6.5)).unwrap(), Pose::at(Vec3::new(0.0, 0.075, -18.5)));
    let world = StaticWorld::build(&tris, &[curb]);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let mut car =
        Vehicle::spawn_car(&VehicleDef::default_car(), Pose::at(Vec3::new(0.0, 0.75, 5.0)), &mut bodies).unwrap();
    car.set_occupied(true);

    let mut climbed_curb = false;
    let mut peak_air_y = 0.0f32;
    let mut airborne_steps = 0usize;
    let mut landed_after_jump = false;

    for _ in 0..480 {
        step_car(&world, &mut bodies, &mut impacts, &mut car, VehicleInput { throttle: 1.0, ..Default::default() });
        let b = bodies.get(car.body()).unwrap();
        let pos = b.pose().position();
        assert!(pos.is_finite() && b.velocity().is_finite());
        let all_air = car.model.wheels().iter().all(|w| !w.grounded);
        let grounded = car.model.wheels().iter().filter(|w| w.grounded).count();
        if (-22.0..-14.0).contains(&pos.z) && grounded >= 3 && pos.y > 0.65 {
            climbed_curb = true;
        }
        if pos.z < -37.0 && all_air {
            airborne_steps += 1;
            peak_air_y = peak_air_y.max(pos.y);
        }
        if airborne_steps > 10 && pos.z < -42.0 && grounded >= 3 {
            landed_after_jump = true;
        }
    }

    assert!(climbed_curb, "car must climb cleanly onto the 15 cm kerb");
    assert!(airborne_steps >= 10 && peak_air_y > 2.3, "car must launch off the ramp (peak y = {peak_air_y:.2} m)");
    assert!(landed_after_jump, "car must land back on its wheels after the ramp jump");
    let up = bodies.get(car.body()).unwrap().pose().rotation() * Vec3::Y;
    assert!(up.y > 0.85, "car must remain upright after landing, up = {up}");
}

#[test]
fn rollover_self_rights_and_allows_safe_exit_while_flipped() {
    let world = flat_world(30.0, 30.0);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let flipped_pose = Pose::new(Vec3::new(0.0, 1.1, 0.0), Quat::from_rotation_z(3.05));
    let mut car = Vehicle::spawn_car(&VehicleDef::default_car(), flipped_pose, &mut bodies).unwrap();
    let mut player = Character::new(CharacterConfig::default(), Vec3::new(0.0, 0.5, 0.0), &mut bodies).unwrap();
    assert!(car.try_enter(&mut bodies, &mut player));

    for _ in 0..25 {
        car.step(&world, None, &mut bodies, VehicleInput::default(), Some(&mut player));
        bodies.step(&world, &mut impacts);
        impacts.clear();
    }
    let exit_pos = car.try_exit(&world, &mut bodies, &mut player).expect("must find horizontal exit even upside-down");
    assert!(exit_pos.y >= -0.01 && exit_pos.is_finite(), "flipped exit must not place player underground: {exit_pos}");
    assert!(car.try_enter(&mut bodies, &mut player));

    for _ in 0..240 {
        car.step(&world, None, &mut bodies, VehicleInput::default(), Some(&mut player));
        bodies.step(&world, &mut impacts);
        impacts.clear();
    }
    let b = bodies.get(car.body()).unwrap();
    let up = b.pose().rotation() * Vec3::Y;
    let grounded = car.model.wheels().iter().filter(|w| w.grounded).count();
    assert!(up.y > 0.92 && grounded == 4, "car must self-right back onto 4 wheels, up={up}, grounded={grounded}");
}

#[test]
fn stopped_car_sleeps_and_handbrake_holds_on_slope() {
    let flat = flat_world(30.0, 30.0);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let mut car =
        Vehicle::spawn_car(&VehicleDef::default_car(), Pose::at(Vec3::new(0.0, 0.68, 0.0)), &mut bodies).unwrap();
    car.set_occupied(true);

    for _ in 0..180 {
        step_car(&flat, &mut bodies, &mut impacts, &mut car, VehicleInput::default());
    }
    assert!(bodies.get(car.body()).unwrap().is_asleep(), "stopped car on flat road must fall asleep");
    assert_eq!(bodies.stats().awake, 0);

    step_car(&flat, &mut bodies, &mut impacts, &mut car, VehicleInput { throttle: 0.8, ..Default::default() });
    assert!(!bodies.get(car.body()).unwrap().is_asleep());

    let angle = 16.0_f32.to_radians();
    let hill = slope_world(angle);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let spawn_rot = Quat::from_rotation_x(angle);
    let mut hill_car =
        Vehicle::spawn_car(&VehicleDef::default_car(), Pose::new(Vec3::new(0.0, 0.72, 0.0), spawn_rot), &mut bodies)
            .unwrap();
    hill_car.set_occupied(true);

    for _ in 0..90 {
        step_car(
            &hill,
            &mut bodies,
            &mut impacts,
            &mut hill_car,
            VehicleInput { handbrake: true, ..Default::default() },
        );
    }
    let settled_pos = bodies.get(hill_car.body()).unwrap().pose().position();
    for _ in 0..240 {
        step_car(
            &hill,
            &mut bodies,
            &mut impacts,
            &mut hill_car,
            VehicleInput { handbrake: true, ..Default::default() },
        );
    }
    let held_pos = bodies.get(hill_car.body()).unwrap().pose().position();
    let slide = Vec3::new(held_pos.x - settled_pos.x, 0.0, held_pos.z - settled_pos.z).length();
    assert!(slide < 0.005, "car with handbrake on 16-deg slope slid {slide:.4} m");
    assert!(bodies.get(hill_car.body()).unwrap().is_asleep(), "car held by handbrake on slope must fall asleep");

    for _ in 0..120 {
        step_car(
            &hill,
            &mut bodies,
            &mut impacts,
            &mut hill_car,
            VehicleInput { handbrake: false, ..Default::default() },
        );
    }
    let rolled_pos = bodies.get(hill_car.body()).unwrap().pose().position();
    assert!(rolled_pos.z - held_pos.z > 0.5, "releasing handbrake on hill must let car roll downhill");
}

#[test]
fn shared_shell_boarding_exit_fallback_and_wall_safe_cameras_for_car_and_boat() {
    // The floor ends before the boat, which floats beside it.
    let [a, b, c, d] = [(-30.0, -30.0), (-30.0, 30.0), (6.0, 30.0), (6.0, -30.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    let left_wall =
        Collider::new(1, Shape::cuboid(Vec3::new(0.25, 1.5, 4.0)).unwrap(), Pose::at(Vec3::new(-1.20, 1.5, 0.0)));
    let back_wall =
        Collider::new(2, Shape::cuboid(Vec3::new(4.0, 2.5, 0.25)).unwrap(), Pose::at(Vec3::new(0.0, 2.0, 2.8)));
    let world = StaticWorld::build(&[Triangle::new(a, b, c), Triangle::new(a, c, d)], &[left_wall, back_wall]);

    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let mut car =
        Vehicle::spawn_car(&VehicleDef::default_car(), Pose::at(Vec3::new(0.0, 0.68, 0.0)), &mut bodies).unwrap();
    let mut boat =
        Vehicle::spawn_boat(&VehicleDef::default_boat(), Pose::at(Vec3::new(10.0, 0.1, 0.0)), &mut bodies).unwrap();
    let mut water = water();
    let mut player = Character::new(CharacterConfig::default(), Vec3::new(1.3, 0.0, 0.0), &mut bodies).unwrap();

    assert!(car.try_enter(&mut bodies, &mut player));
    assert!(car.is_occupied());
    car.set_camera_mode(CameraMode::Chase);
    for _ in 0..10 {
        car.step(&world, None, &mut bodies, VehicleInput::default(), Some(&mut player));
        bodies.step(&world, &mut impacts);
        impacts.clear();
    }
    let chase = car.camera_view(&bodies, &world, 0.5);
    assert!(
        chase.position.z < 2.55,
        "chase camera must not clip into back wall (wall face z=2.55, camera z={:.3})",
        chase.position.z
    );
    car.set_camera_mode(CameraMode::Cockpit);
    car.add_look(0.4, -0.2);
    let cockpit = car.camera_view(&bodies, &world, 0.5);
    assert!(cockpit.position.distance(bodies.get(car.body()).unwrap().pose().position()) < 1.5);

    let exited = car.try_exit(&world, &mut bodies, &mut player).expect("right door is clear");
    assert!(exited.x > 1.0, "left side was blocked by wall, exit must choose right side (+X), got {exited}");

    player.position = Vec3::new(11.3, 0.0, 0.2);
    bodies.teleport(player.body(), Pose::at(player.position));
    assert!(boat.try_enter(&mut bodies, &mut player));
    boat.set_camera_mode(CameraMode::Chase);
    for _ in 0..20 {
        water.tick();
        boat.step(
            &world,
            Some(&water),
            &mut bodies,
            VehicleInput { throttle: 0.7, steer: 0.4, ..Default::default() },
            Some(&mut player),
        );
        bodies.step(&world, &mut impacts);
        impacts.clear();
    }
    assert!(boat.gauges().speed_mps > 0.2);
    assert!(boat.model.outboard_rotation(0.5).is_finite() && boat.model.propeller_rotation(0.5).is_finite());
    assert!(boat.try_exit(&world, &mut bodies, &mut player).is_some());
}

#[test]
fn rotating_road_story_queue_and_zero_jump_origin_shift() {
    let world = StaticWorld::default();
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let threshold = 45.0;
    let road_def = RoadDef { active_tiles: 8, ..road() };
    let mut road = Road::new(&road_def, 42, Vec3::ZERO, &mut bodies).unwrap();
    let mut shifter = OriginShifter::new(threshold).unwrap();
    let mut car =
        Vehicle::spawn_car(&VehicleDef::default_car(), Pose::at(Vec3::new(0.0, 0.68, 0.0)), &mut bodies).unwrap();
    let mut player = Character::new(CharacterConfig::default(), Vec3::new(1.2, 0.0, 0.0), &mut bodies).unwrap();
    assert!(car.try_enter(&mut bodies, &mut player));
    car.set_camera_mode(CameraMode::Chase);

    assert_eq!(
        road.queue_story_tile("checkpiont").unwrap_err().info.code,
        "E1102",
        "typo in story tile name must report E1102"
    );
    road.queue_story_tile("checkpoint").unwrap();

    let mut saw_checkpoint = false;
    let mut saw_shift = false;
    let mut prev_cam_to_car = None::<Vec3>;

    section_begin();
    for _ in 0..360 {
        let delta = shifter.step(car.body(), &mut bodies, Some(&mut road), None, Some(&mut player));
        if delta != Vec3::ZERO {
            saw_shift = true;
        }
        let car_pos = bodies.get(car.body()).unwrap().pose().position();
        let recycled = road.step(car_pos, &mut bodies);
        if recycled > 0 && road.iter_active().any(|t| road.tile_name(t.kind) == Some("checkpoint")) {
            saw_checkpoint = true;
        }
        car.step(&world, None, &mut bodies, VehicleInput { throttle: 0.9, ..Default::default() }, Some(&mut player));
        bodies.step(&world, &mut impacts);
        impacts.clear();

        for alpha in [0.0f32, 0.35, 0.7, 1.0] {
            let cam = car.camera_view(&bodies, &world, alpha);
            let car_interp = car.body_pose(&bodies, alpha).position();
            let rel = car_interp - cam.position;
            assert!(rel.is_finite());
            if alpha == 0.35
                && let Some(prev) = prev_cam_to_car
            {
                let jump = (rel - prev).length();
                assert!(jump < 0.35, "visual jump across step/origin-shift: {jump:.4} m (delta={delta})");
            }
        }
        let cam35 = car.camera_view(&bodies, &world, 0.35);
        let car35 = car.body_pose(&bodies, 0.35).position();
        prev_cam_to_car = Some(car35 - cam35.position);

        assert_eq!(road.iter_active().count(), road_def.active_tiles);
        assert!(
            bodies.get(car.body()).unwrap().pose().position().length() <= threshold + 5.0,
            "car must stay near origin"
        );
    }
    let allocs = section_end();
    assert_eq!(allocs, 0, "road recycling and origin shifting must allocate 0 bytes");
    assert!(saw_checkpoint, "story-queued checkpoint tile must appear");
    assert!(saw_shift && shifter.shifts() >= 2, "origin shifter must trigger multiple times");
    assert!(shifter.true_position(bodies.get(car.body()).unwrap().pose().position()).z < -100.0);
}

#[test]
fn water_and_boat_determinism_and_save_restore() {
    fn run_boat(seed_throttle: f32) -> (Vec3, Quat, Gauges, VehicleSave<BoatSave>, BodiesSave) {
        let world = StaticWorld::default();
        let mut bodies = Bodies::new(BodiesConfig::default());
        let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
        let mut water = water();
        let mut boat =
            Vehicle::spawn_boat(&VehicleDef::default_boat(), Pose::at(Vec3::new(0.0, 0.25, 0.0)), &mut bodies).unwrap();
        boat.set_occupied(true);
        let mut g = Gauges::default();
        for step in 0..600 {
            let steer = ((step as f32) * 0.02).sin() * 0.7;
            water.tick();
            g = boat.step(
                &world,
                Some(&water),
                &mut bodies,
                VehicleInput { throttle: seed_throttle, steer, ..Default::default() },
                None,
            );
            bodies.step(&world, &mut impacts);
            impacts.clear();
            let up = bodies.get(boat.body()).unwrap().pose().rotation() * Vec3::Y;
            assert!(up.y > 0.70, "boat heeled too far at step {step}: up={up}");
        }
        let b = bodies.get(boat.body()).unwrap();
        (b.pose().position(), b.pose().rotation(), g, boat.save(), bodies.save())
    }

    let (p1, r1, g1, saved, saved_bodies) = run_boat(0.85);
    let (p2, r2, g2, ..) = run_boat(0.85);
    assert_eq!(bits3(p1), bits3(p2), "boat simulation must be bit-identical across runs");
    assert_eq!(r1.to_array().map(f32::to_bits), r2.to_array().map(f32::to_bits));
    assert_eq!(g1, g2);

    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut restored =
        Vehicle::spawn_boat(&VehicleDef::default_boat(), Pose::at(Vec3::new(50.0, 5.0, 50.0)), &mut bodies).unwrap();
    bodies.restore(&saved_bodies, &StaticWorld::default()).unwrap();
    restored.adopt(&saved, &bodies).unwrap();
    assert_eq!(bodies.get(restored.body()).unwrap().pose().position(), p1);
    assert_eq!(restored.save(), saved);

    // JSON has no NaN; an infinite angle and one out of range stand for damaged files.
    let text = serde_json::to_string(&saved).unwrap();
    for (from, to) in [("\"look_yaw\":0.0", "\"look_yaw\":9.0"), ("\"rudder\":", "\"rudder\":1e30,\"was\":")] {
        assert!(text.contains(from), "{text}");
        let bad = serde_json::from_str(&text.replacen(from, to, 1)).unwrap();
        assert_eq!(restored.adopt(&bad, &bodies).unwrap_err().info.code, "E1105");
        assert_eq!(restored.save(), saved, "a refused save must change nothing");
    }
}

#[test]
fn twenty_checkpoints_match_continuous_driving_and_boating_bit_identically() {
    let world = StaticWorld::default();
    let road_def = RoadDef { active_tiles: 8, ..road() };
    let car_def = VehicleDef::default_car();
    let boat_def = VehicleDef::default_boat();

    let build = || {
        let mut bodies = Bodies::new(BodiesConfig::default());
        let road = Road::new(&road_def, 2026, Vec3::ZERO, &mut bodies).unwrap();
        let shifter = OriginShifter::new(55.0).unwrap();
        let mut car = Vehicle::spawn_car(&car_def, Pose::at(Vec3::new(0.0, 0.68, 0.0)), &mut bodies).unwrap();
        let mut boat = Vehicle::spawn_boat(&boat_def, Pose::at(Vec3::new(30.0, 0.25, 0.0)), &mut bodies).unwrap();
        let mut player = Character::new(CharacterConfig::default(), Vec3::new(1.2, 0.0, 0.0), &mut bodies).unwrap();
        assert!(car.try_enter(&mut bodies, &mut player));
        boat.set_occupied(true);
        (bodies, road, shifter, car, boat, player, 0u64, water())
    };

    type Sim = (Bodies, Road, OriginShifter, Vehicle<Wheeled>, Vehicle<Boat>, Character, u64, Water);
    let advance = |s: &mut Sim| {
        let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
        let i = s.6;
        if i == 75 || i == 210 {
            s.1.queue_story_tile("bridge").unwrap();
        }
        s.2.step(s.3.body(), &mut s.0, Some(&mut s.1), Some(&mut s.7), Some(&mut s.5));
        s.7.tick();
        let car_pos = s.0.get(s.3.body()).unwrap().pose().position();
        s.1.step(car_pos, &mut s.0);
        let steer = ((i as f32) * 0.04).sin() * 0.22;
        let throttle = if i % 110 > 90 { 0.0 } else { 0.85 };
        let brake = if i % 110 > 95 { 0.6 } else { 0.0 };
        s.3.step(&world, None, &mut s.0, VehicleInput { throttle, steer, brake, handbrake: false }, Some(&mut s.5));
        s.4.step(
            &world,
            Some(&s.7),
            &mut s.0,
            VehicleInput { throttle: 0.75, steer: -steer, ..Default::default() },
            None,
        );
        s.0.step(&world, &mut impacts);
        s.6 += 1;
    };

    let capture = |s: &Sim| {
        serde_json::to_vec(&(s.0.save(), s.1.save(), s.2.save(), s.3.save(), s.4.save(), s.5.save(), s.6, s.7.save()))
            .unwrap()
    };

    let mut sim = build();
    let mut seed = 91u32;
    for _ in 0..20 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        for _ in 0..(1 + seed % 24) {
            advance(&mut sim);
        }
        let checkpoint_bytes = capture(&sim);
        for _ in 0..8 {
            advance(&mut sim);
        }
        let expected = capture(&sim);

        // Resume into a brand-new simulation from JSON bytes using `Bodies::restore` + `adopt`.
        let (bs, rs, os, cs, boats, ps, step_no, waters) = serde_json::from_slice(&checkpoint_bytes).unwrap();
        let mut resumed = build();
        resumed.0.restore(&bs, &world).unwrap();
        resumed.1.adopt(&rs, &resumed.0).unwrap();
        resumed.2.restore(&os).unwrap();
        resumed.3.adopt(&cs, &resumed.0).unwrap();
        resumed.4.adopt(&boats, &resumed.0).unwrap();
        resumed.5.adopt(&ps, resumed.5.body(), &resumed.0).unwrap();
        resumed.6 = step_no;
        resumed.7.restore(&waters).unwrap();

        for _ in 0..8 {
            advance(&mut resumed);
        }
        let got = capture(&resumed);
        assert_eq!(got, expected, "checkpoint continuation differed at step {step_no}");
        sim = resumed;
    }
}

/// A car, its bodies and an empty event queue on `world`.
fn on(pose: Pose) -> (Bodies, EventQueue<Impact>, Vehicle<Wheeled>) {
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut car = Vehicle::spawn_car(&VehicleDef::default_car(), pose, &mut bodies).unwrap();
    car.set_occupied(true);
    (bodies, EventQueue::new(64, WhenFull::RecycleOldest), car)
}

const FULL: VehicleInput = VehicleInput { throttle: 1.0, steer: 0.0, brake: 0.0, handbrake: false };

#[test]
fn a_thin_wall_stops_the_car_at_top_speed() {
    let floor = [(-20.0, 20.0), (20.0, 20.0), (20.0, -400.0), (-20.0, -400.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    let wall = [(-20.0, 0.0), (20.0, 0.0), (20.0, 4.0), (-20.0, 4.0)].map(|(x, y)| Vec3::new(x, y, -300.0));
    let quads = [floor, wall].map(|[a, b, c, d]| [Triangle::new(a, b, c), Triangle::new(a, c, d)]);
    let world = StaticWorld::build(quads.as_flattened(), &[]);
    let (mut bodies, mut impacts, mut car) = on(Pose::at(Vec3::new(0.0, 0.68, 0.0)));
    let (mut top, mut ahead) = (0.0f32, 0.0f32);
    for _ in 0..1500 {
        top = top.max(step_car(&world, &mut bodies, &mut impacts, &mut car, FULL).speed_mps);
        let pose = bodies.get(car.body()).unwrap().pose();
        ahead = ahead.min(pose.position().z);
        assert!((pose.rotation() * Vec3::Y).y > 0.5, "overturned at {}", pose.position());
    }
    assert!(top > 30.0, "{top} m/s");
    // The nose is 2.05 m before the middle.
    assert!(ahead > -298.6 && ahead < -297.0, "the middle came to {ahead} m, the wall is at -300 m");
}

#[test]
fn loose_things_give_way_and_do_not_sink() {
    let world = flat_world(400.0, 400.0);
    let (mut bodies, mut impacts, mut car) = on(Pose::at(Vec3::new(0.0, 0.68, 0.0)));
    // 5 kg each. The outer ones come under the wheels.
    let crates: Vec<_> = (0..12)
        .map(|i| {
            let shape = Shape::cuboid(Vec3::new(0.25, 0.1, 0.25)).unwrap();
            let at = Vec3::new((i % 3) as f32 * 0.8 - 0.8, 0.1, -100.0 - (i / 3) as f32 * 3.0);
            bodies.spawn(&BodyDesc::dynamic(shape, 100.0, Pose::at(at)).unwrap()).unwrap()
        })
        .collect();
    for _ in 0..720 {
        step_car(&world, &mut bodies, &mut impacts, &mut car, FULL);
        assert!((bodies.get(car.body()).unwrap().pose().rotation() * Vec3::Y).y > 0.7);
        for &c in &crates {
            let body = bodies.get(c).unwrap();
            assert!(body.pose().position().y > 0.0 && body.velocity().length() < 80.0, "{body:?}");
        }
    }
    assert!(bodies.get(car.body()).unwrap().pose().position().z < -150.0);
}

#[test]
fn a_parked_car_stays_on_any_slope_it_can_hold() {
    for (degrees, heading, steer) in [(8.0f32, 0.0f32, 0.0), (14.0, 0.8, 1.0), (20.0, 1.57, -1.0), (20.0, 3.1, 1.0)] {
        let slope = degrees.to_radians();
        let world = slope_world(slope);
        let turn = Quat::from_rotation_x(slope) * Quat::from_rotation_y(heading);
        let (mut bodies, mut impacts, mut car) = on(Pose::new(Vec3::new(0.0, 0.72, 0.0), turn));
        // Asleep and awake: a car next to moving things may not get to sleep.
        let mut hold = |steps: usize, awake: bool| {
            for _ in 0..steps {
                let input = VehicleInput { steer, brake: 1.0, handbrake: true, ..Default::default() };
                if awake {
                    bodies.set_awake(car.body());
                }
                step_car(&world, &mut bodies, &mut impacts, &mut car, input);
            }
            let body = bodies.get(car.body()).unwrap();
            (body.pose().position(), body.is_asleep())
        };
        let (start, _) = hold(120, true);
        let (after, _) = hold(3600, true);
        let creep = after.distance(start);
        assert!(creep < 0.02, "{degrees} degrees, heading {heading}: crept {creep} m in a minute");
        let (rest, asleep) = hold(3600, false);
        assert!(asleep && rest.distance(after) < 0.005, "{degrees} degrees: asleep {asleep}, at {rest}");
    }
}

#[test]
fn steering_hard_at_every_speed_stays_on_the_wheels() {
    let world = flat_world(4000.0, 4000.0);
    for handbrake in [false, true] {
        let (mut bodies, mut impacts, mut car) = on(Pose::at(Vec3::new(0.0, 0.68, 0.0)));
        for step in 0..3600 {
            let steer = if step / 45 % 2 == 0 { 1.0 } else { -1.0 };
            let input = VehicleInput { steer, handbrake: handbrake && step % 300 > 270, ..FULL };
            step_car(&world, &mut bodies, &mut impacts, &mut car, input);
            let body = bodies.get(car.body()).unwrap();
            let up = (body.pose().rotation() * Vec3::Y).y;
            assert!(up > 0.9 && body.spin().length() < 4.0, "step {step}: up {up}, spin {}", body.spin());
        }
    }
}

#[test]
fn a_capsized_boat_comes_up_again() {
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let mut water = water();
    let pose = Pose::new(Vec3::Y * 0.2, Quat::from_rotation_z(3.0));
    let mut boat = Vehicle::spawn_boat(&VehicleDef::default_boat(), pose, &mut bodies).unwrap();
    for _ in 0..900 {
        water.tick();
        boat.step(&StaticWorld::default(), Some(&water), &mut bodies, VehicleInput::default(), None);
        bodies.step(&StaticWorld::default(), &mut impacts);
    }
    let pose = bodies.get(boat.body()).unwrap().pose();
    let surface = water.sample(pose.position().x, pose.position().z).height;
    assert!((pose.rotation() * Vec3::Y).y > 0.8, "{pose:?}");
    assert!((pose.position().y - surface).abs() < 0.4, "{pose:?}, water at {surface}");
}

#[test]
fn the_shader_gets_the_waves_of_the_physics() {
    let mut water = water();
    for _ in 0..1234 {
        water.tick();
    }
    // Evaluates the two kinds of lines `glsl` writes, so a wrong sign or a missing phase shows.
    let code = water.glsl();
    let numbers = |line: &str| -> Vec<f64> {
        line.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-')).filter_map(|n| n.parse().ok()).collect()
    };
    let lines: Vec<Vec<f64>> = code.lines().map(numbers).collect();
    let (x, z) = (13.0f32, -7.5f32);
    let mut height = 0.0;
    for wave in lines[3..lines.len() - 2].chunks(2) {
        let [kx, kz, omega, phase] = wave[0][..] else { panic!("{code}") };
        height += wave[1][0] * (kx * f64::from(x) + kz * f64::from(z) - omega * water.time() + phase).sin();
    }
    let sample = water.sample(x, z);
    assert!((height as f32 - sample.height).abs() < 1e-3, "{height} and {}\n{code}", sample.height);
    // Normal and rise are the slopes of the height.
    let near = |dx: f32, dz: f32| (water.sample(x + dx, z + dz).height - water.sample(x - dx, z - dz).height) / 0.02;
    let slope = Vec3::new(-near(0.01, 0.0), 1.0, -near(0.0, 0.01)).normalize();
    assert!(slope.distance(sample.normal) < 1e-3, "{slope} and {}", sample.normal);
    let before = sample.height;
    water.tick();
    assert!(((water.sample(x, z).height - before) * 60.0 - sample.rise).abs() < 0.05);
    // An origin shift leaves every wave where it is in the world.
    let there = water.sample(x, z);
    water.shift(Vec3::new(-150.0, 0.0, 40.0));
    assert!((water.sample(x - 150.0, z + 40.0).height - there.height).abs() < 1e-4);

    let dir = std::env::temp_dir().join(format!("story-engine-water-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("lake.glsl");
    let main = "void material(in MaterialIn m, inout MaterialOut o) { o.normal = water(m.world_pos.xz, m.time).xyz; }";
    std::fs::write(&file, code + main).unwrap();
    let compiled = crate::render::CustomShader::compile(&file);
    std::fs::remove_dir_all(&dir).unwrap();
    compiled.unwrap();
}

#[test]
fn seams_kerbs_and_barriers_do_not_throw_the_car() {
    drive_along_kerbs(1, 1200);
}

#[test]
#[ignore = "slow in dev: 16 one-minute drives"]
fn sixteen_roads_do_not_throw_the_car() {
    drive_along_kerbs(4, 3600);
}

fn drive_along_kerbs(seeds: u64, steps: usize) {
    let world = StaticWorld::default();
    // Tiles of different width: the barrier jumps in by 0.7 m from highway to bridge.
    let road_def = road();
    for offset in [0.0f32, 3.0, 4.2, 5.5] {
        for seed in 0..seeds {
            let (mut bodies, mut impacts, mut car) = on(Pose::at(Vec3::new(offset.min(4.5), 0.9, 0.0)));
            let mut road = Road::new(&road_def, seed, Vec3::ZERO, &mut bodies).unwrap();
            let mut shifter = OriginShifter::new(200.0).unwrap();
            for step in 0..steps {
                shifter.step(car.body(), &mut bodies, Some(&mut road), None, None);
                let pose = bodies.get(car.body()).unwrap().pose();
                road.step(pose.position(), &mut bodies);
                let nose = pose.rotation() * Vec3::NEG_Z;
                let want = ((offset - pose.position().x) * 0.05).clamp(-0.1, 0.1);
                let steer = ((nose.x.atan2(-nose.z) - want) * 3.0).clamp(-0.6, 0.6);
                step_car(&world, &mut bodies, &mut impacts, &mut car, VehicleInput { steer, ..FULL });
                let pose = bodies.get(car.body()).unwrap().pose();
                let (at, up) = (pose.position(), (pose.rotation() * Vec3::Y).y);
                let context = format!("line {offset}, seed {seed}, step {step}: {at}, up {up}");
                // Line 5.5 hits the end of a closer barrier at 30 m/s: the car may hop and lean, not tip over.
                assert!((0.2..1.6).contains(&at.y) && at.x.abs() < 6.0 && up > 0.5, "{context}");
            }
            // On line 5.5 the car may spin, and this driver then keeps its nose against the barrier.
            let speed = car.gauges().speed_mps;
            assert!(offset > 5.0 || speed > 20.0, "line {offset}, seed {seed}: {speed}");
        }
    }
}

#[test]
fn a_floor_of_many_triangles_is_flat_at_top_speed() {
    let mut triangles = Vec::new();
    for i in 0..20 * 400 {
        let (x, z) = ((i % 20) as f32 * 2.0 - 20.0, (i / 20) as f32 * -2.0 + 10.0);
        let [a, b, c, d] = [(x, z), (x + 2.0, z), (x + 2.0, z - 2.0), (x, z - 2.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
        triangles.extend([Triangle::new(a, b, c), Triangle::new(a, c, d)]);
    }
    let world = StaticWorld::build(&triangles, &[]);
    let (mut bodies, mut impacts, mut car) = on(Pose::at(Vec3::new(0.0, 0.62, 0.0)));
    for step in 0..1500 {
        step_car(&world, &mut bodies, &mut impacts, &mut car, FULL);
        let at = bodies.get(car.body()).unwrap().pose().position();
        assert!(step < 60 || ((at.y - 0.6).abs() < 0.05 && at.x.abs() < 0.1), "step {step}: {at}");
    }
}

#[test]
#[ignore = "10-minute (36000 steps) automated driving soak test; run with --release -- --ignored"]
fn ten_minutes_auto_drive_with_origin_shift_zero_allocs_no_nan() {
    let world = StaticWorld::default();
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let road_def = RoadDef {
        active_tiles: 12,
        behind_tiles: 2,
        tiles: vec![
            RoadTileDef {
                name: "highway".into(),
                length: 30.0,
                width: 12.0,
                curb_height: 0.14,
                curb_width: 1.0,
                wall_height: 1.1,
                weight: 6,
            },
            RoadTileDef {
                name: "bridge".into(),
                length: 30.0,
                width: 11.0,
                curb_height: 0.15,
                curb_width: 1.0,
                wall_height: 1.3,
                weight: 3,
            },
            RoadTileDef {
                name: "checkpoint".into(),
                length: 30.0,
                width: 12.0,
                curb_height: 0.14,
                curb_width: 1.0,
                wall_height: 1.4,
                weight: 0,
            },
        ],
    };
    let mut road = Road::new(&road_def, 777, Vec3::ZERO, &mut bodies).unwrap();
    let mut shifter = OriginShifter::new(200.0).unwrap();
    let mut car =
        Vehicle::spawn_car(&VehicleDef::default_car(), Pose::at(Vec3::new(0.0, 0.68, 0.0)), &mut bodies).unwrap();
    let mut player = Character::new(CharacterConfig::default(), Vec3::new(1.2, 0.0, 0.0), &mut bodies).unwrap();
    assert!(car.try_enter(&mut bodies, &mut player));
    car.set_camera_mode(CameraMode::Chase);

    section_begin();
    for step in 0..(60 * 60 * 10) {
        if step > 0 && step % 3_600 == 0 {
            road.queue_story_tile("checkpoint").unwrap();
        }
        shifter.step(car.body(), &mut bodies, Some(&mut road), None, Some(&mut player));
        let (pos, rot) = {
            let b = bodies.get(car.body()).unwrap();
            (b.pose().position(), b.pose().rotation())
        };
        road.step(pos, &mut bodies);

        let target_x = ((step as f32) * 0.004).sin() * 2.2;
        let fwd = rot * Vec3::NEG_Z;
        let yaw = (-fwd.x).atan2(-fwd.z);
        let want_yaw = ((pos.x - target_x) * 0.08).clamp(-0.25, 0.25);
        let steer = ((want_yaw - yaw) * 2.2).clamp(-0.6, 0.6);
        let throttle = if (step / 1_800) % 6 == 5 { 0.45 } else { 0.85 };

        let g = car.step(
            &world,
            None,
            &mut bodies,
            VehicleInput { throttle, steer, ..Default::default() },
            Some(&mut player),
        );
        bodies.step(&world, &mut impacts);
        impacts.clear();

        let b = bodies.get(car.body()).unwrap();
        assert!(
            b.pose().position().is_finite()
                && b.pose().rotation().is_finite()
                && b.velocity().is_finite()
                && g.speed_mps.is_finite()
                && g.rpm.is_finite(),
            "NaN at step {step}"
        );
        // On the road between the barriers and upright: nothing was passed through.
        let (at, up) = (b.pose().position(), (b.pose().rotation() * Vec3::Y).y);
        assert!((0.2..1.6).contains(&at.y) && at.x.abs() < 6.5 && up > 0.5, "step {step}: {at}, up {up}");
        let cam = car.camera_view(&bodies, &world, 0.5);
        assert!(cam.position.is_finite() && cam.rotation.is_finite());
    }
    let allocs = section_end();
    assert_eq!(allocs, 0, "10-minute auto-drive allocated {allocs} times (must be 0)");
    assert_eq!(bodies.stats().dropped_contacts, 0);

    let local_pos = bodies.get(car.body()).unwrap().pose().position();
    assert!(local_pos.length() <= 205.0);
    let total_dist = -shifter.true_position(local_pos).z;
    assert!(
        total_dist > 10_000.0 && shifter.shifts() >= 50,
        "10-minute drive must travel > 10 km with >= 50 origin shifts, got {total_dist:.1} m and {} shifts",
        shifter.shifts()
    );
}

#[test]
#[ignore = "5-minute (18000 steps) boat wave stability soak test; run with --release -- --ignored"]
fn five_minutes_boat_in_waves_never_capsizes_and_is_deterministic() {
    fn run_five_minutes() -> (Vec3, Quat) {
        let world = StaticWorld::default();
        let mut bodies = Bodies::new(BodiesConfig::default());
        let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
        let water_def = WaterDef {
            base_height: 0.0,
            waves: vec![
                WaveDef {
                    amplitude: 0.48,
                    wavelength: 13.0,
                    speed: 3.4,
                    direction: glam::Vec2::new(0.94, 0.34).normalize(),
                    phase: 0.0,
                },
                WaveDef {
                    amplitude: 0.30,
                    wavelength: 7.5,
                    speed: 2.6,
                    direction: glam::Vec2::new(-0.55, 0.83).normalize(),
                    phase: 1.3,
                },
                WaveDef {
                    amplitude: 0.16,
                    wavelength: 4.4,
                    speed: 1.9,
                    direction: glam::Vec2::new(0.25, -0.97).normalize(),
                    phase: 2.1,
                },
            ],
        };
        let mut boat =
            Vehicle::spawn_boat(&VehicleDef::default_boat(), Pose::at(Vec3::new(0.0, 0.35, 0.0)), &mut bodies).unwrap();
        let mut water = Water::new(&water_def);
        let mut shifter = OriginShifter::new(150.0).unwrap();
        boat.set_occupied(true);

        section_begin();
        for step in 0..(60 * 60 * 5) {
            shifter.step(boat.body(), &mut bodies, None, Some(&mut water), None);
            water.tick();
            let steer = ((step as f32) * 0.008).sin() * 0.85;
            let throttle = if (step / 900) % 5 == 4 { -0.35 } else { 0.80 };
            let g = boat.step(
                &world,
                Some(&water),
                &mut bodies,
                VehicleInput { throttle, steer, ..Default::default() },
                None,
            );
            bodies.step(&world, &mut impacts);
            impacts.clear();

            let b = bodies.get(boat.body()).unwrap();
            let up = b.pose().rotation() * Vec3::Y;
            assert!(
                b.pose().position().is_finite() && g.speed_mps.is_finite() && up.y > 0.55,
                "boat unstable or capsized at step {step}: up={up}, pos={}",
                b.pose().position()
            );
        }
        let allocs = section_end();
        assert_eq!(allocs, 0, "5-minute boat run allocated {allocs} times");
        let b = bodies.get(boat.body()).unwrap();
        (b.pose().position(), b.pose().rotation())
    }

    let (p1, r1) = run_five_minutes();
    let (p2, r2) = run_five_minutes();
    assert_eq!(bits3(p1), bits3(p2));
    assert_eq!(r1.to_array().map(f32::to_bits), r2.to_array().map(f32::to_bits));
}

/// A model of the game's own: slides where it is pushed.
struct Sledge {
    steps: u32,
}

impl VehicleModel for Sledge {
    type Save = u32;

    fn step(&mut self, ctx: ModelStep<'_>) -> Gauges {
        self.steps += 1;
        let body = ctx.bodies.get(ctx.body).unwrap();
        let (forward, center) = (body.pose().rotation() * Vec3::NEG_Z, body.center());
        let speed_mps = body.velocity().dot(forward);
        ctx.bodies.apply_impulse(ctx.body, forward * ctx.input.throttle * 10.0, center);
        Gauges { speed_mps, ..Default::default() }
    }

    fn save(&self) -> u32 {
        self.steps
    }

    fn restore(&mut self, saved: &u32) -> Result<(), crate::core::error::EngineError> {
        self.steps = *saved;
        Ok(())
    }
}

#[test]
fn a_game_can_add_its_own_model() {
    let world = flat_world(100.0, 100.0);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let mut hull = BodyDesc::dynamic(Shape::cuboid(Vec3::new(0.4, 0.1, 0.8)).unwrap(), 100.0, Pose::at(Vec3::Y * 0.1));
    let body = bodies.spawn(hull.as_mut().unwrap()).unwrap();
    let mut sledge =
        Vehicle::new(body, &SeatDef::default(), CameraDef::default(), &bodies, Sledge { steps: 0 }).unwrap();
    let push = |sledge: &mut Vehicle<Sledge>, bodies: &mut Bodies, impacts: &mut _| {
        sledge.step(&world, None, bodies, FULL, None);
        bodies.step(&world, impacts);
    };
    for _ in 0..30 {
        push(&mut sledge, &mut bodies, &mut impacts);
    }
    let rolled = bodies.get(body).unwrap().pose().position().z;
    assert!(rolled.abs() < 1e-3, "an empty vehicle gets no throttle, moved {rolled}");
    sledge.set_occupied(true);
    for _ in 0..60 {
        push(&mut sledge, &mut bodies, &mut impacts);
    }
    assert!(sledge.gauges().speed_mps > 1.0, "{}", sledge.gauges().speed_mps);
    let saved = sledge.save();
    push(&mut sledge, &mut bodies, &mut impacts);
    sledge.adopt(&saved, &bodies).unwrap();
    assert_eq!(serde_json::to_string(&saved).unwrap(), serde_json::to_string(&sledge.save()).unwrap());
}

/// `saved` with one field set, by its JSON pointer.
fn with_field<T: Serialize + DeserializeOwned>(saved: &T, field: &str, value: serde_json::Value) -> T {
    let mut json = serde_json::to_value(saved).unwrap();
    *json.pointer_mut(field).unwrap_or_else(|| panic!("no {field}")) = value;
    serde_json::from_value(json).unwrap()
}

#[test]
fn damaged_saves_are_refused_and_change_nothing() {
    let mut bodies = Bodies::new(BodiesConfig::default());
    let at = |x: f32| Pose::at(Vec3::new(x, 1.0, 0.0));
    let mut car = Vehicle::spawn_car(&VehicleDef::default_car(), at(0.0), &mut bodies).unwrap();
    let mut boat = Vehicle::spawn_boat(&VehicleDef::default_boat(), at(30.0), &mut bodies).unwrap();
    let mut road = Road::new(&road(), 3, Vec3::ZERO, &mut bodies).unwrap();
    let mut shifter = OriginShifter::new(50.0).unwrap();
    let mut water = water();
    let hull = serde_json::to_value(boat.body()).unwrap();

    let saved = car.save();
    for (field, value) in [
        ("/shell/body", hull.clone()),
        ("/shell/driver", hull.clone()),
        ("/shell/carried", json!([0.0, 0.0, 0.0, 2.0])),
        ("/shell/boom/0/0", json!(1.0e9)),
        ("/shell/gauges/0/rpm", json!(-1.0)),
        ("/shell/gauges/1/rpm_norm", json!(1.5)),
        ("/shell/gauges/1/gear", json!(-2)),
        ("/shell/gauges/1/throttle", json!(-0.5)),
        ("/shell/gauges/1/engine_pitch", json!(-1.0)),
        ("/shell/gauges/1/engine_volume", json!(7.0)),
        ("/model/wheels/2/steer", json!(0.1)),
        ("/model/last_wheels/3/steer", json!(0.1)),
    ] {
        let error = car.adopt(&with_field(&saved, field, value), &bodies).expect_err(field);
        assert_eq!(error.info.code, "E1105");
        assert_eq!(car.save(), saved, "{field}");
    }
    car.adopt(&saved, &bodies).unwrap();

    let saved = boat.save();
    for (field, value) in [
        ("/shell/body", serde_json::to_value(car.body()).unwrap()),
        ("/shell/driver", hull),
        ("/shell/gauges/1/slip", json!(2.0)),
        ("/model/rudder", json!(9.0)),
    ] {
        boat.adopt(&with_field(&saved, field, value), &bodies).expect_err(field);
        assert_eq!(boat.save(), saved, "{field}");
    }
    boat.adopt(&saved, &bodies).unwrap();

    let saved = road.save();
    let json = serde_json::to_value(&saved).unwrap();
    for (field, value) in [
        ("/next_sequence", json!(0)),
        ("/next_sequence", json!(1000)),
        ("/active/1/sequence", json!(0)),
        ("/active/1/center", json!([0.0, 0.0, 500.0])),
        ("/active/1/end_z", json!(500.0)),
        ("/active/1/bodies", json["active"][2]["bodies"].clone()),
        ("/active/1", json["active"][2].clone()),
    ] {
        road.adopt(&with_field(&saved, field, value), &bodies).expect_err(field);
        assert_eq!(road.save(), saved, "{field}");
    }
    road.adopt(&saved, &bodies).unwrap();

    for offset in [[0.5, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0e300]] {
        shifter.restore(&with_field(&shifter.save(), "/offset", json!(offset))).unwrap_err();
    }
    water.restore(&with_field(&water.save(), "/offset", json!([1.0e308, 0.0]))).unwrap_err();
}

#[test]
fn the_seat_belongs_to_the_character_in_it() {
    let world = flat_world(100.0, 100.0);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let upside_down = Pose::new(Vec3::Y * 0.6, Quat::from_rotation_z(PI));
    let mut car = Vehicle::spawn_car(&VehicleDef::default_car(), upside_down, &mut bodies).unwrap();
    let mut player = Character::new(CharacterConfig::default(), Vec3::X * 1.5, &mut bodies).unwrap();
    let mut other = Character::new(CharacterConfig::default(), Vec3::X * -1.5, &mut bodies).unwrap();

    // Stopping the engine does not free the seat.
    assert!(car.try_enter(&mut bodies, &mut player));
    car.set_occupied(false);
    assert!(car.is_occupied() && !car.try_enter(&mut bodies, &mut other));
    assert!(car.try_exit(&world, &mut bodies, &mut other).is_none());
    assert!(car.try_exit(&world, &mut bodies, &mut player).is_some());

    // The body of an overturned car goes, and a new body takes its slot.
    player.position = Vec3::X * 1.5;
    assert!(car.try_enter(&mut bodies, &mut player));
    bodies.despawn(car.body());
    let block = Shape::cuboid(Vec3::splat(0.2)).unwrap();
    bodies.spawn(&BodyDesc::fixed(block, Pose::at(Vec3::Y * 50.0))).unwrap();
    assert_eq!(car.step(&world, None, &mut bodies, FULL, Some(&mut player)), Gauges::default());
    let feet = car.try_exit(&world, &mut bodies, &mut player).unwrap();
    assert!((0.0..0.05).contains(&feet.y) && feet.length() < 3.0, "{feet}");
    assert!(!car.is_occupied() && !car.try_enter(&mut bodies, &mut player));

    // A driver whose body is gone leaves the seat free.
    let mut car = Vehicle::spawn_car(&VehicleDef::default_car(), Pose::at(Vec3::Y * 0.7), &mut bodies).unwrap();
    player.position = Vec3::X * 1.5;
    assert!(car.try_enter(&mut bodies, &mut player));
    bodies.despawn(player.body());
    car.step(&world, None, &mut bodies, FULL, None);
    assert!(!car.is_occupied());
    car.adopt(&car.save(), &bodies).unwrap();
}
