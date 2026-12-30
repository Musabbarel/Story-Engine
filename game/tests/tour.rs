//! Writes the recorded inputs that `test-dunyasi --headless --input` replays, for pictures and
//! measurements: `cargo test -p story-engine-game --test tour -- --ignored`. Files go to target/test-dunyasi/.

mod common;

use common::Driver;
use glam::{Vec3, vec3};
use story_engine::core::input::{Key, Recorder};

fn save(d: &Driver, name: &str) {
    let dir = common::root().join("../target/test-dunyasi");
    std::fs::create_dir_all(&dir).unwrap();
    let mut recorder = Recorder::new(d.inputs.len());
    d.inputs.iter().for_each(|&i| {
        recorder.record(i);
    });
    recorder.save(&dir.join(format!("{name}.rec")), d.game.action_map()).unwrap();
    println!("{name}: {} steps", d.inputs.len());
}

fn take(d: &mut Driver, stand: (f32, f32), at: Vec3) {
    d.go(stand.0, stand.1);
    d.look_at(at);
    d.wait(2);
    d.tap(Key::KeyE);
    d.wait(60);
}

fn scene(name: &str, play: impl FnOnce(&mut Driver)) {
    let mut d = Driver::new();
    d.wait(2);
    play(&mut d);
    save(&d, name);
}

const PISTOL: ((f32, f32), Vec3) = ((1.55, -1.7), vec3(1.55, 0.97, -3.0));
const SWORD: ((f32, f32), Vec3) = ((4.0, -0.5), vec3(4.0, 0.32, -2.0));

#[test]
#[ignore = "writes files for test-dunyasi, not a check"]
fn write_recordings() {
    scene("start", |d| d.wait(30));
    scene("ramps", |d| {
        d.go(-8.0, -1.0);
        d.go(-15.0, -1.0);
        d.look_at(vec3(-10.0, 0.0, -10.0));
        d.wait(10);
    });
    scene("door", |d| {
        d.go(-10.0, -1.4);
        d.look_at(vec3(-10.0, 1.2, -3.0));
        d.wait(2);
        d.tap(Key::KeyE);
        d.wait(120);
        d.go(-9.2, 0.0);
        d.look_at(vec3(-10.2, 1.0, -3.5));
        d.wait(10);
    });
    scene("aim", |d| {
        take(d, PISTOL.0, PISTOL.1);
        d.go(8.0, -1.5);
        d.look_at(vec3(10.0, 1.5, -12.0));
        d.wait(30);
    });
    scene("shot", |d| {
        take(d, PISTOL.0, PISTOL.1);
        d.go(8.0, -1.5);
        d.look_at(vec3(10.0, 1.5, -12.0));
        d.wait(30);
        d.click();
    });
    scene("glass", |d| {
        take(d, PISTOL.0, PISTOL.1);
        d.go(2.0, 0.0);
        d.go(6.0, -1.8);
        d.look_at(vec3(6.0, 1.0, -5.0));
        d.wait(20);
        d.click();
        d.wait(14);
    });
    scene("brick", |d| {
        take(d, SWORD.0, SWORD.1);
        d.go(9.0, -1.0);
        d.go(14.0, -3.8);
        d.look_at(vec3(14.0, 1.0, -5.0));
        d.click();
        d.wait(75);
    });
    scene("sword", |d| {
        take(d, SWORD.0, SWORD.1);
        d.go(3.0, 3.0);
        d.look_at(vec3(-3.0, 1.2, 8.0));
        d.wait(30);
    });
    scene("swing", |d| {
        take(d, SWORD.0, SWORD.1);
        d.go(3.0, 3.0);
        d.look_at(vec3(-3.0, 1.2, 8.0));
        d.wait(30);
        d.click();
        d.wait(13);
    });
    scene("guard", |d| {
        d.go(10.0, 9.4);
        d.look_at(vec3(10.0, 1.4, 11.0));
        d.wait(2);
        d.tap(Key::KeyE);
        d.wait(60);
    });
    scene("choices", |d| {
        d.go(10.0, 9.4);
        d.look_at(vec3(10.0, 1.4, 11.0));
        d.wait(2);
        d.tap(Key::KeyE);
        d.wait(260);
    });
    scene("walker", |d| {
        d.go(5.0, 3.0);
        d.wait(200);
        let walker = d.game.world().npcs.id("npc_walker").unwrap();
        let at = d.game.world().npcs.position(walker);
        d.go(at.x - 1.0, at.z - 2.8);
        let at = d.game.world().npcs.position(walker);
        d.look_at(at + Vec3::Y);
    });
    scene("pause", |d| {
        d.wait(30);
        // No step after the press: one would close the menu again.
        d.key(Key::Escape, true);
        d.step();
    });
    // A walk through the whole world, at least 60 s: steps, ramps, door, pistol, targets, the three
    // breaking things, the sword, crates, the guard, the walker, the checkpoint.
    scene("walk", |d| {
        d.go(0.0, 2.0);
        d.go(-15.0, 2.0);
        d.go(-15.0, -6.0);
        d.go(-15.0, -10.5);
        d.look_at(vec3(0.0, 1.0, -8.0));
        d.wait(30);
        d.go(-15.0, -6.0);
        d.go(-5.0, -6.0);
        d.walk(-5.0, -11.0, 90);
        d.go(-5.0, 0.0);
        d.go(-10.0, -1.4);
        d.look_at(vec3(-10.0, 1.2, -3.0));
        d.tap(Key::KeyE);
        d.wait(100);
        d.go(-10.0, -5.0);
        d.go(-10.0, -1.4);
        take(d, PISTOL.0, PISTOL.1);
        d.go(2.0, 0.0);
        d.go(6.0, -1.0);
        d.look_at(vec3(6.0, 1.0, -5.0));
        d.click();
        d.wait(60);
        for height in [1.5, 1.6, 1.4] {
            d.look_at(vec3(6.0, height, -9.0));
            d.click();
            d.wait(30);
        }
        take(d, SWORD.0, SWORD.1);
        d.go(10.0, -3.6);
        for _ in 0..3 {
            d.look_at(vec3(10.0, 0.45, -5.0));
            d.click();
            d.wait(45);
        }
        d.go(12.0, -3.0);
        d.go(14.0, -3.8);
        for _ in 0..3 {
            d.look_at(vec3(14.0, 1.0, -5.0));
            d.click();
            d.wait(45);
        }
        d.go(14.0, 0.0);
        d.go(0.0, 1.0);
        d.go(-7.0, 5.6);
        d.walk(-7.0, 2.0, 90);
        d.go(-9.0, 9.0);
        d.look_at(vec3(-11.0, 1.0, 15.0));
        d.wait(30);
        d.go(0.0, 9.0);
        d.go(10.0, 9.4);
        d.look_at(vec3(10.0, 1.4, 11.0));
        d.tap(Key::KeyE);
        for _ in 0..1500 {
            if d.game.world().choices > 0 {
                d.tap(Key::Digit1);
            }
            d.step();
            if d.game.world().story.idle() {
                break;
            }
        }
        d.go(5.0, 7.0);
        d.look_at(vec3(14.0, 1.0, 15.0));
        while d.inputs.len() < 3600 {
            d.wait(1);
        }
    });
}
