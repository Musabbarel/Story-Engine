//! Input-only regressions for the playable yard. Run slow cases individually with --release --ignored.
mod common;
use common::*;
use glam::{Vec3, vec3};
use story_engine::core::input::{InputSampler, Key::*, MouseButton, RawEvent, Recorder};
use story_engine::core::measure::{self, CountingAlloc};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn take(d: &mut Driver, i: usize) {
    let p = [vec3(1.55, 0.97, -3.), vec3(4., 0.32, -2.), vec3(2.5, 0.97, -3.)][i];
    d.go(p.x, if i == 1 { -0.5 } else { -1.7 });
    d.look_at(p);
    d.wait(2);
    d.tap(KeyE);
    d.wait(60);
    assert_eq!(d.game.stage.current, Some(i));
}

fn inside(p: Vec3) -> bool {
    p.is_finite() && p.x.abs() < 20. && p.z.abs() < 20. && p.y > -0.5
}

#[test]
fn jump_at_boundary() {
    let mut d = Driver::new();
    d.go(3., 17.);
    d.key(ShiftLeft, true);
    // Held all the way: a tap is only a low hop.
    d.key(Space, true);
    d.walk(3., 24., 100);
    d.key(Space, false);
    assert!(inside(d.feet()), "escaped at {}", d.feet());
}

#[test]
fn drop_at_boundary() {
    let mut d = Driver::new();
    take(&mut d, 0);
    d.walk(3., 21., 500);
    d.look_at(vec3(3., 1.65, 25.));
    d.tap(KeyG);
    d.wait(120);
    let w = &d.game.stage;
    let p = w.bodies.get(w.items[0].body.unwrap()).unwrap().center();
    assert!(inside(p), "lost pistol at {p}");
}

#[test]
fn closing_door_leaves_an_exit() {
    let mut d = Driver::new();
    d.go(-10., -1.4);
    d.look_at(vec3(-10., 1.2, -3.));
    d.tap(KeyE);
    d.wait(120);
    d.go(-10., -3.);
    let w = &d.game.stage;
    d.look_at(w.bodies.get(w.props[w.prop("door_01").unwrap()].prop.body.unwrap()).unwrap().center());
    d.tap(KeyE);
    assert!(!d.game.stage.props[d.game.stage.prop("door_01").unwrap()].open);
    d.wait(120);
    assert!(d.walk(-10., -1., 100) || d.walk(-10., -5., 100), "trapped at {}", d.feet());
}

#[test]
fn empty_magazine_reload_and_swap() {
    let mut d = Driver::new();
    for i in [2, 1, 0] {
        take(&mut d, i);
    }
    assert_eq!(d.game.stage.owned[..3], [true; 3]);
    d.look_at(vec3(2., 10., -5.));
    for _ in 0..13 {
        d.click();
        d.wait(20);
    }
    assert_eq!(d.game.stage.weapons[0].ammo(), 0);
    d.tap(KeyR);
    d.wait(100);
    assert_eq!(d.game.stage.weapons[0].ammo(), 12);
    for (key, i) in [(Digit2, 1), (Digit3, 2), (Digit1, 0)] {
        d.click();
        d.tap(key);
        d.wait(120);
        assert_eq!(d.game.stage.current, Some(i));
    }
}

#[test]
fn choice_keys_do_not_swap_weapons() {
    let mut d = Driver::new();
    for i in [2, 1, 0] {
        take(&mut d, i);
    }
    d.go(10., 9.4);
    d.look_at(vec3(10., 1.4, 11.));
    d.tap(KeyE);
    d.wait(260);
    assert!(d.game.stage.choices > 0);
    d.go(4., 9.);
    for key in [Digit3, Digit2, Digit1] {
        if d.game.stage.choices > 0 {
            d.tap(key);
            assert_eq!(d.game.stage.wanted, Some(0));
        }
    }
    assert_eq!(d.game.stage.choices, 0);
}

#[test]
fn carry_blocks_fire_and_reset_releases() {
    let mut d = Driver::new();
    take(&mut d, 0);
    d.go(0., 2.);
    d.go(-7., 5.6);
    d.look_at(vec3(-7., 0.3, 4.));
    d.tap(KeyE);
    assert_eq!(d.game.stage.carried, Some(6));
    d.click();
    d.wait(30);
    assert_eq!(d.game.stage.weapons[0].ammo(), 12);
    d.walk(-10., -3., 220);
    d.tap(F5);
    assert!(d.game.stage.carried.is_none());
    assert_eq!(d.game.stage.owned, [false; 4]);
}

#[test]
#[ignore = "slow: 50 full destruction cycles"]
fn fifty_resets() {
    let mut d = Driver::new();
    let baseline = d.game.stage.bodies.iter().count();
    for cycle in 0..50 {
        take(&mut d, 0);
        d.go(2., 0.);
        d.go(6., -1.);
        d.look_at(vec3(6., 1., -5.));
        d.click();
        d.walk(6., -5.6, 90);
        d.go(6., -1.);
        take(&mut d, 1);
        for (x, y, z) in [(10., 0.45, -3.6), (14., 1., -3.8)] {
            d.go(x, z);
            for _ in 0..3 {
                d.look_at(vec3(x, y, -5.));
                d.click();
                d.wait(45);
            }
        }
        for i in 0..3 {
            assert!(d.game.stage.fractures.detached(i) > 0, "cycle {cycle}, object {i}");
        }
        d.tap(F5);
        assert_eq!(d.game.stage.bodies.iter().count(), baseline);
        for i in 0..3 {
            assert_eq!(d.game.stage.fractures.detached(i), 0);
        }
        d.inputs.clear();
    }
}

#[test]
#[ignore = "slow: five 30-minute walks"]
fn random_walk() {
    let mut failures = Vec::new();
    for seed in 1..=5 {
        let mut d = Driver::new();
        take(&mut d, 0);
        let max_bodies = d.game.stage.bodies.iter().count() + 1 + d.game.stage.content.level.pieces.len();
        let mut sampler = InputSampler::new(d.game.action_map().clone());
        let mut r = seed as u32;
        let mut next = || {
            r = r.wrapping_mul(1664525).wrapping_add(1013904223);
            r >> 16
        };
        let mut peak = 0;
        let mut escaped = None;
        let mut allocs = 0;
        let mut rec = Recorder::new(1200);
        for &s in &d.inputs {
            rec.record(s);
        }
        for n in 0..108000 {
            if n % 40 == 0 {
                for key in [KeyW, KeyS, KeyA, KeyD, ShiftLeft] {
                    sampler.apply(RawEvent::Key { key, down: next() % 2 == 0 });
                }
                sampler.apply(RawEvent::MouseMotion {
                    dx: (next() % 1201) as f32 - 600.,
                    dy: (next() % 301) as f32 - 150.,
                });
            }
            for key in [Space, KeyE, KeyR, Digit1, Digit2, Digit3, KeyG] {
                sampler.apply(RawEvent::Key { key, down: next() % if key == KeyG { 4000 } else { 90 } == 0 });
            }
            sampler.apply(RawEvent::Mouse { button: MouseButton::Left, down: next() % 20 == 0 });
            let input = sampler.sample();
            if rec.len() < 1200 {
                rec.record(input);
            }
            measure::section_begin();
            d.game.step(&input);
            allocs += measure::section_end();
            let w = &d.game.stage;
            assert!(w.walker.player.velocity.is_finite() && w.view().is_finite() && d.feet().is_finite(), "{seed}/{n}");
            let mut count = 0;
            for (h, b) in w.bodies.iter() {
                count += 1;
                assert!(
                    b.center().is_finite()
                        && b.pose().rotation().is_finite()
                        && b.velocity().is_finite()
                        && b.spin().is_finite(),
                    "{seed}/{n} {h:?}"
                );
                if !inside(b.center()) && escaped.is_none() {
                    escaped = Some((n, h, b.center(), d.feet()));
                }
            }
            peak = peak.max(count);
            assert!(count <= max_bodies && w.sounds.len() <= 64);
            assert!(w.particles.live() <= story_engine::particles::CAPACITY);
        }
        if let Some(dir) = std::env::var_os("PLAY_RECORD_DIR") {
            rec.save(&std::path::PathBuf::from(dir).join(format!("seed{seed}.rec")), d.game.action_map()).unwrap();
        }
        eprintln!("seed {seed} peak {peak} allocs {allocs} escape {escaped:?}");
        if allocs != 0 || escaped.is_some() {
            failures.push((seed, allocs, escaped));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn drop_during_reload_removes_held_model() {
    let mut d = Driver::new();
    take(&mut d, 0);
    d.click();
    d.wait(25);
    d.tap(KeyR);
    d.wait(10);
    assert_eq!(d.game.stage.weapons[0].state(), story_engine::combat::WeaponState::Reloading);
    d.tap(KeyG);
    assert!(!d.game.stage.owned[0]);
    assert!(d.game.stage.hands(1., &mut Default::default()).unwrap().1.is_none(), "pistol drawn twice");
}

#[test]
#[ignore = "slow: jump at 44 places along the perimeter"]
fn perimeter() {
    let mut d = Driver::new();
    let mut exits = vec![];
    for x in [-1., 1.] {
        for axis in [false, true] {
            for z in [-19., -16., -12., -8., -4., 0., 4., 8., 12., 16., 19.] {
                d.game.reset();
                let point = |a: f32, b: f32| if axis { (b, x * a) } else { (x * a, b) };
                let (mut a, mut b) = point(18., z);
                // Reach the narrow strip behind the backstop from its open end.
                if axis && x < 0. && (z == 8. || z == 12. || z == 16.) {
                    d.go(0., -19.);
                    b = -19.;
                } else if b > 15. && a.abs() > 10. {
                    // Avoid the guard booth and the garden.
                    d.go(0., 0.);
                    d.go(a.signum() * 18., 0.);
                    d.go(a.signum() * 18., 18.);
                    if a.abs() == 19. {
                        a = a.signum() * 18.8;
                    }
                }
                let (u, v) = point(25., z);
                d.key(ShiftLeft, true);
                for _ in 0..6 {
                    if d.walk(a, b, 450) {
                        break;
                    }
                    d.key(Space, true);
                    d.walk(a, b, 60);
                    d.key(Space, false);
                    d.wait(20);
                }
                d.wait(65);
                assert!(d.feet().distance(vec3(a, 0., b)) <= 0.5, "blocked approaching {a} {b} at {}", d.feet());
                d.key(Space, true);
                d.walk(u, v, 100);
                d.key(Space, false);
                if !inside(d.feet()) {
                    exits.push((a, b, d.feet()));
                }
            }
        }
    }
    assert!(exits.is_empty(), "{exits:?}");
}

#[test]
#[ignore = "slow: traverse all ramps and obstacles"]
fn jumping() {
    let mut d = Driver::new();
    for (x, z) in [(-15., -10.), (-11., -10.), (-8., -10.), (-5., -10.), (-7., 4.), (2., -3.), (14., -5.)] {
        d.game.reset();
        if z < -7. {
            d.go(-15., 2.);
            d.go(-15., -6.);
            d.go(x, -6.);
        }
        if x > 10. {
            d.go(9., 0.);
        }
        d.walk(x, z + 1.4, 500);
        d.key(Space, true);
        d.walk(x, z, 50);
        d.key(Space, false);
        d.wait(60);
        eprintln!("{x} {z} landed {}", d.feet());
        assert!(inside(d.feet()));
        d.key(Space, true);
        let away = d.walk(x, z + 2.5, 180);
        d.key(Space, false);
        assert!(away, "stuck at {}", d.feet());
    }
}

#[test]
#[ignore = "slow: shoot both NPCs and a crate"]
fn shooting() {
    let mut d = Driver::new();
    take(&mut d, 0);
    d.go(0., 2.);
    d.look_at(vec3(-5., 1.5, 5.));
    d.click();
    d.wait(30);
    d.go(10., 9.4);
    for name in ["npc_guard", "npc_walker"] {
        let id = d.game.stage.npcs.id(name).unwrap();
        for _ in 0..5 {
            d.look_at(d.game.stage.npcs.position(id) + Vec3::Y);
            d.click();
            d.wait(30);
        }
        eprintln!("{name} dead {}", d.game.stage.actors[id].dead);
    }
    assert_eq!(d.game.stage.weapons[0].ammo(), 1);
    let w = &d.game.stage;
    assert!(w.actors[w.npcs.id("npc_walker").unwrap()].dead);
}

#[test]
#[ignore = "slow: rebuild HUD at each size"]
fn resize_during_play() {
    let mut d = Driver::new();
    take(&mut d, 0);
    for (x, y) in [(1280, 720), (1, 1), (1, 2000), (1920, 1080), (1024, 768), (2560, 1080)] {
        d.step();
        let font = story_engine::ui::Font::load(story_engine::ui::DEFAULT_FONT, y, false).unwrap();
        *d.game.ui() = story_engine::ui::Ui::new(font, x, 4096);
        let ui = d.game.draw_ui(60);
        ui.check().unwrap();
        assert!(ui.font.missing().next().is_none());
        assert_eq!(d.game.stage.current, Some(0));
    }
}

/// Generate walk.rec with the existing ignored tour test. No save storage or file format involved.
#[test]
#[ignore = "slow: replay every prefix of tour's walk.rec"]
fn interrupt_walk() {
    use story_engine::core::input::Replayer;
    let mut d = Driver::new();
    let path = common::root().join("../target/test-dunyasi/walk.rec");
    let mut replay = Replayer::load(&path, d.game.action_map()).unwrap();
    let inputs: Vec<_> = std::iter::from_fn(|| replay.next_step()).collect();
    let mut sampler = InputSampler::new(d.game.action_map().clone());
    sampler.apply(RawEvent::Key { key: F5, down: true });
    let reset = sampler.sample();
    sampler.apply(RawEvent::Key { key: F5, down: false });
    sampler.apply(RawEvent::Key { key: F9, down: true });
    let load = sampler.sample();
    let fresh = snapshot(&mut d.game);
    for end in 0..=inputs.len() {
        for step in &inputs[..end] {
            d.game.step(step);
        }
        let before = d.feet();
        d.game.step(&load);
        assert_eq!(d.feet(), before, "load {end}");
        assert_eq!(d.game.stage.steps, end as u64);
        assert_eq!(d.game.stage.notice.0, "hud.load_failed");
        d.game.step(&reset);
        assert_eq!(snapshot(&mut d.game), fresh, "reset {end}");
    }
}

#[test]
fn dropped_sword_cannot_break_brick() {
    let mut d = Driver::new();
    for swing in [false, true] {
        d.game.reset();
        take(&mut d, 1);
        d.go(9., -1.);
        d.go(14., -3.8);
        d.look_at(vec3(14., 1., -5.));
        if swing {
            d.click();
        } else {
            d.wait(2);
        }
        // Drop backwards so the rigid body cannot strike the wall. Turn back before hit_start.
        d.look_at(vec3(14., 1.65, 3.));
        d.tap(KeyG);
        d.look_at(vec3(14., 1., -5.));
        assert!(!d.game.stage.owned[1]);
        d.wait(35);
        assert_eq!(d.game.stage.fractures.detached(2), 0, "swing={swing}");
    }
}

#[test]
#[ignore = "slow: carry a crate through the door, into a wall and up to the guard"]
fn carry_route() {
    let mut d = Driver::new();
    d.go(-10., -1.4);
    d.look_at(vec3(-10., 1.2, -3.));
    d.tap(KeyE);
    d.wait(120);
    d.go(-9., 5.6);
    d.go(-7., 5.6);
    let crate_pos = |d: &Driver| {
        let w = &d.game.stage;
        w.bodies.get(w.props[6].prop.body.unwrap()).unwrap().center()
    };
    d.look_at(crate_pos(&d));
    d.tap(KeyE);
    assert_eq!(d.game.stage.carried, Some(6));
    d.walk(-10., -1., 200);
    d.walk(-10., -5., 160);
    assert!(d.feet().z < -4. && crate_pos(&d).z < -4.);
    d.walk(-10., -1., 180);
    d.walk(-12., -3., 100);
    assert!(crate_pos(&d).z > -3.);
    d.walk(-10., 0., 180);
    d.walk(10., 9.4, 500);
    d.look_at(vec3(10., 1., 11.));
    d.wait(60);
    assert!(inside(crate_pos(&d)));
    d.tap(KeyE);
    assert!(d.game.stage.carried.is_none());
    d.look_at(d.feet());
    d.wait(90);
    assert!(inside(d.feet()) && inside(crate_pos(&d)));
}

#[test]
#[ignore = "slow: shoot at grazing incidence, point blank and across the range"]
fn range() {
    let mut d = Driver::new();
    take(&mut d, 0);
    d.go(6., -1.);
    d.go(8., -4.8);
    d.look_at(vec3(6., 1., -5.));
    d.click();
    d.wait(40);
    assert_ne!(d.game.stage.fractures.detached(0), 0);
    d.go(6., -8.);
    d.look_at(vec3(6., 1.5, -9.));
    d.click();
    d.wait(40);
    assert!(d.game.rules.targets[0].hits > 0);
    d.go(8., -6.);
    d.go(8., 0.);
    d.look_at(vec3(10., 1.5, -12.));
    d.click();
    d.wait(40);
    assert!(d.game.rules.targets[1].hits > 0);
}

#[test]
#[ignore = "slow: drop at feet during use, then take again"]
fn drop_and_recover() {
    let mut d = Driver::new();
    for i in [0, 1, 2] {
        d.game.reset();
        take(&mut d, i);
        d.go(0., 0.);
        d.look_at(d.feet());
        d.click();
        d.tap(KeyG);
        d.wait(120);
        let w = &d.game.stage;
        let at = w.bodies.get(w.items[i].body.unwrap()).unwrap().center();
        assert!(inside(at), "{i} at {at}");
        d.look_at(at);
        d.tap(KeyE);
        d.wait(100);
        assert!(d.game.stage.owned[i], "{i} at {at} from {}", d.feet());
    }
}

#[test]
fn resume_dialogue_replay() {
    let mut d = Driver::new();
    d.go(10., 9.4);
    d.look_at(vec3(10., 1.4, 11.));
    d.tap(KeyE);
    d.wait(45);
    assert!(!d.game.stage.story.idle());
    let before = d.feet();
    d.tap(Escape);
    d.tap(Escape);
    d.key(KeyS, true);
    d.wait(45);
    let mut rec = Recorder::new(d.inputs.len());
    for input in d.inputs {
        assert!(rec.record(input));
    }
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pause-{}.rec", std::process::id()));
    rec.save(&path, d.game.action_map()).unwrap();
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_test-dunyasi"))
        .args(["--headless", "--frames", &rec.len().to_string(), "--input"])
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let report: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let after: [f32; 3] = serde_json::from_value(report["player"].clone()).unwrap();
    assert!(before.distance(Vec3::from(after)) > 1., "stayed at {after:?}");
}

#[test]
#[ignore = "slow: drop crate against glass, fire and enter the falling debris"]
fn supported_glass() {
    let mut d = Driver::new();
    take(&mut d, 0);
    d.go(0., 2.);
    d.go(-7., 5.6);
    d.look_at(vec3(-7., 0.3, 4.));
    d.tap(KeyE);
    assert_eq!(d.game.stage.carried, Some(6));
    d.walk(-7., 0., 160);
    d.walk(6., 0., 350);
    d.walk(6., -3.8, 160);
    d.look_at(vec3(6., 0., -5.));
    d.wait(60);
    let w = &d.game.stage;
    let at = w.bodies.get(w.props[6].prop.body.unwrap()).unwrap().center();
    eprintln!("glass feet {} box {at} detached {}", d.feet(), w.fractures.detached(0));
    assert!(at.distance(vec3(6., 0.7, -5.)) < 1.);
    d.tap(KeyE);
    d.look_at(vec3(6., 1.6, -5.));
    d.click();
    d.walk(6., -6., 120);
    assert_ne!(d.game.stage.fractures.detached(0), 0);
    assert!(inside(d.feet()));
}

#[test]
#[ignore = "slow: run a carried crate into the guard and drop it at the player's feet"]
fn guard_and_crate() {
    let mut d = Driver::new();
    d.go(-7., 5.6);
    d.look_at(vec3(-7., 0.3, 4.));
    d.tap(KeyE);
    assert_eq!(d.game.stage.carried, Some(6));
    d.walk(-7., 1., 140);
    d.walk(10., 2., 400);
    d.walk(10., 9.4, 180);
    d.look_at(vec3(10., 1.4, 11.));
    d.wait(60);
    let w = &d.game.stage;
    let at = w.bodies.get(w.props[6].prop.body.unwrap()).unwrap().center();
    eprintln!("guard feet {} box {at}", d.feet());
    assert!(at.distance(w.npcs.position(w.npcs.id("npc_guard").unwrap()) + Vec3::Y) < 1.5);
    d.tap(KeyE);
    assert!(d.game.stage.story.idle() && d.game.stage.carried.is_none());
    d.walk(10., 11., 65);
    d.look_at(vec3(10., 1.4, 11.));
    d.tap(KeyE);
    assert!(inside(d.feet()));
    assert!(inside(d.game.stage.npcs.position(d.game.stage.npcs.id("npc_guard").unwrap())));
}

#[test]
#[ignore = "slow: reload, swap, drop during conversation, answer both questions"]
fn armed_dialogue() {
    let mut d = Driver::new();
    for i in [2, 1, 0] {
        take(&mut d, i);
    }
    d.go(10., 9.4);
    d.look_at(vec3(10., 1.4, 11.));
    d.tap(KeyE);
    assert!(!d.game.stage.story.idle());
    d.click();
    d.wait(25);
    d.tap(KeyR);
    d.wait(10);
    d.tap(Digit2);
    d.wait(40);
    assert_eq!(d.game.stage.current, Some(1));
    d.tap(KeyG);
    d.wait(180);
    assert!(!d.game.stage.owned[1]);
    for _ in 0..2 {
        assert!(d.game.stage.choices > 0);
        d.tap(Digit1);
        d.wait(280);
    }
    assert!(d.game.stage.story.idle());
}

#[test]
fn sword_drop_at_wall() {
    let mut d = Driver::new();
    take(&mut d, 1);
    d.go(-12., 0.);
    d.walk(-12., -3., 100);
    d.look_at(vec3(-12., 1.65, -3.));
    d.key(KeyG, true);
    d.step();
    let w = &d.game.stage;
    let pose = w.bodies.get(w.items[1].body.unwrap()).unwrap().pose();
    // The blade ends at local -1.2 m. The near face of the 30 cm jamb is z=-2.85.
    let tip = pose.position() + pose.rotation() * vec3(0., 0., -1.2);
    assert!(tip.z >= -2.85, "grip {} tip {tip}", pose.position());
}

#[test]
#[ignore = "slow: drive crate into closed door and release while looking down"]
fn crate_at_closed_door() {
    let mut d = Driver::new();
    d.go(-7., 5.6);
    d.look_at(vec3(-7., 0.3, 4.));
    d.tap(KeyE);
    assert_eq!(d.game.stage.carried, Some(6));
    d.walk(-10., 0., 180);
    d.walk(-10., -3., 150);
    d.look_at(d.feet());
    d.tap(KeyE);
    d.wait(120);
    let w = &d.game.stage;
    let p = w.bodies.get(w.props[6].prop.body.unwrap()).unwrap().center();
    eprintln!("closed door feet {} crate {p}", d.feet());
    assert!(inside(p) && inside(d.feet()) && !w.props[w.prop("door_01").unwrap()].open && w.carried.is_none());
    assert!(d.walk(-10., 1., 160));
}

#[test]
fn carried_crate_cannot_force_the_door() {
    let mut d = Driver::new();
    d.go(-7., 5.6);
    d.look_at(vec3(-7., 0.3, 4.));
    d.tap(KeyE);
    assert_eq!(d.game.stage.carried, Some(6));
    let mut widest = 0f32;
    let mut watch = |g: &story_engine_game::Game| {
        let w = &g.stage;
        widest = widest.max(w.bodies.hinge_angle(w.props[w.prop("door_01").unwrap()].hinge.unwrap()).unwrap().abs());
        false
    };
    d.walk_until(-10., 0., 180, &mut watch);
    d.key(ShiftLeft, true);
    for _ in 0..5 {
        d.walk_until(-10., -5., 90, &mut watch);
        d.walk_until(-10., 0.5, 90, &mut watch);
    }
    assert!(widest < 0.02, "door pushed to {widest} rad");
    assert!(d.feet().z > -3.);
}

#[test]
fn walking_away_ends_the_dialogue() {
    let mut d = Driver::new();
    for _ in 0..2 {
        d.go(10., 9.4);
        d.look_at(vec3(10., 1.4, 11.));
        d.tap(KeyE);
        d.wait(260);
        assert!(d.game.stage.choices > 0);
        d.go(10., 8.);
        assert!(d.game.stage.choices > 0, "still in talking range");
        d.go(10., 6.);
        assert!(d.game.stage.story.idle());
        assert_eq!(d.game.stage.choices, 0);
    }
}
