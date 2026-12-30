use glam::Vec2;

use super::*;
use crate::core::measure::{section_begin, section_end};

const DT: f32 = 1.0 / 60.0;

fn scene(world: &StaticWorld) -> Scene<'_> {
    Scene { world, moving: &[] }
}

fn walk(x: f32, z: f32) -> CharacterInput {
    CharacterInput { walk: Vec2::new(x, z), ..Default::default() }
}

/// Its body lives in a world of its own: these tests look at the character alone.
fn new_character(config: CharacterConfig, position: Vec3) -> Result<Character, crate::core::error::EngineError> {
    Character::new(config, position, &mut Bodies::new(BodiesConfig { bodies: 1, contacts: 1, ..Default::default() }))
}

impl Character {
    fn step_in(&mut self, scene: Scene, input: CharacterInput) -> CharacterEvents {
        self.advance(scene, Vec3::ZERO, input).0
    }
}

fn spawn(position: Vec3) -> Character {
    new_character(CharacterConfig::default(), position).unwrap()
}

/// Floor made of 1 m squares, so walking always crosses seams.
fn floor(t: &mut Vec<Triangle>, half: i32, y: f32) {
    for x in -half..half {
        for z in -half..half {
            let (x, z) = (x as f32, z as f32);
            quad(t, v(x, y, z), v(x, y, z + 1.0), v(x + 1.0, y, z + 1.0), v(x + 1.0, y, z));
        }
    }
}

/// Upright wall from `a` to `b` in the XZ plane, 3 m high, one quad per metre or so.
fn wall(t: &mut Vec<Triangle>, a: Vec2, b: Vec2) {
    let pieces = a.distance(b).ceil() as i32;
    let at = |i: i32, y: f32| {
        let p = a.lerp(b, i as f32 / pieces as f32);
        v(p.x, y, p.y)
    };
    for i in 0..pieces {
        quad(t, at(i, -0.5), at(i + 1, -0.5), at(i + 1, 3.0), at(i, 3.0));
    }
}

/// Plane rising along +X from the origin.
fn slope(degrees: f32) -> StaticWorld {
    let mut t = Vec::new();
    floor(&mut t, 10, 0.0);
    let (rise, run) = degrees.to_radians().sin_cos();
    for i in 0..20 {
        let (a, b) = (i as f32, i as f32 + 1.0);
        let (a, b) = (v(a * run, a * rise, 0.0), v(b * run, b * rise, 0.0));
        let z = v(0.0, 0.0, 5.0);
        quad(&mut t, a - z, a + z, b + z, b - z);
    }
    StaticWorld::build(&t, &[])
}

/// Steps of `rise` x `run` along +X starting at x = 1, then a platform.
fn stairs(rise: f32, run: f32, count: i32) -> Vec<Triangle> {
    let mut t = Vec::new();
    floor(&mut t, 6, 0.0);
    for i in 0..count {
        let (x, y) = (1.0 + i as f32 * run, i as f32 * rise);
        // The platform is 5 m long.
        let end = if i + 1 == count { x + 5.0 } else { x + run };
        quad(&mut t, v(x, y, -2.0), v(x, y, 2.0), v(x, y + rise, 2.0), v(x, y + rise, -2.0));
        let top = y + rise;
        quad(&mut t, v(x, top, -2.0), v(x, top, 2.0), v(end, top, 2.0), v(end, top, -2.0));
    }
    t
}

/// Runs `steps` steps and returns the last position.
fn run(c: &mut Character, scene: Scene, input: CharacterInput, steps: usize) -> Vec3 {
    for _ in 0..steps {
        c.step_in(scene, input);
    }
    c.position
}

/// Drops the character onto the ground below it.
fn settle(c: &mut Character, scene: Scene) {
    run(c, scene, walk(0.0, 0.0), 30);
    assert!(c.ground().is_some(), "no ground at {}", c.position);
}

#[test]
fn walks_over_seams_at_full_speed() {
    let mut t = Vec::new();
    floor(&mut t, 12, 0.0);
    let world = StaticWorld::build(&t, &[]);
    for dir in [Vec2::X, Vec2::Y, Vec2::new(0.6, 0.8), Vec2::new(-1.0, 1.0).normalize()] {
        let mut c = spawn(v(0.0, 0.2, 0.0));
        settle(&mut c, scene(&world));
        let start = c.position;
        for i in 1..=120 {
            let events = c.step_in(scene(&world), walk(dir.x, dir.y));
            assert_eq!(events, CharacterEvents::default());
            let expected = start + v(dir.x, 0.0, dir.y) * (4.5 * DT * i as f32);
            assert!(c.position.distance(expected) < 2e-3, "step {i}: {} not {expected}", c.position);
            assert!(c.ground().is_some());
        }
    }
}

#[test]
fn climbs_and_descends_stairs() {
    for (rise, run_len) in [(0.18, 0.28), (0.3, 0.3), (0.3, 0.25), (0.1, 0.1)] {
        let mesh = StaticWorld::build(&stairs(rise, run_len, 10), &[]);
        let mut c = spawn(v(0.0, 0.0, 0.0));
        settle(&mut c, scene(&mesh));
        let mut highest = 0.0f32;
        for _ in 0..400 {
            if c.position.x > 3.0 + 10.0 * run_len {
                break;
            }
            c.step_in(scene(&mesh), walk(1.0, 0.0));
            assert!(c.ground().is_some(), "fell while climbing at {}", c.position);
            assert!(c.position.y >= highest - 1e-3, "sank while climbing from {highest} to {}", c.position);
            highest = highest.max(c.position.y);
        }
        assert!((c.position.y - rise * 10.0).abs() < 1e-3, "top not reached: {}", c.position);
        for _ in 0..400 {
            if c.position.x < 0.5 {
                break;
            }
            c.step_in(scene(&mesh), walk(-1.0, 0.0));
            assert!(c.ground().is_some(), "fell while descending at {}", c.position);
        }
        assert!(c.position.y.abs() < 1e-3 && c.position.x < 0.5, "bottom not reached: {}", c.position);
    }
}

#[test]
fn step_height_is_a_limit() {
    for (rise, climbs) in [(0.05, true), (0.3, true), (0.33, false), (0.36, false), (0.5, false), (0.9, false)] {
        let as_mesh = StaticWorld::build(&stairs(rise, 0.3, 1), &[]);
        let mut t = Vec::new();
        floor(&mut t, 6, 0.0);
        let block = Shape::cuboid(v(3.0, 1.0, 2.0)).unwrap();
        let as_box = StaticWorld::build(&t, &[Collider::new(0, block, Pose::at(v(4.0, rise - 1.0, 0.0)))]);
        for world in [as_mesh, as_box] {
            for heading in [walk(1.0, 0.0), walk(0.9, 0.3), walk(0.1, 0.0)] {
                let mut c = spawn(v(0.55, 0.0, 0.0));
                settle(&mut c, scene(&world));
                // 2 m of walking.
                run(&mut c, scene(&world), heading, (26.7 / heading.walk.length()) as usize);
                let expected = if climbs { rise } else { 0.0 };
                assert!((c.position.y - expected).abs() < 2e-3, "rise {rise}, {heading:?}: {}", c.position);
            }
        }
    }
}

#[test]
fn slope_limit_is_a_limit() {
    let mut c = spawn(v(-1.0, 0.0, 0.0));
    let world = slope(44.0);
    settle(&mut c, scene(&world));
    run(&mut c, scene(&world), walk(1.0, 0.0), 120);
    assert!(c.ground().is_some() && c.position.y > 4.0, "44 degrees must be climbed: {}", c.position);
    // Standing still on it does not creep.
    let before = run(&mut c, scene(&world), walk(0.0, 0.0), 1);
    assert_eq!(before, run(&mut c, scene(&world), walk(0.0, 0.0), 600));
    // Down again without leaving the ground.
    for _ in 0..60 {
        c.step_in(scene(&world), walk(-1.0, 0.0));
        assert!(c.ground().is_some());
    }

    let world = slope(46.0);
    let mut c = spawn(v(-1.0, 0.0, 0.0));
    settle(&mut c, scene(&world));
    run(&mut c, scene(&world), walk(1.0, 0.0), 300);
    assert!(c.position.y < 0.05, "46 degrees must not be climbed: {}", c.position);
    // Not by jumping against it either.
    for _ in 0..600 {
        c.step_in(scene(&world), CharacterInput { jump: true, ..walk(1.0, 0.0) });
        assert!(c.position.y < 1.5, "jumped up a steep slope to {}", c.position);
    }
    // Put high on it, the character slides to the floor, also when pushing uphill.
    for input in [walk(0.0, 0.0), walk(1.0, 0.0)] {
        let mut c = spawn(v(4.0, 5.0, 0.0));
        run(&mut c, scene(&world), input, 600);
        assert!(c.position.y < 0.05, "stuck on a steep slope at {}", c.position);
    }
}

#[test]
fn slides_along_walls() {
    let mut t = Vec::new();
    floor(&mut t, 12, 0.0);
    wall(&mut t, Vec2::new(1.0, -12.0), Vec2::new(1.0, 12.0));
    let world = StaticWorld::build(&t, &[]);
    let mut c = spawn(v(0.0, 0.0, -8.0));
    settle(&mut c, scene(&world));
    let dir = Vec2::new(1.0, 1.0).normalize();
    run(&mut c, scene(&world), walk(dir.x, dir.y), 60);
    for _ in 0..120 {
        let before = c.position;
        let events = c.step_in(scene(&world), walk(dir.x, dir.y));
        assert!(events.hit_wall && c.ground().is_some());
        let moved = c.position - before;
        // Triangle seams may nudge it by a fraction of a millimetre, not more.
        assert!((moved.z - 4.5 * dir.y * DT).abs() < 3e-4, "uneven slide {moved}");
        assert!(moved.x.abs() < 3e-4 && (c.position.x - 0.65).abs() < 1e-3);
    }
}

#[test]
fn still_in_corners_and_free_to_leave() {
    check_still_in_corners_and_free_to_leave(&[0.7], &[0.2]);
}

#[test]
#[ignore = "large: see docs/ai/physics.md"]
fn large_still_in_corners_and_free_to_leave() {
    check_still_in_corners_and_free_to_leave(&[0.0, 0.3, 0.7, 1.0, 2.2], &[0.0, 0.2, -0.4]);
}

fn check_still_in_corners_and_free_to_leave(turns: &[f32], offsets: &[f32]) {
    for angle in [5.0f32, 15.0, 30.0, 60.0, 90.0, 120.0, 170.0] {
        for &turn in turns {
            let half = (angle * 0.5).to_radians();
            let mut t = Vec::new();
            floor(&mut t, 25, 0.0);
            // The corner opens towards `-dir`.
            let dir = Vec2::from_angle(turn);
            wall(&mut t, Vec2::ZERO, -Vec2::from_angle(turn + half) * 20.0);
            wall(&mut t, Vec2::ZERO, -Vec2::from_angle(turn - half) * 20.0);
            let world = StaticWorld::build(&t, &[]);
            for &off in offsets {
                let start = -dir * (0.5 / half.sin()).min(15.0);
                let mut c = spawn(v(start.x, 0.0, start.y));
                settle(&mut c, scene(&world));
                let push = Vec2::from_angle(turn + off * half.min(std::f32::consts::FRAC_PI_2 - half));
                run(&mut c, scene(&world), walk(push.x, push.y), 400);
                let held = c.position;
                for _ in 0..120 {
                    let before = c.position;
                    c.step_in(scene(&world), walk(push.x, push.y));
                    assert!(c.position.distance(before) < 1e-4, "jitter at {angle} degrees: {}", c.position - before);
                }
                assert!(c.position.distance(held) < 1e-3);
                run(&mut c, scene(&world), walk(-dir.x, -dir.y), 60);
                assert!(c.position.distance(held) > 4.0, "stuck at {angle} degrees: moved {}", c.position - held);
            }
        }
    }
}

#[test]
fn jumps_out_of_a_steep_valley() {
    // Two 60 degree slopes meeting at the origin: neither can be stood on.
    let mut t = Vec::new();
    let (h, w) = (3f32.sqrt() * 0.6, 0.6);
    quad(&mut t, v(0.0, 0.0, -5.0), v(0.0, 0.0, 5.0), v(w, h, 5.0), v(w, h, -5.0));
    quad(&mut t, v(0.0, 0.0, -5.0), v(0.0, 0.0, 5.0), v(-w, h, 5.0), v(-w, h, -5.0));
    quad(&mut t, v(w, h, -5.0), v(w, h, 5.0), v(9.0, h, 5.0), v(9.0, h, -5.0));
    let world = StaticWorld::build(&t, &[]);
    let mut c = spawn(v(0.0, 1.0, 0.0));
    run(&mut c, scene(&world), walk(0.0, 0.0), 120);
    let held = c.position;
    for _ in 0..60 {
        c.step_in(scene(&world), walk(0.0, 0.0));
        assert!(c.ground().is_some(), "wedged character must count as standing");
    }
    assert!(c.position.distance(held) < 1e-4);
    run(&mut c, scene(&world), CharacterInput { jump: true, ..walk(1.0, 0.0) }, 120);
    assert!(c.position.x > w, "could not leave the valley: {}", c.position);
}

/// Jumps and waits for the landing, letting the key go after `release` steps. Height and steps in the air.
fn jump_of(c: &mut Character, scene: Scene, release: Option<u32>) -> (f32, u32) {
    let start = c.position.y;
    assert!(c.step_in(scene, CharacterInput { jump: true, ..Default::default() }).jumped);
    let (mut top, mut steps) = (c.position.y - start, 1);
    loop {
        let e = c.step_in(scene, CharacterInput { jump_released: release == Some(steps), ..Default::default() });
        steps += 1;
        top = top.max(c.position.y - start);
        if e.landed {
            return (top, steps);
        }
        assert!(steps < 200, "never landed");
    }
}

#[test]
fn jump_waits_a_moment_after_an_edge_and_before_landing() {
    let mut t = Vec::new();
    floor(&mut t, 5, 0.0);
    let world = StaticWorld::build(&t, &[]);
    let jump = CharacterInput { jump: true, ..Default::default() };
    // In the air over the edge: 6 steps (0.1 s) still jump, the seventh does not.
    for (late, works) in [(1, true), (6, true), (7, false)] {
        let mut c = spawn(Vec3::ZERO);
        settle(&mut c, scene(&world));
        c.position = v(20.0, 0.0, 0.0);
        c.step_in(scene(&world), walk(0.0, 0.0));
        assert!(c.ground().is_none());
        // That step was still taken from the ground, so it is not one of the airborne ones.
        run(&mut c, scene(&world), walk(0.0, 0.0), late - 1);
        assert_eq!(c.step_in(scene(&world), jump).jumped, works, "{late} steps after the edge");
        assert!(!c.step_in(scene(&world), jump).jumped, "a second jump in the air");
    }
    // Falling: count the steps to the ground, then press that many steps early.
    let mut c = spawn(v(0.0, 1.0, 0.0));
    let mut fall = 1;
    while !c.step_in(scene(&world), walk(0.0, 0.0)).landed {
        fall += 1;
    }
    for (early, works) in [(0, true), (5, true), (8, false)] {
        let mut c = spawn(v(0.0, 1.0, 0.0));
        run(&mut c, scene(&world), walk(0.0, 0.0), fall - early - 1);
        c.step_in(scene(&world), jump);
        let jumped = (0..early + 2).any(|_| c.step_in(scene(&world), walk(0.0, 0.0)).jumped);
        assert_eq!(jumped, works, "pressed {early} steps before landing");
    }
}

#[test]
fn eyes_move_smoothly_and_dip_on_landing() {
    let mut t = Vec::new();
    floor(&mut t, 5, 0.0);
    let world = StaticWorld::build(&t, &[]);
    let crouch = CharacterInput { crouch: true, ..Default::default() };
    let mut c = spawn(Vec3::ZERO);
    settle(&mut c, scene(&world));
    assert_eq!((c.eye_height(1.0), c.landing_dip(1.0)), (1.65, 0.0));
    c.step_in(scene(&world), crouch);
    assert!(c.eye_height(1.0) < 1.65 && c.eye_height(1.0) > 1.5);
    run(&mut c, scene(&world), crouch, 8);
    assert!((c.eye_height(1.0) - 0.85).abs() < 1e-5, "0.15 s: {}", c.eye_height(1.0));
    run(&mut c, scene(&world), walk(0.0, 0.0), 9);
    assert!((c.eye_height(1.0) - 1.65).abs() < 1e-5);

    jump_of(&mut c, scene(&world), None);
    let mut deepest = 0.0f32;
    for _ in 0..20 {
        c.step_in(scene(&world), walk(0.0, 0.0));
        deepest = deepest.max(c.landing_dip(1.0));
    }
    assert!(deepest > 0.03 && deepest <= 0.08 && c.landing_dip(1.0) == 0.0, "dip {deepest}");
}

#[test]
fn a_save_in_mid_jump_goes_on_bit_for_bit() {
    let mut t = Vec::new();
    floor(&mut t, 5, 0.0);
    let world = StaticWorld::build(&t, &[]);
    let mut c = spawn(Vec3::ZERO);
    settle(&mut c, scene(&world));
    c.step_in(scene(&world), CharacterInput { jump: true, ..Default::default() });
    run(&mut c, scene(&world), walk(1.0, 0.0), 8);
    let save = serde_json::to_string(&c.save()).unwrap();
    let mut copy = spawn(Vec3::ZERO);
    copy.read_state(&serde_json::from_str(&save).unwrap()).unwrap();
    for n in 0..60 {
        let input = CharacterInput { jump: n == 30, jump_released: n == 3, crouch: n > 40, ..walk(1.0, 0.0) };
        section_begin();
        c.step_in(scene(&world), input);
        copy.step_in(scene(&world), input);
        assert_eq!(section_end(), 0);
        assert_eq!(c.position.to_array().map(f32::to_bits), copy.position.to_array().map(f32::to_bits), "step {n}");
        assert_eq!((c.eye_height(1.0), c.landing_dip(1.0)), (copy.eye_height(1.0), copy.landing_dip(1.0)));
    }
}

#[test]
fn jump_height_gravity_and_ceiling() {
    let mut t = Vec::new();
    floor(&mut t, 5, 0.0);
    let open = StaticWorld::build(&t, &[]);
    floor(&mut t, 5, 2.2);
    let low = StaticWorld::build(&t, &[]);
    let jump = CharacterInput { jump: true, ..Default::default() };

    // One gravity both ways: v^2 / 2g = 1.274 m and 2v / g = 61 steps, minus the error of 60 Hz integration.
    let plain = CharacterConfig { jump_speed: 5.0, rise_gravity: 9.81, fall_gravity: 9.81, ..Default::default() };
    let mut c = new_character(plain, Vec3::ZERO).unwrap();
    settle(&mut c, scene(&open));
    let (top, air) = jump_of(&mut c, scene(&open), None);
    assert!((top - 1.23).abs() < 0.02 && (59..=62).contains(&air), "top {top} in {air} steps");

    // The default jump: 0.9 to 1.0 m and 0.60 to 0.70 s.
    let mut c = spawn(Vec3::ZERO);
    settle(&mut c, scene(&open));
    let (top, air) = jump_of(&mut c, scene(&open), None);
    assert!((0.9..=1.0).contains(&top) && (36..=42).contains(&air), "top {top} in {air} steps");

    // Let go early: a low hop.
    let (low_top, low_air) = jump_of(&mut c, scene(&open), Some(1));
    assert!((0.2..0.45).contains(&low_top) && low_air < air, "top {low_top} in {low_air} steps");

    let mut c = spawn(Vec3::ZERO);
    settle(&mut c, scene(&low));
    c.step_in(scene(&low), jump);
    let mut bumped = false;
    for _ in 0..60 {
        let e = c.step_in(scene(&low), walk(0.0, 0.0));
        assert!(c.position.y <= 0.4 + 1e-4, "through the ceiling");
        if e.hit_ceiling {
            bumped = true;
            assert_eq!(c.velocity.y, 0.0);
        }
    }
    assert!(bumped && c.ground().is_some());
}

#[test]
fn stands_up_only_with_room() {
    let mut t = Vec::new();
    floor(&mut t, 8, 0.0);
    // A slab 1.2 m above the floor for x > 1.
    quad(&mut t, v(1.0, 1.2, -5.0), v(1.0, 1.2, 5.0), v(7.0, 1.2, 5.0), v(7.0, 1.2, -5.0));
    let world = StaticWorld::build(&t, &[]);
    let mut c = spawn(Vec3::ZERO);
    settle(&mut c, scene(&world));
    run(&mut c, scene(&world), walk(1.0, 0.0), 60);
    assert!(c.position.x < 1.0, "walked under the slab upright");
    run(&mut c, scene(&world), CharacterInput { crouch: true, ..walk(1.0, 0.0) }, 60);
    assert!(c.position.x > 1.5 && c.is_crouching() && c.height() == 1.0);
    run(&mut c, scene(&world), walk(0.0, 0.0), 30);
    assert!(c.is_crouching(), "stood up into the slab");
    run(&mut c, scene(&world), walk(-1.0, 0.0), 120);
    assert!(!c.is_crouching() && c.position.x < 0.7);
}

#[test]
fn never_tunnels_at_50_metres_per_second() {
    check_never_tunnels_at_50_metres_per_second(150, 20);
}

#[test]
#[ignore = "large: see docs/ai/physics.md"]
fn large_never_tunnels_at_50_metres_per_second() {
    check_never_tunnels_at_50_metres_per_second(2000, 200);
}

fn check_never_tunnels_at_50_metres_per_second(falls: usize, runs: usize) {
    let mut t = Vec::new();
    floor(&mut t, 4, 0.0);
    let ground = StaticWorld::build(&t, &[]);
    let mut rng = Rng(11);
    for i in 0..falls {
        // Aim at corners, at edges, and anywhere.
        let grid = |x: f32| x.round();
        let p = rng.vec(3.0);
        let (x, z) = [(grid(p.x), grid(p.z)), (grid(p.x), p.z), (p.x, p.z)][i % 3];
        let mut c = spawn(v(x, rng.range(1.0, 8.0), z));
        for _ in 0..60 {
            c.velocity = v(0.0, if c.ground().is_some() { 0.0 } else { -50.0 }, 0.0);
            c.step_in(scene(&ground), walk(0.0, 0.0));
        }
        assert!(c.ground().is_some() && c.position.y.abs() < 1e-3, "fell through at {x} {z}: {}", c.position);
    }

    floor(&mut t, 30, 0.0);
    wall(&mut t, Vec2::new(5.0, -30.0), Vec2::new(5.0, 30.0));
    let world = StaticWorld::build(&t, &[]);
    let config = CharacterConfig { walk_speed: 50.0, ..Default::default() };
    for i in 0..runs {
        let mut c = new_character(config, v(rng.range(-8.0, 4.0), 0.0, rng.range(-5.0, 5.0))).unwrap();
        settle(&mut c, scene(&world));
        let dir = Vec2::from_angle(rng.range(-0.3, 0.3));
        c.velocity = v(dir.x, 0.0, dir.y) * 50.0;
        run(&mut c, scene(&world), CharacterInput { jump: i % 2 == 0, ..walk(dir.x, dir.y) }, 20);
        assert!((c.position.x - 4.65).abs() < 1e-3, "passed the wall: {}", c.position);
    }
}

#[test]
fn walks_off_ledges_and_lands() {
    let mut t = Vec::new();
    floor(&mut t, 10, 0.0);
    let block = Shape::cuboid(v(2.0, 1.0, 2.0)).unwrap();
    let mut top = Collider::new(3, block, Pose::at(v(0.0, 1.0, 0.0)));
    top.surface = SurfaceId(9);
    let world = StaticWorld::build(&t, &[top]);
    // The times below are those of 9.81 both ways.
    let plain = CharacterConfig { fall_gravity: 9.81, ..Default::default() };
    let mut c = new_character(plain, v(0.0, 2.0, 0.0)).unwrap();
    settle(&mut c, scene(&world));
    let g = c.ground().unwrap();
    assert_eq!((g.object, g.surface), (ObjectId::Solid(3), SurfaceId(9)));
    let mut air = 0;
    let mut landed = 0;
    for _ in 0..90 {
        landed += usize::from(c.step_in(scene(&world), walk(1.0, 0.0)).landed);
        air += usize::from(c.ground().is_none());
    }
    assert!((25..=45).contains(&air) && landed == 1 && c.position.y.abs() < 1e-3, "{air} {landed} {}", c.position);
    assert!(matches!(c.ground().unwrap().object, ObjectId::Triangle(_)));
}

#[test]
fn moving_objects_push_the_character() {
    let mut t = Vec::new();
    floor(&mut t, 10, 0.0);
    let world = StaticWorld::build(&t, &[]);
    let mut c = spawn(Vec3::ZERO);
    settle(&mut c, scene(&world));
    let mut door = [Collider::new(1, Shape::cuboid(v(0.05, 1.0, 0.5)).unwrap(), Pose::at(v(-0.5, 1.0, 0.0)))];
    for i in 0..120 {
        door[0].set_pose(Pose::at(v(-0.5 + i as f32 * 0.02, 1.0, 0.0)));
        c.step_in(Scene { world: &world, moving: &door }, walk(0.0, 0.0));
    }
    // Door centre ends at 1.88.
    assert!((c.position.x - (1.88 + 0.05 + 0.35)).abs() < 5e-3, "{}", c.position);
    assert!(c.position.y.abs() < 1e-3);
}

/// A dense closed room of tilted triangles and solids.
fn clutter() -> StaticWorld {
    let mut rng = Rng(21);
    let mut t = Vec::new();
    floor(&mut t, 10, 0.0);
    floor(&mut t, 10, 2.9);
    let c = [Vec2::new(-9.0, -9.0), Vec2::new(9.0, -9.0), Vec2::new(9.0, 9.0), Vec2::new(-9.0, 9.0)];
    for i in 0..4 {
        wall(&mut t, c[i], c[(i + 1) % 4]);
    }
    for _ in 0..150 {
        let at = v(rng.range(-8.0, 8.0), rng.range(-0.3, 1.5), rng.range(-8.0, 8.0));
        t.push(Triangle::new(at, at + rng.vec(1.2), at + rng.vec(1.2)));
    }
    let solids: Vec<_> = (0..40)
        .map(|i| {
            let p = rng.pose(8.0);
            let at = v(p.position().x, rng.range(-0.5, 1.0), p.position().z);
            Collider::new(i, rng.shape(), Pose::new(at, p.rotation()))
        })
        .collect();
    StaticWorld::build(&t, &solids)
}

/// `steps` steps of random input. Returns every state and checks the invariants on the way.
fn random_run(world: &StaticWorld, seed: u64, walk_speed: f32, steps: usize) -> (Vec<[u32; 6]>, f32) {
    let mut rng = Rng(seed);
    let config = CharacterConfig { walk_speed, ..Default::default() };
    let mut c = new_character(config, v(0.0, 0.5, 0.0)).unwrap();
    let mut track = Vec::with_capacity(steps);
    let mut input = CharacterInput::default();
    let mut travelled = 0.0;
    section_begin();
    for i in 0..steps {
        if i % 20 == 0 {
            input.walk = Vec2::from_angle(rng.range(0.0, 6.3));
            input.crouch = rng.next() % 4 == 0;
        }
        input.jump = rng.next() % 40 == 0;
        let before = c.position;
        c.step_in(scene(world), input);
        travelled += c.position.distance(before);
        let [x, y, z] = c.position.to_array().map(f32::to_bits);
        let [a, b, d] = c.velocity.to_array().map(f32::to_bits);
        track.push([x, y, z, a, b, d]);
        assert!(
            (-0.01..2.0).contains(&c.position.y) && c.position.x.abs() < 9.0 && c.position.z.abs() < 9.0,
            "escaped: {}",
            c.position
        );
        let mut o = [Overlap::NONE];
        scene(world).overlap(c.shape(), c.pose(), Filter::ALL, &mut o);
        assert!(o[0].depth < 5e-3, "step {i}: {} deep in {:?}", o[0].depth, o[0].object);
    }
    assert_eq!(section_end(), 0, "a step allocated");
    (track, travelled)
}

fn check_identical(steps: usize) {
    let (a, b) = (clutter(), clutter());
    for (seed, speed) in [(0, 4.5), (1, 4.5), (2, 50.0)] {
        let (first, travelled) = random_run(&a, seed, speed, steps);
        assert!(first == random_run(&b, seed, speed, steps).0, "runs differ");
        assert!(travelled > 0.02 * steps as f32, "got stuck: {travelled} m in {steps} steps");
    }
}

#[test]
fn steps_are_bit_identical() {
    check_identical(500);
}

#[test]
#[ignore = "large: see docs/ai/physics.md"]
fn large_steps_are_bit_identical() {
    check_identical(10_000);
}

#[test]
fn config_is_validated() {
    let bad = |c: CharacterConfig| new_character(c, Vec3::ZERO).unwrap_err().info.code;
    let d = CharacterConfig::default();
    assert_eq!(bad(CharacterConfig { crouch_height: 0.5, ..d }), "E0502");
    assert_eq!(bad(CharacterConfig { crouch_height: 2.5, ..d }), "E0502");
    assert_eq!(bad(CharacterConfig { gravity: f32::NAN, ..d }), "E0502");
    assert_eq!(bad(CharacterConfig { slope_limit: Radians::from_degrees(95.0), ..d }), "E0502");
    assert_eq!(bad(CharacterConfig { radius: 0.0, ..d }), "E0500");
    assert!(new_character(d, Vec3::splat(f32::INFINITY)).is_err());
    // Bad input does not spread.
    let mut c = new_character(d, Vec3::ZERO).unwrap();
    c.step_in(scene(&StaticWorld::default()), walk(f32::NAN, 0.0));
    assert!(c.position.is_finite());
}
