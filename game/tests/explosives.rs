//! Grenades and barrels in the test world, by input only.

mod common;

use common::*;
use glam::{Vec3, vec3};
use story_engine::combat::Charge;
use story_engine::core::input::{Key, MouseButton, RawEvent, Recorder};
use story_engine::core::measure::{self, CountingAlloc};
use story_engine::fps::Toss;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const GRENADE: usize = 3;

fn take(d: &mut Driver, stand: (f32, f32), at: Vec3) {
    d.go(stand.0, stand.1);
    d.look_at(at);
    d.wait(2);
    d.tap(Key::KeyE);
    d.wait(60);
}

fn grenades(d: &mut Driver) {
    take(d, (2.95, -1.7), vec3(2.95, 0.95, -3.0));
    let w = &d.game.stage;
    assert_eq!((w.current, w.stock[0]), (Some(GRENADE), 5), "no grenades in hand");
}

fn fire(d: &mut Driver, down: bool) {
    d.mouse(RawEvent::Mouse { button: MouseButton::Left, down });
}

/// Draws back, lets go and waits until the grenade has left the hand.
fn throw(d: &mut Driver) {
    let before = d.game.stage.stock[0];
    fire(d, true);
    d.wait(20);
    fire(d, false);
    for _ in 0..30 {
        if d.game.stage.stock[0] < before {
            return;
        }
        d.step();
    }
    panic!("never left the hand: {:?}", d.game.stage.toss);
}

/// The thrown grenade: position and velocity.
fn flying(d: &Driver) -> Option<(Vec3, Vec3)> {
    let w = &d.game.stage;
    let grenade = w.explosives.set().id("grenade").unwrap();
    let thrown = |(_, c): (_, &Charge)| c.body.filter(|_| c.kind == grenade);
    let body = w.bodies.get(w.explosives.iter().find_map(thrown)?)?;
    Some((body.center(), body.velocity()))
}

fn barrels(d: &Driver) -> Vec<bool> {
    let w = &d.game.stage;
    w.props
        .iter()
        .filter(|p| p.name.starts_with("barrel_"))
        .map(|p| p.prop.body.is_some_and(|h| w.bodies.get(h).is_some()))
        .collect()
}

/// Takes the pistol and shoots barrel_01 from the open side of the row.
fn shoot_the_row(d: &mut Driver) {
    take(d, (1.55, -1.7), vec3(1.55, 0.97, -3.0));
    d.go(7.8, -1.8);
    d.look_at(vec3(8.95, 0.5, -6.15));
    d.click();
}

#[test]
fn a_grenade_waits_for_the_throw_bounces_and_goes_off() {
    let mut d = Driver::new();
    grenades(&mut d);
    d.go(0.0, 3.0);
    d.look_at(vec3(-2.0, 1.6, 12.0));
    // Drawn back far longer than the fuse: nothing happens in the hand.
    fire(&mut d, true);
    d.wait(300);
    let w = &d.game.stage;
    assert!(matches!(w.toss, Toss::Drawn(_)) && w.booms.is_empty() && w.stock[0] == 5, "{:?}", w.toss);
    fire(&mut d, false);
    d.wait(20);
    assert_eq!(d.game.stage.stock[0], 4);
    let (mut bounced, mut falling, mut flight) = (false, false, 0);
    while let Some((at, velocity)) = flying(&d) {
        assert!(at.y > -0.05 && at.x.abs() < 20.0 && at.z.abs() < 20.0, "left the yard: {at}");
        bounced |= falling && velocity.y > 0.5;
        falling = velocity.y < -2.0 || (falling && velocity.y <= 0.5);
        flight += 1;
        assert!(flight < 200, "no blast");
        d.step();
    }
    assert!(bounced, "no bounce");
    // 2.5 s from the release.
    assert!((135..=150).contains(&flight), "{flight}");
    assert_eq!(d.game.stage.booms.len(), 1);
    assert!(d.game.stage.booms.flashes(d.game.stage.steps).next().is_some());
}

#[test]
fn a_throw_into_a_wall_from_close_up_stays_on_this_side() {
    let mut d = Driver::new();
    grenades(&mut d);
    // The brick wall's near face is at z = -4.85.
    d.go(14.0, -2.0);
    d.walk(14.0, -5.0, 120);
    assert!(d.feet().z < -4.4, "not at the wall: {}", d.feet());
    d.look_at(vec3(14.0, 1.0, -6.0));
    throw(&mut d);
    for _ in 0..90 {
        let (at, _) = flying(&d).expect("still flying");
        assert!(at.z > -4.95, "through the wall: {at}");
        d.step();
    }
}

#[test]
fn a_shot_barrel_sets_off_the_row_and_the_screen_saves_the_fourth() {
    let mut d = Driver::new();
    assert_eq!(barrels(&d), [true; 4]);
    shoot_the_row(&mut d);
    d.wait(30);
    assert_eq!(barrels(&d), [false, false, false, true]);
    let w = &d.game.stage;
    assert_eq!(w.explosives.stats(), Default::default());
    let broken: Vec<u32> = (0..3).map(|i| w.fractures.detached(i)).collect();
    assert!(broken[0] != 0 && broken[1] != 0, "glass and box: {broken:?}");
    d.wait(200);
    assert_eq!(barrels(&d), [false, false, false, true]);
}

/// Lobs one grenade nearly straight up from (x, z) towards -Z and returns the player's largest speed
/// until it has gone off, with where it did.
fn lob(d: &mut Driver, x: f32, z: f32) -> (f32, Vec3) {
    d.go(x, z);
    d.look_at(vec3(x, 1.65 + 8.0, z - 0.75));
    d.wait(2);
    throw(d);
    let mut speed: f32 = 0.0;
    for _ in 0..240 {
        d.step();
        speed = speed.max(d.game.stage.walker.player.velocity.length());
        if let Some(b) = d.game.stage.booms.last() {
            let at = b.position;
            d.step();
            return (speed.max(d.game.stage.walker.player.velocity.length()), at);
        }
    }
    panic!("no blast");
}

#[test]
fn a_wall_between_protects_the_player() {
    let mut open = Driver::new();
    grenades(&mut open);
    let (pushed, at) = lob(&mut open, 0.0, 6.0);
    assert!(pushed > 0.3, "no push in the open: {pushed}, blast at {at}, player {}", open.feet());

    let mut covered = Driver::new();
    grenades(&mut covered);
    // The house wall beside the door, 3 m high; its near face is at z = -2.85.
    covered.go(-7.8, 0.0);
    let (pushed, at) = lob(&mut covered, -7.8, -2.3);
    assert!(at.z < -3.2 && at.distance(covered.feet()) < 5.0, "not behind the wall and in reach: {at}");
    assert!(pushed < 0.05, "pushed through the wall: {pushed}");
}

#[test]
fn the_stack_empties_and_reset_restores_it() {
    let mut d = Driver::new();
    grenades(&mut d);
    d.go(0.0, 8.0);
    d.look_at(vec3(0.0, 4.0, 18.0));
    for left in (0..5).rev() {
        throw(&mut d);
        assert_eq!(d.game.stage.stock[0], left);
        d.wait(30);
    }
    d.wait(200);
    let w = &d.game.stage;
    assert_eq!((w.current, w.owned[GRENADE], w.explosives.iter().count()), (None, false, 4));
    d.tap(Key::Digit4);
    assert_eq!(d.game.stage.wanted, None);
    d.tap(Key::F5);
    let w = &d.game.stage;
    assert!(w.stock[0] == 5 && w.items[GRENADE].body.is_some() && !w.owned[GRENADE]);
}

#[test]
fn switching_away_keeps_the_grenade_and_dropping_keeps_the_count() {
    let mut d = Driver::new();
    grenades(&mut d);
    fire(&mut d, true);
    d.wait(10);
    d.tap(Key::KeyG);
    fire(&mut d, false);
    d.wait(30);
    let w = &d.game.stage;
    assert_eq!((w.stock[0], w.toss, w.explosives.iter().count()), (5, Toss::Ready, 4));
    assert!(w.items[GRENADE].body.is_some() && !w.owned[GRENADE]);
}

#[test]
fn equal_input_gives_equal_blasts_without_allocating() {
    let run = || {
        let mut d = Driver::new();
        shoot_the_row(&mut d);
        let mut most = 0;
        for _ in 0..180 {
            let input = Default::default();
            measure::section_begin();
            d.game.step(&input);
            most = most.max(measure::section_end());
        }
        assert_eq!(most, 0);
        snapshot(&mut d.game)
    };
    assert!(run() == run());
}

#[test]
#[ignore = "writes a file for test-dunyasi, not a check"]
fn write_recording() {
    let mut d = Driver::new();
    grenades(&mut d);
    d.go(5.0, -1.0);
    for at in [vec3(6.0, 0.0, -4.0), vec3(3.0, 2.0, 8.0), vec3(-6.0, 1.0, 4.0)] {
        d.look_at(at);
        throw(&mut d);
        d.wait(40);
    }
    d.wait(120);
    shoot_the_row(&mut d);
    // Where the barrels blow, for `--screenshot --at`.
    println!("barrels shot at step {}", d.inputs.len());
    d.look_at(vec3(10.5, 1.0, -6.0));
    d.wait(240);
    assert_eq!(barrels(&d)[..3], [false; 3]);
    let dir = common::root().join("../target/test-dunyasi");
    std::fs::create_dir_all(&dir).unwrap();
    let mut recorder = Recorder::new(d.inputs.len());
    d.inputs.iter().for_each(|&i| {
        recorder.record(i);
    });
    recorder.save(&dir.join("explosives.rec"), d.game.action_map()).unwrap();
    println!("explosives: {} steps", d.inputs.len());
}
