//! The test world played through `Game::step`, headless.

mod common;

use common::Driver;
use glam::{Quat, Vec3, vec3};
use story_engine::anim::Palette;
use story_engine::combat::WeaponState;
use story_engine::core::input::Key;
use story_engine::core::measure::{self, CountingAlloc};
use story_engine_game::{Draw, ITEMS, SOUNDS};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[test]
fn people_stand_at_the_level_spawns() {
    let d = Driver::new();
    let (level, npcs) = (d.game.level(), &d.game.world().npcs);
    for name in ["npc_guard", "npc_walker"] {
        let spawn = level.volumes.iter().find(|v| level.name(v.name) == name).unwrap();
        assert_eq!(npcs.position(npcs.id(name).unwrap()), Vec3::from(spawn.min), "{name}");
    }
}

#[test]
fn walks_the_steps_stops_at_the_steep_ramp_and_opens_the_door() {
    let mut d = Driver::new();
    d.go(0.0, 2.0);
    d.go(-15.0, 2.0);
    d.go(-15.0, -6.0);
    assert!(d.feet().y < 0.05);
    d.go(-15.0, -10.5);
    assert!(d.feet().y > 0.5, "not up the steps: {}", d.feet());

    d.go(-15.0, -6.0);
    d.go(-5.0, -6.0);
    assert!(!d.walk(-5.0, -11.0, 240), "walked up the 55 degree ramp");
    assert!(d.feet().y < 0.6, "on the ramp: {}", d.feet());

    // Jump leaves the ground.
    d.go(-5.0, 0.0);
    let ground = d.feet().y;
    // Held: a tap is only a low hop.
    d.key(Key::Space, true);
    d.wait(16);
    d.key(Key::Space, false);
    assert!(d.feet().y > ground + 0.5);
    d.wait(60);

    d.go(-10.0, -1.6);
    assert!(!d.walk(-10.0, -5.0, 120), "walked through the closed door");
    d.go(-10.0, -1.4);
    d.look_at(vec3(-10.0, 1.2, -3.0));
    assert!(d.game.world().prompt.is_some(), "no door prompt");
    d.tap(Key::KeyE);
    d.wait(120);
    d.go(-10.0, -5.0);
}

#[test]
fn takes_the_pistol_breaks_the_glass_and_hits_a_target() {
    let mut d = Driver::new();
    d.go(1.55, -1.7);
    d.look_at(vec3(1.55, 0.97, -3.0));
    d.wait(2);
    d.tap(Key::KeyE);
    d.wait(30);
    assert_eq!(d.game.world().current, Some(0), "no pistol in hand");

    d.go(2.0, 0.0);
    d.go(6.0, -1.0);
    assert_eq!(d.game.world().fractures.detached(0), 0);
    d.look_at(vec3(6.0, 1.0, -5.0));
    d.click();
    d.wait(3);
    assert!(d.game.world().sounds.iter().any(|s| SOUNDS[usize::from(s.0)] == "glass"), "no glass sound");
    let dust = d.game.particles(1.0);
    assert!(dust.alpha.len() + dust.additive.len() > 50, "no dust");
    d.wait(27);
    let world = d.game.world();
    let broken: Vec<u32> = (0..3).map(|i| world.fractures.detached(i)).collect();
    assert_eq!(broken.iter().filter(|&&b| b != 0).count(), 1, "only the glass breaks: {broken:?}");
    assert_eq!(world.weapons[0].ammo(), 11);
    let mut pieces = 0;
    d.game.objects(1.0, |what, _| pieces += u32::from(matches!(what, Draw::Piece(_))));
    assert!(pieces > 0);

    // Through the gap left by the glass, above its frame.
    for height in [1.5, 1.6, 1.4] {
        d.look_at(vec3(6.0, height, -9.0));
        d.click();
        d.wait(30);
    }
    assert!(d.game.world().targets[0].hits > 0, "target_01 not hit");

    // Drop and take back.
    d.tap(Key::KeyG);
    d.wait(60);
    assert!(!d.game.world().owned[0]);
    let body = d.game.world().items[0].body.expect("dropped pistol is in the world");
    let at = d.game.world().bodies.get(body).unwrap().center();
    assert!(at.y < 0.5, "it fell: {at}");
    d.look_at(at);
    d.tap(Key::KeyE);
    d.wait(30);
    assert!(d.game.world().owned[0], "not picked up again");
}

#[test]
fn the_muzzle_flash_stays_on_the_barrel_while_walking() {
    let mut d = Driver::new();
    d.go(1.55, -1.7);
    d.look_at(vec3(1.55, 0.97, -3.0));
    d.wait(2);
    d.tap(Key::KeyE);
    d.wait(30);
    d.key(Key::KeyS, true);
    d.click();
    let mut palette = Palette::default();
    let mut flash = Vec::new();
    for _ in 0..3 {
        let held = d.game.hands(1.0, &mut palette).1.expect("the pistol is held").1;
        flash.clear();
        d.game.muzzle_flash(1.0, held, &mut flash);
        assert!(!flash.is_empty(), "no flash");
        let muzzle = held.transform_point3(vec3(0.0, 0.05, -0.185));
        for i in &flash {
            // Sparks fly at most 2 m/s for 0.15 s.
            assert!(Vec3::from(i.position).distance(muzzle) < 0.35, "{:?} far from {muzzle}", i.position);
        }
        d.wait(1);
    }
}

#[test]
fn nothing_hangs_in_the_air_after_several_shots_at_the_glass() {
    let mut d = Driver::new();
    d.go(1.55, -1.7);
    d.look_at(vec3(1.55, 0.97, -3.0));
    d.wait(2);
    d.tap(Key::KeyE);
    d.wait(30);
    d.go(2.0, 0.0);
    d.go(6.0, -1.0);
    for (x, y) in [(6.1, 1.6), (5.87, 0.35), (5.77, 1.45), (5.85, 1.2), (6.0, 1.0), (6.25, 1.1), (6.0, 0.7)] {
        d.look_at(vec3(x, y, -5.0));
        d.click();
        d.wait(40);
    }
    d.wait(240);
    let (level, world) = (d.game.level(), d.game.world());
    let glass = level.breakables.iter().position(|b| b.material == 1 && world.fractures.detached(0) != 0).unwrap();
    assert_eq!(glass, 0, "the pane is the first breakable");
    let pieces = &level.pieces[level.breakables[0].first_piece as usize..][..level.breakables[0].pieces as usize];
    let saved = serde_json::to_value(world.fractures.save(&world.bodies)).unwrap();
    let mut loose = 0;
    for (i, (piece, now)) in pieces.iter().zip(saved[0]["pieces"].as_array().unwrap()).enumerate() {
        if now[0] == "Attached" || now[0] == "Gone" {
            continue;
        }
        let at: [f32; 3] = serde_json::from_value(now[1][0].clone()).unwrap();
        let turn: [f32; 4] = serde_json::from_value(now[1][1].clone()).unwrap();
        let center = Vec3::from(at) + Quat::from_array(turn) * Vec3::from(piece.center);
        assert!(center.y < 0.4, "piece {i} hangs at {center}: {}", now[0]);
        loose += 1;
    }
    assert!(loose > 5, "only {loose} pieces came loose");
}

#[test]
fn takes_sword_and_cup_and_breaks_the_box_with_the_sword() {
    let mut d = Driver::new();
    d.go(2.5, -1.7);
    d.look_at(vec3(2.5, 0.97, -3.0));
    d.wait(2);
    d.tap(Key::KeyE);
    d.wait(30);
    assert_eq!(d.game.world().current, Some(2), "no cup: {:?}", ITEMS);
    d.click();
    d.wait(60);
    assert_eq!(d.game.world().weapons[2].ammo(), 2);

    d.go(4.0, -0.5);
    d.look_at(vec3(4.0, 0.32, -2.0));
    d.wait(2);
    d.tap(Key::KeyE);
    d.wait(60);
    assert_eq!(d.game.world().current, Some(1), "no sword");

    d.go(10.0, -3.6);
    let before = d.game.world().fractures.detached(1);
    for _ in 0..4 {
        d.look_at(vec3(10.0, 0.45, -5.0));
        d.click();
        d.wait(45);
    }
    let w = d.game.world();
    let after = w.fractures.detached(1);
    let state = (d.feet(), w.current, w.weapons[1].state(), w.weapons[2].state());
    assert!(before == 0 && after != 0, "wooden box: {before} then {after}, {state:?}");
}

#[test]
fn the_wheel_goes_round_the_owned_items_only() {
    let mut d = Driver::new();
    d.wheel(-1.0);
    assert_eq!(d.game.world().wanted, None, "nothing owned");
    // The pistol (slot 0) and the cup (slot 2): the sword's slot stays empty.
    for x in [1.55, 2.5] {
        d.go(x, -1.7);
        d.look_at(vec3(x, 0.97, -3.0));
        d.wait(2);
        d.tap(Key::KeyE);
        d.wait(60);
    }
    assert_eq!((d.game.world().current, d.game.world().owned), (Some(2), [true, false, true, false]));
    for (notches, item) in [(-1.0, 0), (-1.0, 2), (1.0, 0), (1.0, 2)] {
        d.wheel(notches);
        d.wait(90);
        assert_eq!(d.game.world().current, Some(item), "after {notches}");
    }
    // Faster than draw and holster: the hands end up with the last one asked for, holstering the others.
    for n in 0..9 {
        d.wheel(-1.0);
        let drawn = d.game.world().weapons.iter().filter(|w| w.state() != WeaponState::Holstered).count();
        assert!(drawn <= 1, "two items out after notch {n}");
    }
    d.wait(90);
    let w = d.game.world();
    assert_eq!((w.current, w.wanted), (Some(0), Some(0)));
    assert_eq!(w.weapons[0].state(), WeaponState::Idle);
}

#[test]
fn only_a_crouched_player_gets_through_the_low_passage() {
    let mut d = Driver::new();
    d.go(-10.0, 3.5);
    d.go(-13.0, 3.5);
    assert!(!d.walk(-13.0, 8.5, 200), "walked through upright: {}", d.feet());
    assert!(d.feet().z < 5.0, "{}", d.feet());
    d.key(Key::ControlLeft, true);
    d.walk(-13.0, 6.0, 300);
    d.key(Key::ControlLeft, false);
    d.wait(30);
    let player = &d.game.world().walker.player;
    assert!(player.is_crouching() && (d.feet().z - 6.0).abs() < 0.3, "stood up under the beam: {}", d.feet());
    assert!((d.game.world().eye().y - d.feet().y - 0.85).abs() < 1e-4);
    d.go(-13.0, 8.5);
    d.wait(15);
    assert!(!d.game.world().walker.player.is_crouching(), "still down outside");
}

#[test]
fn breaks_the_brick_wall_with_the_sword() {
    let mut d = Driver::new();
    d.go(4.0, -0.5);
    d.look_at(vec3(4.0, 0.32, -2.0));
    d.wait(2);
    d.tap(Key::KeyE);
    d.wait(60);
    d.go(9.0, -1.0);
    d.go(14.0, -3.8);
    for _ in 0..4 {
        d.look_at(vec3(14.0, 1.0, -5.0));
        d.click();
        d.wait(45);
    }
    assert!(d.game.world().fractures.detached(2) != 0, "the wall is whole");
}

fn crate_at(d: &Driver, i: usize) -> Vec3 {
    let w = d.game.world();
    w.bodies.get(w.crates[i].body.unwrap()).unwrap().center()
}

#[test]
fn pushes_and_carries_a_crate() {
    let mut d = Driver::new();
    d.go(-7.0, 5.6);
    let before = crate_at(&d, 6);
    d.walk(-7.0, 2.0, 90);
    let after = crate_at(&d, 6);
    assert!(before.z - after.z > 0.3, "not pushed: {before} to {after}");

    d.look_at(after);
    d.tap(Key::KeyE);
    assert_eq!(d.game.world().carried, Some(6), "not picked up");
    d.wait(60);
    assert!(crate_at(&d, 6).y > 0.8, "not carried: {}", crate_at(&d, 6));
    d.tap(Key::KeyE);
    assert_eq!(d.game.world().carried, None);
    d.wait(90);
    assert!(crate_at(&d, 6).y < 0.5);
}

#[test]
fn talks_to_the_guard_to_the_end_and_the_walker_walks() {
    let mut d = Driver::new();
    let walker = d.game.world().npcs.id("npc_walker").unwrap();
    let start = d.game.world().npcs.position(walker);
    d.go(10.0, 9.4);
    d.look_at(vec3(10.0, 1.3, 11.0));
    d.wait(2);
    d.tap(Key::KeyE);
    assert!(!d.game.world().story.idle(), "no dialogue");
    let mut answered = 0;
    let mut subtitles = 0;
    for _ in 0..3000 {
        if d.game.world().choices > 0 {
            // The wheel moves the focus around the choices; `use` takes the one it stands on.
            let count = d.game.world().choices;
            let items = d.game.world().wanted;
            d.wheel(-1.0);
            assert_eq!(d.game.world().choice_focus, 1 % count);
            d.wheel(1.0);
            assert_eq!((d.game.world().choice_focus, d.game.world().wanted), (0, items));
            d.tap(Key::KeyE);
            answered += 1;
        }
        d.step();
        subtitles += u32::from(d.game.world().story.subtitle().is_some());
        if d.game.world().story.idle() {
            break;
        }
    }
    assert_eq!(answered, 2);
    assert!(subtitles > 60 && d.game.world().story.idle());
    assert!(d.game.world().npcs.position(walker).distance(start) > 3.0, "the walker stands still");
}

#[test]
fn checkpoint_saves_and_reset_starts_over() {
    let mut d = Driver::with_saves("checkpoint");
    let fresh = Driver::new().game.snapshot();
    assert_eq!(d.game.snapshot(), fresh);
    d.go(0.0, 9.0);
    assert_eq!(d.game.world().checkpoints, 1);
    assert_eq!(d.game.world().notice.0, "hud.saved");
    let saved_at = d.feet();
    d.go(-5.0, 9.0);
    d.tap(Key::F9);
    assert!(d.feet().distance(saved_at) < 1.6, "not back at the checkpoint: {}", d.feet());
    assert_eq!(d.game.world().notice.0, "hud.loaded");

    d.key(Key::F5, true);
    d.step();
    d.key(Key::F5, false);
    assert_eq!(d.game.snapshot(), fresh);
}

/// Walk, take the pistol, shoot the glass, push a crate, pass the checkpoint.
fn play(d: &mut Driver, load_after_checkpoint: bool) {
    d.go(1.55, -1.7);
    d.look_at(vec3(1.55, 0.97, -3.0));
    d.wait(2);
    d.tap(Key::KeyE);
    d.wait(30);
    d.go(2.0, 0.0);
    d.go(6.0, -1.0);
    d.look_at(vec3(6.0, 1.0, -5.0));
    d.click();
    d.wait(10);
    d.walk_until(0.0, 9.0, 900, |g| g.world().checkpoints > 0);
    assert!(d.game.world().checkpoints > 0);
    if load_after_checkpoint {
        let before = d.game.snapshot();
        let steps = d.game.world().steps;
        assert!(d.game.load_checkpoint());
        // The walk took one more step after the checkpoint: the save is from before it.
        assert_eq!(d.game.world().steps + 1, steps);
        d.game.step(&d.inputs[d.inputs.len() - 1]);
        assert_eq!(d.game.world().steps, steps);
        for (x, y) in before.lines().zip(d.game.snapshot().lines()) {
            assert!(x == y, "load differs:\n{:.300}\n{:.300}", x, y);
        }
    }
    d.go(-7.0, 5.6);
    d.walk(-7.0, 2.0, 90);
    d.wait(60);
}

#[test]
fn same_input_same_state_and_a_load_changes_nothing() {
    let mut a = Driver::with_saves("run-a");
    play(&mut a, false);
    let mut b = Driver::new();
    for input in &a.inputs {
        b.game.step(input);
    }
    let state = a.game.snapshot();
    assert!(state.len() > 4000);
    assert!(state == b.game.snapshot(), "two runs of one input differ");

    let mut c = Driver::with_saves("run-c");
    play(&mut c, true);
    assert!(state == c.game.snapshot(), "save, load and continue differs from not saving");
}

#[test]
fn steady_state_allocates_nothing() {
    let mut d = Driver::new();
    d.go(1.55, -1.7);
    d.look_at(vec3(1.55, 0.97, -3.0));
    d.wait(2);
    d.tap(Key::KeyE);
    d.wait(30);
    d.go(2.0, 0.0);
    d.go(6.0, -1.0);
    d.look_at(vec3(6.0, 1.0, -5.0));
    d.wait(300);
    d.game.draw_ui(60);
    let audio = &mut story_engine::audio::Audio::offline(48_000);
    let bank = story_engine_game::SoundBank::new(audio);
    d.game.sounds(audio, &bank);

    // Shooting, breaking, walking and drawing, with no input record of the test itself.
    let mut input = story_engine::core::input::InputSampler::new(d.game.action_map().clone());
    let mut worst = (0, 0);
    for n in 0..600u32 {
        use story_engine::core::input::{MouseButton, RawEvent};
        input.apply(RawEvent::Mouse { button: MouseButton::Left, down: n % 40 == 0 });
        input.apply(RawEvent::Key { key: Key::KeyW, down: n > 200 });
        input.apply(RawEvent::MouseMotion { dx: if n > 200 { 3.0 } else { 0.0 }, dy: 0.0 });
        let step = input.sample();
        measure::section_begin();
        d.game.step(&step);
        let in_step = measure::section_end();
        measure::section_begin();
        d.game.sounds(audio, &bank);
        d.game.draw_ui(60);
        d.game.objects(0.5, |_, _| {});
        d.game.characters(0.5, |_, _, _, _| {});
        d.game.particles(0.5);
        let around = measure::section_end();
        if in_step + around > worst.0 + worst.1 {
            worst = (in_step, around);
        }
    }
    let ui = d.game.draw_ui(60);
    ui.check().expect("the HUD fits");
    let missing: String = ui.font.missing().collect();
    assert!(missing.is_empty(), "no glyph for {missing}");
    assert!(ui.vertices().len() > 400);
    assert_eq!(worst, (0, 0), "allocations in one step, and in one frame's reads");
}

#[test]
fn every_hud_string_is_in_the_language_table() {
    let text = std::fs::read_to_string(common::root().join("data/story/lang/tr.ron")).unwrap();
    let keys = ["move", "run", "jump", "crouch", "use", "fire", "reload", "drop", "slot", "wheel", "load", "reset"];
    let keys = keys.iter().flat_map(|k| [format!("keys.{k}"), format!("keys.{k}.key")]);
    for key in
        keys.chain(["keys.title", "hud.saved", "hud.loaded", "hud.save_failed", "hud.load_failed"].map(String::from))
    {
        assert!(text.contains(&format!("\"{key}\":")), "tr.ron lacks {key}");
    }
}

#[test]
fn shooting_the_walker_kills_and_a_second_press_reloads() {
    let mut d = Driver::new();
    d.go(1.55, -1.7);
    d.look_at(vec3(1.55, 0.97, -3.0));
    d.wait(2);
    d.tap(Key::KeyE);
    d.wait(30);
    d.go(2.0, 5.0);
    let walker = d.game.world().npcs.id("npc_walker").unwrap();
    for _ in 0..10 {
        let at = d.game.world().npcs.position(walker) + Vec3::Y * 1.0;
        d.look_at(at);
        d.click();
        d.wait(20);
    }
    assert!(d.game.world().actors[walker].dead, "still alive: {:?}", d.game.world().npcs.health(walker));
    let spent = d.game.world().weapons[0].ammo();
    d.tap(Key::KeyR);
    d.wait(120);
    assert!(spent < 12 && d.game.world().weapons[0].ammo() == 12);
}

/// cargo test --release -p story-engine-game --test world step_time -- --ignored --nocapture
#[test]
#[ignore = "a measurement, not a check"]
fn step_time() {
    let mut d = Driver::with_saves("time");
    play(&mut d, false);
    let inputs = d.inputs.clone();
    let mut times = Vec::new();
    for _ in 0..5 {
        let mut game = Driver::new().game;
        for input in &inputs {
            let start = std::time::Instant::now();
            game.step(input);
            times.push(start.elapsed().as_secs_f64() * 1e3);
        }
        println!("{}", game.scheduler().format_report());
    }
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let p99 = times[times.len() * 99 / 100];
    println!("{} steps: mean {mean:.3} ms, p99 {p99:.3} ms, max {:.3} ms", times.len(), times[times.len() - 1]);
}
