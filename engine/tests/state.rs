//! Saved state that continues bit for bit, and the small rules a game relies on around it.

use angine_engine::anim::{
    Bone, Character as Actions, Clip, LookAt, Palette, Player, Skeleton, Tracks, Transform, Update,
};
use angine_engine::combat::{ClipInfo, ItemSet, Markers, Names, Weapon, WeaponInput, WeaponState};
use angine_engine::core::event::EventQueue;
use angine_engine::core::pool::WhenFull;
use angine_engine::npc::{CharacterNames, Names as NpcNames, NpcSet};
use angine_engine::particles::{Effect, Particles};
use angine_engine::physics::{Bodies, BodiesConfig, Character, CharacterConfig, CharacterInput, StaticWorld, Triangle};
use angine_engine::story::{Space, Story};
use angine_engine::ui::{DEFAULT_FONT, Font, Ui};
use glam::{Mat4, Quat, Vec2, Vec3};

fn items(text: &str) -> ItemSet {
    let clip = |name, seconds| ClipInfo { name, seconds, markers: Markers::NONE };
    let clips = [clip("idle", 1.0), clip("fire", 0.2), clip("reload", 1.0)];
    let names =
        Names { models: &["gun"], sockets: &["hand_r"], sounds: &[], clips: &clips, kinds: &["bullet"], events: &[] };
    ItemSet::parse(&[("gun", "gun.ron", text)], &names).unwrap()
}

/// No `draw` and no `holster` clip.
const GUN: &str = r#"(model: "gun", socket: "hand_r", clips: { "idle": "idle", "use": "fire", "reload": "reload" },
    use: Shoot(damage: 1.0, kind: "bullet", interval: 0.2, magazine: 3, reserve: 6, recoil: (0.1, 0.1)))"#;

#[test]
fn an_item_without_draw_or_holster_is_in_the_hand_after_one_step() {
    let set = items(GUN);
    let item = set.get("gun").unwrap();
    let mut w = Weapon::new(item, 1);
    w.step(item, WeaponInput { draw: true, ..Default::default() });
    w.step(item, WeaponInput::default());
    assert_eq!(w.state(), WeaponState::Idle);
    w.step(item, WeaponInput { holster: true, ..Default::default() });
    w.step(item, WeaponInput::default());
    assert_eq!(w.state(), WeaponState::Holstered);
}

#[test]
fn a_weapon_continues_from_its_save() {
    let set = items(GUN);
    let item = set.get("gun").unwrap();
    let input = |n: u32| WeaponInput { draw: n == 0, use_pressed: n % 25 == 3, reload: n == 110, ..Default::default() };
    let mut a = Weapon::new(item, 7);
    (0..120).for_each(|n| {
        a.step(item, input(n));
    });
    assert_eq!(a.state(), WeaponState::Reloading);
    let text = serde_json::to_string(&a.save()).unwrap();
    let mut b = Weapon::new(item, 99);
    b.restore(item, &serde_json::from_str(&text).unwrap()).unwrap();
    for n in 120..400 {
        assert_eq!(a.step(item, input(n)), b.step(item, input(n)), "step {n}");
        assert_eq!((a.ammo(), a.reserve(), a.recoil()), (b.ammo(), b.reserve(), b.recoil()));
    }

    let bad = text.replace("\"ammo\":", "\"ammo\":900,\"was\":").replace("\"time\":", "\"time\":4000000000,\"was2\":");
    let before = serde_json::to_string(&b.save()).unwrap();
    let e = b.restore(item, &serde_json::from_str(&bad).unwrap()).unwrap_err();
    assert_eq!((e.info.code, e.measured.as_str()), ("E1302", "time, ammo"));
    assert_eq!(serde_json::to_string(&b.save()).unwrap(), before, "a refused save changes nothing");
}

#[test]
fn a_player_continues_from_its_save_and_borrows_nothing() {
    // The content is dropped while the player still plays it.
    let (mut a, mut b, actions) = {
        let bone = |name: &str, parent| Bone {
            name: name.into(),
            parent,
            rest: Transform::IDENTITY,
            inverse_bind: Mat4::IDENTITY,
        };
        let rig = Skeleton::new(vec![bone("neck", None), bone("head", Some(0))], vec![]).unwrap();
        let turn = |angle| Tracks {
            rotation: vec![(0.0, Quat::IDENTITY), (1.0, Quat::from_rotation_y(angle))],
            ..Default::default()
        };
        let slow = Clip::new(&rig, 1.0, &[turn(0.7), turn(0.3)]).unwrap();
        let fast = Clip::new(&rig, 1.0, &[turn(-1.1), turn(0.9)]).unwrap();
        let text = r#"(actions: [(name: "idle", clip: "slow", loop: true),
            (name: "wave", clip: "fast", fade: 0.5, loop: true, events: [(time: 0.25, event: "foot")])])"#;
        let actions = Actions::parse("x", text, &[("slow", &slow), ("fast", &fast)], &["foot"]).unwrap();
        let idle = actions.action("idle").unwrap();
        (Player::new(1, idle), Player::new(1, idle), actions)
    };
    let mut events = EventQueue::new(64, WhenFull::RecycleOldest);
    a.look = Some(LookAt { neck: 0, head: 1, direction: Vec3::X, yaw_limit: 1.0, pitch_limit: 0.5, response: 3.0 });
    (0..40).for_each(|_| a.step(Update::Full, &mut events));
    a.play(actions.action("wave").unwrap());
    a.layer(actions.action("idle"), 2, 0.4);
    (0..10).for_each(|_| a.step(Update::Full, &mut events));

    let text = serde_json::to_string(&a.save()).unwrap();
    b.restore(&actions, &serde_json::from_str(&text).unwrap()).unwrap();
    let (mut pa, mut pb) = (Palette::default(), Palette::default());
    let mut other = EventQueue::new(64, WhenFull::RecycleOldest);
    events.clear();
    for n in 0..90 {
        a.step(Update::Full, &mut events);
        b.step(Update::Full, &mut other);
        a.render(0.3, &mut pa);
        b.render(0.3, &mut pb);
        assert_eq!(pa.rows(), pb.rows(), "step {n}");
    }
    assert_eq!(events.drain().collect::<Vec<_>>(), other.drain().collect::<Vec<_>>());

    let bad = text.replace("\"wave\"", "\"wav\"").replace("\"phase\":0", "\"phase\":200");
    let e = b.restore(&actions, &serde_json::from_str(&bad).unwrap()).unwrap_err();
    assert_eq!((e.info.code, e.measured.as_str()), ("E1302", "current, phase"));
}

#[test]
fn a_character_continues_from_its_save() {
    let [a, b, c, d] = [(-50.0, -50.0), (-50.0, 50.0), (50.0, 50.0), (50.0, -50.0)].map(|(x, z)| Vec3::new(x, 0.0, z));
    let world = StaticWorld::build(&[Triangle::new(a, b, c), Triangle::new(a, c, d)], &[]);
    let make = || {
        let mut bodies = Bodies::new(BodiesConfig::default());
        let player = Character::new(CharacterConfig::default(), Vec3::Y * 0.5, &mut bodies).unwrap();
        (bodies, player)
    };
    let input = |n: u32| CharacterInput {
        walk: Vec2::new(0.6, 0.8),
        jump: n == 90,
        crouch: (60..120).contains(&n),
        ..Default::default()
    };
    let (mut bodies, mut player) = make();
    player.set_walk_speed(7.0);
    (0..95).for_each(|n| {
        player.step(&world, &mut bodies, input(n));
    });
    let text = serde_json::to_string(&player.save()).unwrap();
    let (mut bodies2, mut copy) = make();
    copy.restore(&serde_json::from_str(&text).unwrap(), &mut bodies2).unwrap();
    for n in 95..240 {
        player.step(&world, &mut bodies, input(n));
        copy.step(&world, &mut bodies2, input(n));
        assert_eq!((player.position, player.velocity), (copy.position, copy.velocity), "step {n}");
    }
    let bad = text.replace("\"walk_speed\":7.0", "\"walk_speed\":-1.0");
    assert_eq!(copy.restore(&serde_json::from_str(&bad).unwrap(), &mut bodies2).unwrap_err().info.code, "E1302");
}

#[test]
fn walk_speed_changes_while_running() {
    let world = StaticWorld::default();
    let mut bodies = Bodies::new(BodiesConfig::default());
    let mut player = Character::new(CharacterConfig::default(), Vec3::ZERO, &mut bodies).unwrap();
    let walk = CharacterInput { walk: Vec2::X, ..Default::default() };
    let mut speed_after = |set: f32| {
        player.set_walk_speed(set);
        (0..120).for_each(|_| {
            player.step(&world, &mut bodies, walk);
        });
        player.velocity.x
    };
    // In the air the velocity approaches the asked speed.
    assert!((speed_after(2.0) - 2.0).abs() < 1e-3);
    assert!((speed_after(6.0) - 6.0).abs() < 1e-3);
    assert!((speed_after(f32::NAN) - 6.0).abs() < 1e-3, "a bad value changes nothing");
}

#[test]
fn story_keeps_the_text_it_does_not_use_itself() {
    let dir = std::env::temp_dir().join(format!("angine-story-keys-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lang")).unwrap();
    std::fs::write(dir.join("story.ron"), r#"(config: (fallback: "en"), actors: [(id: "a", name: "name.a")])"#)
        .unwrap();
    std::fs::write(dir.join("lang/en.ron"), r#"{ "name.a": "A", "hud.saved": "Saved" }"#).unwrap();
    std::fs::write(dir.join("lang/tr.ron"), r#"{ "name.a": "A", "hud.saved": "Kaydedildi", "hud.only": "Yalnız" }"#)
        .unwrap();
    let mut story = Story::load_dir(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let saved = story.id(Space::Line, "hud.saved").expect("kept");
    let only = story.id(Space::Line, "hud.only").expect("kept");
    assert_eq!((story.text(saved), story.text(only)), ("Saved", "?"));
    assert!(story.set_language("tr"));
    assert_eq!((story.text(saved), story.text(only)), ("Kaydedildi", "Yalnız"));
    assert_eq!(story.warnings().len(), 1, "the fallback lacks one unused key");
}

#[test]
fn the_key_list_shows_every_row_that_fits() {
    let mut ui = Ui::new(Font::load(DEFAULT_FONT, 1080, false).unwrap(), 1920, 4096);
    let mut quads = |rows: usize| {
        ui.clear();
        ui.keys("T", &vec![("A", "B"); rows]);
        ui.vertices().len()
    };
    let (one, two) = (quads(1), quads(2));
    assert_eq!(quads(12), one + 11 * (two - one));
    assert_eq!(quads(200), quads(28), "the safe area holds 28");
}

#[test]
fn particles_need_only_an_eye_and_floor_needs_no_some() {
    let smoke = Effect::parse("p", "(emission: Burst(8), life: (5.0, 5.0), floor: 0.0)").unwrap();
    let shared = std::sync::Arc::new(Effect::parse("q", "(emission: Burst(2), floor: Some(1.0))").unwrap());
    let mut p: Particles = Particles::default();
    p.start(&smoke, Vec3::ZERO, 1).unwrap();
    p.start(shared, Vec3::X, 2).unwrap();
    p.step(Vec3::new(0.0, 1.0, 3.0));
    assert_eq!(p.live(), 10);
}

#[test]
fn npc_points_may_name_level_spawns() {
    let names = NpcNames {
        characters: &[CharacterNames {
            name: "c",
            actions: &[("idle", 1.0), ("walk", 1.0), ("run", 1.0), ("talk", 1.0), ("turn", 1.0)],
        }],
        noises: &[],
    };
    let points = r#"(points: [(name: "door"), (name: "gate", at: (1.0, 0.0, 0.0))], links: [("door", "gate")])"#;
    let npc = [("a", r#"(character: "c", start: "door")"#)];
    let spawns = [("door", Vec3::new(3.0, 0.0, 4.0))];
    let set = NpcSet::parse_with(points, &npc, &names, &spawns).unwrap();
    let mut bodies = Bodies::new(BodiesConfig::default());
    let npcs = angine_engine::npc::Npcs::new(set, &mut bodies).unwrap();
    assert_eq!(npcs.position(0), spawns[0].1);

    let e = NpcSet::parse_with(points, &npc, &names, &[("dor", Vec3::ZERO)]).err().unwrap();
    assert_eq!((e[0].info.code, e[0].measured.as_str(), e[0].limit.contains("dor")), ("E1052", "door", true));
}
