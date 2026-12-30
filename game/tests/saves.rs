//! Saves between any two steps, and an old save file.

mod common;

use common::*;
use story_engine::core::input::StepInput;
use story_engine::fps::Toss;

#[test]
fn a_throw_a_lit_fuse_and_blasted_barrels_resume() {
    let mut game = Driver::new().game;
    let fire = 1u64 << game.action_map().action_names().iter().position(|a| a == "fire").unwrap();
    let held = StepInput { held: fire, pressed: fire, ..StepInput::default() };
    let still = StepInput::default();
    (game.stage.owned[3], game.stage.wanted) = (true, Some(3));
    (0..30).for_each(|_| game.step(&still));
    let capture = |g: &Game| serde_json::to_vec(&(g.save(), g.stage.story.save())).unwrap();
    // Saved with the arm drawn back, on the way out, with the fuse lit and after the barrels.
    let mut seen = Vec::new();
    for n in 0..400u32 {
        let input = if n < 20 { held } else { still };
        if n == 200 {
            let barrel = game.stage.explosives.iter().next().unwrap().0;
            game.stage.explosives.detonate(barrel);
        }
        if [10, 25, 60, 230].contains(&n) {
            let before = capture(&game);
            let (s, story) = serde_json::from_slice(&before).unwrap();
            seen.push((game.stage.toss, game.stage.explosives.iter().count(), game.stage.stock[0]));
            (0..30).for_each(|_| game.step(if n + 30 < 20 { &held } else { &still }));
            let expected = capture(&game);
            assert!(game.resume(&s, &story).is_ok(), "load at step {n}");
            assert!(capture(&game) == before, "load changes step {n}");
            // Replays the same, with the button as it was.
            (0..30).for_each(|i| game.step(if n + i < 20 { &held } else { &still }));
            if n >= 20 {
                assert!(capture(&game) == expected, "differs after step {n}");
            }
            assert!(game.resume(&s, &story).is_ok());
        }
        game.step(&input);
    }
    assert!(matches!(seen[0], (Toss::Drawn(_), 5, 5)), "{seen:?}");
    assert!(matches!(seen[1], (Toss::Swinging(_), 5, 5)), "{seen:?}");
    assert!(matches!(seen[2], (Toss::Ready, 5, 4)), "{seen:?}");
    assert!(seen[3].1 < 4, "{seen:?}");
}

#[test]
fn twenty_checkpoints_match_continuous_play() {
    let mut game = Driver::new().game;
    let axis = |name: &str| game.action_map().axis_names().iter().position(|a| a == name).unwrap();
    let (walk, turn) = (axis("move_y"), axis("look_x"));
    let jump = 1u64 << game.action_map().action_names().iter().position(|a| a == "jump").unwrap();
    let input = |i: u64| {
        let mut step = StepInput::default();
        step.axes[walk] = if i % 240 < 170 { 1. } else { -1. };
        step.axes[turn] = if i % 90 < 30 { 5. } else { -1. };
        if i % 80 == 1 {
            step.held = jump;
            step.pressed = jump;
        }
        step
    };
    let capture = |g: &Game| serde_json::to_vec(&(g.save(), g.stage.story.save())).unwrap();
    let mut seed = 71u32;
    for _ in 0..20 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        for _ in 0..1 + seed % 36 {
            game.step(&input(game.stage.steps));
        }
        let (before, steps) = (capture(&game), game.stage.steps);
        let (s, story) = serde_json::from_slice(&before).unwrap();
        for _ in 0..8 {
            game.step(&input(game.stage.steps));
        }
        let expected = capture(&game);
        assert!(game.resume(&s, &story).is_ok(), "load at {}", steps);
        assert_eq!(game.stage.scheduler().step_count(), steps);
        for _ in 0..8 {
            game.step(&input(game.stage.steps));
        }
        let got = capture(&game);
        if got != expected {
            let a: serde_json::Value = serde_json::from_slice(&expected).unwrap();
            let b: serde_json::Value = serde_json::from_slice(&got).unwrap();
            for (key, value) in a[0].as_object().unwrap() {
                assert!(value == &b[0][key], "step {} differs at {key}", steps);
            }
            panic!("story or float bits differ at {}", steps);
        }
    }
}

/// A checkpoint written by the game before `fps::Stage`: the same fields, but one door, blade and stack, no health,
/// and the targets under their own name.
#[test]
fn a_save_from_before_the_kit_loads() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("old-save-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("saves")).unwrap();
    std::fs::copy(root().join("tests/data/yard-before-kit.sav"), dir.join("saves/auto.sav")).unwrap();
    let mut game = Driver::new().game;
    game.set_save_dir(&dir, "0.1.0").unwrap();
    let fresh = snapshot(&mut game);
    assert!(game.load_checkpoint(), "refused");
    assert!(snapshot(&mut game) != fresh);
    let s = &game.stage;
    assert_eq!((s.checkpoints, s.owned.as_slice()), (1, [true, true, false, false].as_slice()));
    assert!(game.rules.targets.iter().any(|t| t.hits > 0), "the targets forgot");
    assert_eq!(s.health.current(), s.health.max());
    (0..60).for_each(|_| game.step(&StepInput::default()));
}
