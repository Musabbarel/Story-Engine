//! Loads `engine/examples/vehicles/*.ron`, drives ten minutes on the endless road without a window, then
//! measures what a step costs.
//! Run: cargo run --release -p angine-engine --example drive

use std::time::Instant;

use angine_engine::core::error::AngineError;
use angine_engine::core::event::EventQueue;
use angine_engine::core::measure::{CountingAlloc, max, mean, percentile, section_begin, section_end};
use angine_engine::core::pool::WhenFull;
use angine_engine::physics::{Bodies, BodiesConfig, Character, CharacterConfig, Pose, StaticWorld, Triangle};
use angine_engine::vehicle::{Names, OriginShifter, Road, Vehicle, VehicleInput, VehicleSet, Water};
use glam::Vec3;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

type Failure = Box<dyn std::error::Error>;

fn load() -> Result<VehicleSet, Failure> {
    // A game lists what its package and its sound folder hold.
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
    };
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/examples/vehicles");
    VehicleSet::load_dir(dir, &names)
        .map_err(|errors| errors.iter().map(AngineError::to_string).collect::<Vec<_>>().join("\n").into())
}

/// What a game does in each step: shift, road, vehicle, bodies, camera.
fn ten_minutes(set: &VehicleSet) -> Result<(), Failure> {
    let world = StaticWorld::default();
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let mut road = Road::new(set.road.as_ref().ok_or("no road.ron")?, 2026, Vec3::ZERO, &mut bodies)?;
    let mut shifter = OriginShifter::new(200.0)?;
    let car_def = set.get("car").ok_or("no car.ron")?;
    let mut car = Vehicle::spawn_car(car_def, Pose::at(Vec3::Y * 0.68), &mut bodies)?;
    let mut player = Character::new(CharacterConfig::default(), Vec3::new(1.2, 0.0, 0.0), &mut bodies)?;
    if !car.try_enter(&mut bodies, &mut player) {
        return Err("the player stands too far from the car".into());
    }
    road.queue_story_tile("checkpoint")?;

    let mut top = 0.0f32;
    let (mut low, mut high) = (f32::MAX, f32::MIN);
    section_begin();
    for step in 0..10 * 60 * 60 {
        shifter.step(car.body(), &mut bodies, Some(&mut road), None, Some(&mut player));
        let pose = bodies.get(car.body()).ok_or("the car is gone")?.pose();
        road.step(pose.position(), &mut bodies);
        // Swings over the road; a game puts its own input here.
        let nose = pose.rotation() * Vec3::NEG_Z;
        let line = (step as f32 * 0.004).sin() * 2.2;
        let heading = ((line - pose.position().x) * 0.08).clamp(-0.25, 0.25);
        let steer = ((nose.x.atan2(-nose.z) - heading) * 2.2).clamp(-0.6, 0.6);
        let input = VehicleInput { throttle: 1.0, steer, ..Default::default() };
        top = top.max(car.step(&world, None, &mut bodies, input, Some(&mut player)).speed_kmh());
        bodies.step(&world, &mut impacts);
        impacts.clear();
        let view = car.camera_view(&bodies, &world, 0.5);
        if !(pose.position().is_finite() && view.position.is_finite()) {
            return Err(format!("not a number in step {step}").into());
        }
        (low, high) = (low.min(pose.position().y), high.max(pose.position().y));
    }
    let allocations = section_end();
    let at = bodies.get(car.body()).ok_or("the car is gone")?.pose().position();
    println!(
        "10 min: {:.0} m, top {top:.0} km/h, height {low:.2} to {high:.2} m, {} shifts, {} bodies, {allocations} allocations",
        -shifter.true_position(at).z,
        shifter.shifts(),
        bodies.iter().count(),
    );
    Ok(())
}

/// Time of the vehicles alone and of the whole step with `Bodies::step`.
fn cost(set: &VehicleSet, name: &str, count: usize) -> Result<(), Failure> {
    const STEPS: usize = 3600;
    let [a, b, c, d] = [(-500.0, -2000.0), (-500.0, 100.0), (500.0, 100.0), (500.0, -2000.0)]
        .map(|(x, z)| Vec3::new(x, if name == "boat" { -20.0 } else { 0.0 }, z));
    let world = StaticWorld::build(&[Triangle::new(a, b, c), Triangle::new(a, c, d)], &[]);
    let mut water = Water::new(set.water.as_ref().ok_or("no water.ron")?);
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut impacts = EventQueue::new(64, WhenFull::RecycleOldest);
    let def = set.get(name).ok_or("no such vehicle")?;
    let place = |i: usize| Pose::at(Vec3::new(i as f32 * 12.0 - 42.0, 0.68, 0.0));
    let (mut cars, mut boats) = (Vec::new(), Vec::new());
    for i in 0..count {
        if name == "boat" {
            boats.push(Vehicle::spawn_boat(def, place(i), &mut bodies)?);
        } else {
            cars.push(Vehicle::spawn_car(def, place(i), &mut bodies)?);
        }
    }
    cars.iter_mut().for_each(|v| v.set_occupied(true));
    boats.iter_mut().for_each(|v| v.set_occupied(true));
    let (mut own, mut all) = (vec![0.0; STEPS], vec![0.0; STEPS]);
    section_begin();
    for i in 0..STEPS {
        // Slalom with gas and brakes, so that nothing sleeps.
        let steer = (i as f32 * 0.03).sin() * 0.3;
        let input = VehicleInput { throttle: 0.8, steer, brake: f32::from(i % 600 > 540), handbrake: false };
        let start = Instant::now();
        water.tick();
        for car in &mut cars {
            car.step(&world, None, &mut bodies, input, None);
        }
        for boat in &mut boats {
            boat.step(&world, Some(&water), &mut bodies, input, None);
        }
        own[i] = start.elapsed().as_secs_f64() * 1e6;
        bodies.step(&world, &mut impacts);
        all[i] = start.elapsed().as_secs_f64() * 1e6;
        impacts.clear();
    }
    let allocations = section_end();
    let line = |v: &[f64]| format!("{:.1} / {:.1} / {:.1}", mean(v), percentile(v, 99.0), max(v));
    println!("{count} {name}: vehicle {} us, with physics {} us, {allocations} allocations", line(&own), line(&all));
    Ok(())
}

fn main() -> Result<(), Failure> {
    let set = load()?;
    ten_minutes(&set)?;
    println!("cost of a step, mean / p99 / worst");
    for (name, count) in [("car", 1), ("car", 8), ("boat", 1), ("boat", 8)] {
        cost(&set, name, count)?;
    }
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!("machine load {}", load.trim());
    Ok(())
}
