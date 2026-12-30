//! The road and the lake, played by input only.

mod common;

use common::*;
use glam::{Vec2, Vec3};
use story_engine::core::input::{Key, RawEvent, Recorder, StepInput};
use story_engine::core::measure::{self, CountingAlloc};
use story_engine::fps::LOOK;
use story_engine_game::Place;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn go_to(d: &mut Driver, key: Key, place: Place) {
    d.tap(key);
    assert_eq!(d.game.rules.place(), place);
}

/// The save of the place the player is in, by its key, as in play.
fn load_place(game: &mut Game) -> bool {
    let load = 1 << game.action_map().action_names().iter().position(|a| a == "load").unwrap();
    game.step(&StepInput { held: load, pressed: load, ..StepInput::default() });
    game.rules.away.as_ref().unwrap().notice.0 == "hud.loaded"
}

fn seated(d: &Driver) -> bool {
    d.game.rules.away.as_ref().is_some_and(|a| a.seated())
}

fn vehicle(d: &Driver) -> (Vec3, Vec3, Vec3) {
    let pose = d.game.rules.away.as_ref().unwrap().vehicle_pose(1.0);
    (pose.position(), pose.rotation() * Vec3::NEG_Z, pose.rotation() * Vec3::Y)
}

/// From the spawn to the car's left door, and in.
fn into_car(d: &mut Driver) {
    go_to(d, Key::F2, Place::Road);
    d.walk_away(0.2, 0.8);
    d.tap(Key::KeyE);
    assert!(seated(d), "not in the car from {}", d.feet_away());
}

/// Down the jetty to the boat, and in.
fn into_boat(d: &mut Driver) {
    go_to(d, Key::F3, Place::Lake);
    d.walk_away(-0.8, 18.5);
    d.tap(Key::KeyE);
    assert!(seated(d), "not in the boat from {}, boat at {}", d.feet_away(), vehicle(d).0);
}

trait Out {
    fn feet_away(&self) -> Vec3;
    fn walk_away(&mut self, x: f32, z: f32);
}

impl Out for Driver {
    fn feet_away(&self) -> Vec3 {
        self.game.position()
    }
    /// `Driver::go` for a place away from the yard; the player starts facing -Z.
    fn walk_away(&mut self, x: f32, z: f32) {
        for _ in 0..600 {
            let at = self.game.position();
            let d = Vec2::new(x - at.x, z - at.z);
            if d.length() < 0.25 {
                break;
            }
            let yaw = self.game.rules.away.as_ref().unwrap().walker.yaw;
            let (sin, cos) = yaw.sin_cos();
            let side = d.dot(Vec2::new(cos, -sin));
            let ahead = d.dot(Vec2::new(-sin, -cos));
            self.key(Key::KeyW, ahead > 0.1);
            self.key(Key::KeyS, ahead < -0.1);
            self.key(Key::KeyD, side > 0.1);
            self.key(Key::KeyA, side < -0.1);
            self.step();
        }
        [Key::KeyW, Key::KeyS, Key::KeyA, Key::KeyD].iter().for_each(|&k| self.key(k, false));
        self.wait(10);
    }
}

/// One step towards `heading` (0 is -Z, positive left) at about `speed`.
fn steer(d: &mut Driver, heading: f32, speed: f32) {
    let (_, nose, _) = vehicle(d);
    let now = (-nose.x).atan2(-nose.z);
    let error = (heading - now + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    d.key(Key::KeyA, error > 0.012);
    d.key(Key::KeyD, error < -0.012);
    d.key(Key::KeyW, d.game.rules.away.as_ref().unwrap().gauges(1.0).speed_mps < speed);
    d.step();
}

/// Keeps the right lane.
fn follow_road(d: &mut Driver, steps: u32, speed: f32) {
    for _ in 0..steps {
        let (at, _, up) = vehicle(d);
        assert!(up.y > 0.8 && at.y > 0.2 && at.y < 1.6 && at.x.abs() < 6.0, "left the road at {at}");
        steer(d, ((at.x - 2.0) * 0.03).clamp(-0.12, 0.12), speed);
    }
}

/// Saves, plays `steps` on, loads and plays the same inputs again: the same state, bit for bit.
fn resumes(d: &mut Driver, mut play: impl FnMut(&mut Driver)) {
    d.key(Key::F6, true);
    d.step();
    d.key(Key::F6, false);
    let saved = snapshot(&mut d.game);
    let from = d.inputs.len();
    play(d);
    let inputs: Vec<StepInput> = d.inputs[from..].to_vec();
    let expected = snapshot(&mut d.game);
    assert!(saved != expected, "nothing moved");
    assert!(load_place(&mut d.game), "no load");
    assert!(snapshot(&mut d.game) == saved, "load is not the saved state");
    inputs.iter().for_each(|i| d.game.step(i));
    assert!(snapshot(&mut d.game) == expected, "differs after loading");
}

#[test]
fn drives_the_road_saves_in_motion_and_gets_out() {
    let mut d = Driver::with_saves("drive-road");
    into_car(&mut d);
    follow_road(&mut d, 900, 25.0);
    let shifts = d.game.rules.away.as_ref().unwrap().shifter.as_ref().unwrap().shifts();
    assert!(shifts > 0, "no origin shift");
    resumes(&mut d, |d| follow_road(d, 300, 25.0));
    // No getting out at speed.
    d.tap(Key::KeyE);
    assert!(seated(&d));
    d.key(Key::KeyW, false);
    d.key(Key::KeyA, false);
    d.key(Key::KeyD, false);
    // Brake, then the handbrake holds it.
    d.key(Key::KeyS, true);
    for _ in 0..600 {
        if d.game.rules.away.as_ref().unwrap().gauges(1.0).speed_mps < 0.5 {
            break;
        }
        d.step();
    }
    d.key(Key::KeyS, false);
    d.key(Key::Space, true);
    d.wait(60);
    d.key(Key::Space, false);
    d.tap(Key::KeyE);
    assert!(
        !seated(&d),
        "stuck in the car: {:?} {:?}",
        d.game.rules.away.as_ref().unwrap().gauges(1.0).speed_mps,
        vehicle(&d)
    );
    let feet = d.feet_away();
    assert!(feet.y > -0.1 && feet.distance(vehicle(&d).0) < 3.5, "{feet}");
    d.wait(60);
    assert!(d.feet_away().y > -0.1, "fell through the road");
    d.tap(Key::F5);
    assert_eq!(d.game.rules.place(), Place::Road);
    assert!(!seated(&d) && vehicle(&d).0.distance(Vec3::new(2.0, 0.7, 0.0)) < 0.3, "not reset");
}

#[test]
fn a_fresh_game_loads_the_drive() {
    let mut d = Driver::with_saves("drive-fresh");
    into_car(&mut d);
    follow_road(&mut d, 400, 20.0);
    d.tap(Key::F6);
    snapshot(&mut d.game);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("drive-fresh-{}", std::process::id()));
    assert!(load_place(&mut d.game));
    let saved = snapshot(&mut d.game);
    let mut other = common::Driver::new().game;
    other.set_save_dir(&dir, "0.1.0").unwrap();
    other.rules.travel(&other.stage, Place::Road);
    assert!(load_place(&mut other));
    assert!(snapshot(&mut other) == saved);
}

#[test]
fn the_boat_waits_at_the_jetty_takes_a_passenger_and_lets_them_out() {
    let mut d = Driver::with_saves("drive-dock");
    go_to(&mut d, Key::F3, Place::Lake);
    let moored = vehicle(&d).0;
    d.wait(1800);
    let drift = vehicle(&d).0 - moored;
    assert!(Vec2::new(drift.x, drift.z).length() < 1.0, "drifted {drift}");
    d.walk_away(-0.8, 18.5);
    d.tap(Key::KeyE);
    assert!(seated(&d), "not in the boat from {}, boat at {}", d.feet_away(), vehicle(&d).0);
    d.wait(120);
    d.tap(Key::KeyE);
    d.wait(60);
    assert!(!seated(&d), "cannot get out at the jetty");
    assert!(d.feet_away().y > 0.4, "not on the planks: {}", d.feet_away());
}

/// Round a circle of 15 m in the free half of the basin.
fn circle(d: &mut Driver, steps: u32) {
    for _ in 0..steps {
        let (at, _, up) = vehicle(d);
        assert!(up.y > 0.6 && at.y.abs() < 1.5, "capsizing at {at}, up {up}");
        assert!(at.x.abs() < 27.0 && at.z.abs() < 27.0, "at the wall: {at}");
        let from = Vec2::new(at.x + 4.0, at.z + 6.0);
        // Along the circle, turned in or out by how far off it is.
        let tangent = Vec2::new(from.y, -from.x).normalize_or(Vec2::NEG_Y);
        let want = tangent - from.normalize_or_zero() * ((from.length() - 15.0) * 0.15).clamp(-1.0, 1.0);
        steer(d, (-want.x).atan2(-want.y), 5.0);
    }
}

#[test]
fn a_minute_on_the_lake_with_a_save_on_the_way() {
    let mut d = Driver::with_saves("drive-lake");
    into_boat(&mut d);
    circle(&mut d, 1800);
    resumes(&mut d, |d| circle(d, 300));
    circle(&mut d, 1500);
    // Open water: stays in the boat.
    assert!(vehicle(&d).0.x.abs() > 4.0 || vehicle(&d).0.z < 12.0);
    d.tap(Key::KeyE);
    assert!(seated(&d), "got out on open water");
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "reads resident memory from /proc/self/statm")]
fn places_change_without_growing_and_the_yard_waits() {
    let resident = || {
        let statm = std::fs::read_to_string("/proc/self/statm").unwrap();
        statm.split(' ').nth(1).unwrap().parse::<u64>().unwrap() * 4096
    };
    let mut d = Driver::new();
    d.go(0.0, 2.0);
    let yard = d.feet();
    let round = |d: &mut Driver| {
        go_to(d, Key::F2, Place::Road);
        d.wait(30);
        go_to(d, Key::F3, Place::Lake);
        d.wait(30);
        go_to(d, Key::F1, Place::Yard);
        d.wait(2);
    };
    (0..3).for_each(|_| round(&mut d));
    let before = resident();
    (0..20).for_each(|_| round(&mut d));
    let grown = resident().saturating_sub(before);
    println!("resident growth over 20 rounds: {grown} bytes");
    assert!(grown < 16 << 20, "{grown}");
    assert!(d.feet().distance(yard) < 0.1, "the yard moved the player");
}

#[test]
fn steady_frames_of_both_places_allocate_nothing() {
    let mut d = Driver::new();
    let quiet = |d: &mut Driver, steps: u32| {
        let input = *d.inputs.last().unwrap();
        let input = StepInput { pressed: 0, released: 0, ..input };
        let mut most = 0;
        for _ in 0..steps {
            measure::section_begin();
            d.game.step(&input);
            d.game.draw_ui(60);
            most = measure::section_end().max(most);
        }
        most
    };
    into_car(&mut d);
    follow_road(&mut d, 200, 25.0);
    d.key(Key::KeyA, false);
    d.key(Key::KeyD, false);
    d.key(Key::KeyW, true);
    d.wait(1);
    // Far enough for shifts and new tiles.
    let before = d.game.rules.away.as_ref().unwrap().shifter.as_ref().unwrap().shifts();
    assert_eq!(quiet(&mut d, 600), 0, "road");
    assert!(d.game.rules.away.as_ref().unwrap().shifter.as_ref().unwrap().shifts() > before);
    d.key(Key::KeyW, false);
    into_boat(&mut d);
    d.key(Key::KeyW, true);
    d.wait(30);
    assert_eq!(quiet(&mut d, 120), 0, "lake");
}

#[test]
#[ignore = "2 minutes of road; run with --release"]
fn two_minutes_of_road() {
    let mut d = Driver::with_saves("drive-long");
    into_car(&mut d);
    follow_road(&mut d, 3600, 30.0);
    resumes(&mut d, |d| follow_road(d, 3600, 30.0));
    let a = d.game.rules.away.as_ref().unwrap();
    let shifter = a.shifter.as_ref().unwrap();
    let far = -shifter.true_position(vehicle(&d).0).z;
    println!("{far:.0} m, {} origin shifts", shifter.shifts());
    assert!(far > 2000.0 && shifter.shifts() > 8);
}

/// Turns the view in the seat or on foot by this much, radians, positive left and up.
fn look(d: &mut Driver, yaw: f32, pitch: f32) {
    d.mouse(RawEvent::MouseMotion { dx: -yaw / LOOK, dy: -pitch / LOOK });
}

fn record(d: &Driver, name: &str) {
    let dir = common::root().join("../target/f7");
    std::fs::create_dir_all(&dir).unwrap();
    let mut recorder = Recorder::new(d.inputs.len());
    d.inputs.iter().for_each(|&i| {
        recorder.record(i);
    });
    recorder.save(&dir.join(format!("{name}.rec")), d.game.action_map()).unwrap();
    println!("{name}: {} steps", d.inputs.len());
}

#[test]
#[ignore = "writes target/f7/*.rec for test-dunyasi --headless --input, not a check"]
fn write_drive_recordings() {
    let mut d = Driver::new();
    go_to(&mut d, Key::F2, Place::Road);
    d.walk_away(-2.0, -5.0);
    let at = vehicle(&d).0;
    let to = at - d.feet_away() - Vec3::Y * 1.6;
    let yaw = (-to.x).atan2(-to.z) - d.game.rules.away.as_ref().unwrap().walker.yaw;
    look(&mut d, yaw, to.y.atan2(Vec2::new(to.x, to.z).length()));
    d.wait(5);
    record(&d, "car_outside");

    let mut d = Driver::new();
    into_car(&mut d);
    follow_road(&mut d, 600, 25.0);
    record(&d, "car_inside");

    let mut d = Driver::new();
    into_car(&mut d);
    d.key(Key::KeyA, true);
    d.tap(Key::KeyV);
    look(&mut d, 2.75, 0.3);
    d.wait(90);
    record(&d, "wheels_steered");

    let mut d = Driver::new();
    go_to(&mut d, Key::F3, Place::Lake);
    d.walk_away(0.6, 24.0);
    d.wait(300);
    look(&mut d, 0.45, -0.3);
    d.wait(5);
    record(&d, "lake_jetty");

    let mut d = Driver::new();
    into_boat(&mut d);
    circle(&mut d, 500);
    record(&d, "boat_inside");
    d.tap(Key::KeyV);
    look(&mut d, 0.7, -0.05);
    circle(&mut d, 100);
    record(&d, "boat_outside");
}
