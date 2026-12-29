//! Stress & adversarial tests for F6 scope: story, combat, save, anim, audio, ui.
//! Uses CountingAlloc to prove 0 heap allocations per simulation step.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use angine_engine::anim::{
    AnimEvent, Bone, Character, Clip, Palette, Player, Skeleton, Socket, Tracks, Transform, Update,
};
use angine_engine::audio::{Audio, Bus, PlayOptions};
use angine_engine::combat::{
    Ballistics, Casing, ClipInfo, Damage, Death, Health, ItemSet, Markers, NOBODY, Names, Weapon, WeaponInput,
};
use angine_engine::core::event::EventQueue;
use angine_engine::core::measure::{self, CountingAlloc};
use angine_engine::core::pool::WhenFull;
use angine_engine::physics::{Collider, ObjectId, Pose, Scene, Shape, StaticWorld};
use angine_engine::save::SaveStore;
use angine_engine::story::{Input as StoryInput, Space, Story, wrap_subtitle};
use angine_engine::ui::{Choice as UiChoice, DEFAULT_FONT, Font, Size, Ui};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        let id = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("angine-f6-stress-{}-{}-{id}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).expect("create temp dir");
        Self(p)
    }
    fn path(&self) -> &PathBuf {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn next_f32(&mut self) -> f32 {
        (self.next_u64() as f32) / (u64::MAX as f32)
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next_f32()
    }
}

fn make_minimal_story(dir: &std::path::Path, story_ron: &str, en_ron: &str) {
    let lang = dir.join("lang");
    fs::create_dir_all(&lang).unwrap();
    fs::write(dir.join("story.ron"), story_ron).unwrap();
    fs::write(lang.join("en.ron"), en_ron).unwrap();
}

// ============================================================================
// 1. STORY: broken RON, unknown names, nested dialogues/triggers, loops, NaN, long Turkish
// ============================================================================

#[test]
fn story_broken_and_truncated_ron() {
    let cases = [
        ("", "{}"),
        ("(flags: [Bool(\"a\", ", "{}"),
        ("(unknown_field_xyz: 123)", "{}"),
        ("(flags: [Bool(\"a\", false)])", "{ \"k\": \"unterminated"),
        ("(((garbage", "not ron"),
    ];
    for (i, (s, l)) in cases.iter().enumerate() {
        let d = TempDir::new(&format!("story-bad-{i}"));
        make_minimal_story(d.path(), s, l);
        let res = Story::load_dir(d.path());
        assert!(res.is_err(), "case {i} should fail to load");
    }

    // Invalid UTF-8 bytes
    let d = TempDir::new("story-bad-utf8");
    fs::create_dir_all(d.path().join("lang")).unwrap();
    fs::write(d.path().join("story.ron"), [0xff, 0xfe, 0x00, 0x80]).unwrap();
    fs::write(d.path().join("lang/en.ron"), "{}").unwrap();
    assert!(Story::load_dir(d.path()).is_err());
}

#[test]
fn story_unknown_names_and_bad_values() {
    let d = TempDir::new("story-unknown");
    make_minimal_story(
        d.path(),
        r#"(
            flags: [Bool("ok", false)],
            triggers: [
                (id: "t1", on: Event("missing_ev"), do: [
                    Set("missing_flag", true),
                    StartDialogue("missing_dlg"),
                    PlaySound("missing_snd"),
                    GiveItem("missing_item"),
                ]),
                (id: "t2", on: Enter(Box(min: (5, 0, 0), max: (-5, 2, 2))), do: []),
                (id: "t3", on: Enter(Sphere(center: (0, 0, 0), radius: -1.0)), do: []),
                (id: "t4", on: Timer(-2.0), do: []),
            ],
            dialogues: [(id: "d1", nodes: [
                (id: "n1", speaker: "missing_actor", line: "missing.key", next: "missing_node"),
            ])],
        )"#,
        r#"{ "ok": "hello {missing_placeholder}" }"#,
    );
    let err = Story::load_dir(d.path()).err().expect("must report unknown names & invalid ranges");
    let msg = format!("{err}");
    assert!(msg.contains("E06"), "expected coded E06xx errors, got:\n{msg}");
}

#[test]
fn story_nested_dialogues_and_trigger_loops_and_multi_events() {
    let d = TempDir::new("story-nested");
    // Stack depth is 4; try to nest 6 dialogues + trigger loop + multiple events in 1 step
    make_minimal_story(
        d.path(),
        r#"(
            config: (dialogue_stack: 4, max_actions_per_step: 32, event_capacity: 16),
            flags: [Bool("a", false), Bool("b", false), Int("count", 0)],
            actors: [(id: "g", name: "n.g")],
            events: ["e1", "e2", "loop_ev", "nest"],
            triggers: [
                (id: "t_e1", on: Event("e1"), repeat: 0.0, do: [Add("count", 1)]),
                (id: "t_e2", on: Event("e2"), repeat: 0.0, do: [Add("count", 10)]),
                (id: "t_loop", on: Event("loop_ev"), repeat: 0.0, do: [Emit("loop_ev")]),
                (id: "t_nest", on: Event("nest"), repeat: 0.0, do: [StartDialogue("d1")]),
            ],
            dialogues: [
                (id: "d1", nodes: [(id: "n1", speaker: "g", line: "l.1", do: [StartDialogue("d2")])]),
                (id: "d2", nodes: [(id: "n1", speaker: "g", line: "l.2", do: [StartDialogue("d3")])]),
                (id: "d3", nodes: [(id: "n1", speaker: "g", line: "l.3", do: [StartDialogue("d4")])]),
                (id: "d4", nodes: [(id: "n1", speaker: "g", line: "l.4", do: [StartDialogue("d5")])]),
                (id: "d5", nodes: [(id: "n1", speaker: "g", line: "l.5")]),
            ],
        )"#,
        r#"{ "n.g": "G", "l.1": "One", "l.2": "Two", "l.3": "Three", "l.4": "Four", "l.5": "Five" }"#,
    );
    let mut story = Story::load_dir(d.path()).expect("valid nested story");
    let e1 = story.id(Space::Event, "e1").unwrap();
    let e2 = story.id(Space::Event, "e2").unwrap();
    let loop_ev = story.id(Space::Event, "loop_ev").unwrap();
    let nest = story.id(Space::Event, "nest").unwrap();
    let count = story.id(Space::Flag, "count").unwrap();

    // Multiple events in same step
    story.raise(e1);
    story.raise(e2);
    story.step(&StoryInput::default());
    assert_eq!(story.flag(count), 11);

    // Nested dialogue stack overflow (5 > 4)
    story.raise(nest);
    story.step(&StoryInput::default());
    let _ev_count = story.events.drain().count();

    // Infinite trigger loop must stop cleanly via max_actions_per_step (E0614)
    story.raise(loop_ev);
    story.step(&StoryInput::default());
    let _ev_count2 = story.events.drain().count();
}

#[test]
fn story_nan_and_long_turkish_text() {
    let d = TempDir::new("story-nan-tr");
    make_minimal_story(
        d.path(),
        r#"(
            texts: ["player"],
            actors: [(id: "g", name: "n.g")],
            sounds: [(id: "vo")],
            triggers: [
                (id: "box", on: Enter(Box(min: (-1, -1, -1), max: (1, 1, 1))), do: [StartDialogue("d")]),
            ],
            dialogues: [(id: "d", nodes: [
                (id: "n1", speaker: "g", line: "l.long", voice: "vo"),
            ])],
        )"#,
        r#"{
            "n.g": "Çavuş Şükrü Öğütçü",
            "l.long": "Merhaba {player}! ĞÜŞİÖÇğüşiöç çok uzun bir Türkçe cümle: çekoslovakyalılaştıramadıklarımızdanmışsınızcasına muvaffakiyetsizleştiricileştiriveremeyebileceklerimizdenmişsinizcesine devam ediyor."
        }"#,
    );
    let mut story = Story::load_dir(d.path()).expect("load story");
    let player_txt = story.id(Space::Text, "player").unwrap();
    let vo = story.id(Space::Sound, "vo").unwrap();

    // Multi-byte Turkish string > 32 bytes & > 32 chars in set_text
    let long_tr_name = "ÇağrıŞükrüÖğütçüİsmailGüngörÖzdemirÇeliktaş";
    story.set_text(player_txt, long_tr_name);

    // Zero, negative, NaN, Inf sound seconds
    story.set_sound_seconds(vo, 0.0);
    story.set_sound_seconds(vo, -5.0);
    story.set_sound_seconds(vo, f32::NAN);
    story.set_sound_seconds(vo, f32::INFINITY);

    // NaN and Inf player positions
    for pos in [[f32::NAN, 0.0, 0.0], [f32::INFINITY, f32::NEG_INFINITY, 0.0], [0.0, 0.0, 0.0]] {
        story.step(&StoryInput { player: pos, ..Default::default() });
        let _ = story.events.drain().count();
    }

    // Wrap huge Turkish string without spaces
    let huge = "ğüşiöçĞÜŞİÖÇ".repeat(200);
    let mut ranges = Vec::new();
    wrap_subtitle(&huge, 40, &mut ranges);
    assert!(!ranges.is_empty());
    for r in &ranges {
        let _slice = &huge[r.clone()]; // panics if not char boundary!
    }
}

// ============================================================================
// 2. COMBAT: broken RON, unknown names, NaN/neg/zero, full pools/queues
// ============================================================================

#[test]
fn combat_broken_ron_and_unknown_names() {
    let d = TempDir::new("combat-bad");
    fs::write(d.path().join("broken.ron"), "(model: \"pistol\", use: Shoot(").unwrap();
    fs::write(
        d.path().join("unknown.ron"),
        r#"(
            model: "no_such_model",
            socket: "no_such_socket",
            clips: { "draw": "c", "idle": "c", "use": "c", "holster": "c", "reload": "c" },
            sounds: { "use": "no_such_snd" },
            use: Shoot(damage: -10.0, kind: "no_such_kind", interval: 0.0, magazine: 0),
        )"#,
    )
    .unwrap();
    let clips = [ClipInfo { name: "c", seconds: 0.5, markers: Markers::default() }];
    let names = Names {
        models: &["pistol"],
        sockets: &["hand_r"],
        sounds: &["shot"],
        clips: &clips,
        kinds: &["bullet"],
        events: &[],
    };
    let res = ItemSet::load_dir(d.path(), &names);
    assert!(res.is_err(), "broken and unknown items must fail");
}

#[test]
fn combat_nan_zero_and_full_pools() {
    let d = TempDir::new("combat-pool");
    fs::write(
        d.path().join("pistol.ron"),
        r#"(
            model: "pistol", socket: "hand_r",
            clips: { "draw": "c", "idle": "c", "use": "c", "reload": "c", "holster": "c" },
            use: Shoot(damage: 10.0, kind: "bullet", interval: 0.05, magazine: 100, reserve: 500, speed: 50.0, pellets: 8, spread: 0.1),
        )"#,
    )
    .unwrap();
    let clips = [ClipInfo { name: "c", seconds: 0.2, markers: Markers::default() }];
    let names = Names {
        models: &["pistol"],
        sockets: &["hand_r"],
        sounds: &[],
        clips: &clips,
        kinds: &["bullet"],
        events: &[],
    };
    let items = ItemSet::load_dir(d.path(), &names).expect("load pistol");
    let pistol = items.get("pistol").unwrap();

    let world = StaticWorld::default();
    let targets = [Collider::new(1, Shape::cuboid(Vec3::splat(1.0)).unwrap(), Pose::at(Vec3::new(0.0, 0.0, -2.0)))];
    let scene = Scene { world: &world, moving: &targets };

    let mut ballistics = Ballistics::new(1);
    let mut damage = EventQueue::<Damage>::new(4, WhenFull::Reject);

    // Overflow 256 bullet pool (50 * 8 = 400 bullets) & 64 casing pool (100 casings)
    for _ in 0..50 {
        ballistics.fire(scene, pistol, Vec3::ZERO, Vec3::NEG_Z, NOBODY, &mut damage);
    }
    for _ in 0..100 {
        ballistics.eject(Casing { position: Vec3::ZERO, velocity: Vec3::X, item: 0 });
    }
    // Zero aim vector & NaN eye/aim
    ballistics.fire(scene, pistol, Vec3::ZERO, Vec3::ZERO, NOBODY, &mut damage);
    ballistics.fire(scene, pistol, Vec3::NAN, Vec3::NEG_Z, NOBODY, &mut damage);
    ballistics.fire(scene, pistol, Vec3::ZERO, Vec3::NAN, NOBODY, &mut damage);
    for _ in 0..10 {
        ballistics.step(scene, &mut damage);
    }
    assert!(damage.stats().rejected > 0, "small damage queue should reject excess hits");

    // Health with zero, negative, NaN
    let mut deaths = EventQueue::<Death>::new(4, WhenFull::Reject);
    let mut h = Health::new(100.0, 0.0);
    h.heal(f32::NAN);
    h.heal(-50.0);
    h.heal(f32::INFINITY);
    let nan_hit = Damage {
        source: NOBODY,
        target: ObjectId::Moving(1),
        amount: f32::NAN,
        point: Vec3::ZERO,
        direction: Vec3::NEG_Z,
        impulse: 0.0,
        kind: 0,
    };
    let _ = h.apply(&nan_hit, &mut deaths);
    assert!(!h.current().is_nan(), "Health::apply with NaN damage corrupted health to NaN!");
    let neg_hit = Damage { amount: -50.0, ..nan_hit };
    let before = h.current();
    let _ = h.apply(&neg_hit, &mut deaths);
    assert!(
        h.current() <= before,
        "Health::apply with negative damage healed target from {before} to {}!",
        h.current()
    );
}

// ============================================================================
// 3. SAVES: corrupted/truncated files, backup fallback, NaN, invalid names, settings
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TestGame {
    pos: [f32; 3],
    hp: f32,
}

#[test]
fn saves_corrupted_truncated_and_nan_and_settings() {
    let d_story = TempDir::new("save-story");
    make_minimal_story(d_story.path(), "(flags: [Bool(\"a\", false)])", "{}");
    let story = Story::load_dir(d_story.path()).unwrap();

    let d_save = TempDir::new("save-dir");
    let store: SaveStore<TestGame> = SaveStore::open_in(d_save.path(), "0.1.0").unwrap();

    // Invalid slot names
    for bad in ["", "../evil", "CON", "UPPER", "has space", &"a".repeat(33)] {
        assert!(
            store.checkpoint(bad, "cp", 1, &story, TestGame { pos: [0.0; 3], hp: 100.0 }).is_err(),
            "bad slot name {bad:?} must fail"
        );
    }

    // NaN in game state must be refused (E0955)
    let nan_res = store.checkpoint("nan_slot", "cp", 1, &story, TestGame { pos: [f32::NAN, 0.0, 0.0], hp: 100.0 });
    if nan_res.is_ok() {
        store.flush();
        let mut saw_err = false;
        while let Some(rep) = store.poll() {
            if rep.result.is_err() {
                saw_err = true;
            }
        }
        assert!(saw_err, "NaN save must fail either synchronously or on write");
    }

    // Write twice so .bak exists, then corrupt .sav and verify .bak fallback
    store.checkpoint("slot1", "first", 10, &story, TestGame { pos: [1.0, 2.0, 3.0], hp: 90.0 }).unwrap();
    store.flush();
    store.checkpoint("slot1", "second", 20, &story, TestGame { pos: [4.0, 5.0, 6.0], hp: 80.0 }).unwrap();
    store.flush();
    while store.poll().is_some() {}

    let sav_path = d_save.path().join("saves/slot1.sav");
    let bak_path = d_save.path().join("saves/slot1.bak");
    assert!(sav_path.exists() && bak_path.exists());

    // Truncate .sav to 5 bytes -> load should recover from .bak with damaged=Some
    fs::write(&sav_path, b"short").unwrap();
    let loaded = store.load("slot1").expect("should recover from .bak");
    assert!(loaded.damaged.is_some(), "expected damaged warning");
    assert_eq!(loaded.meta.checkpoint, "first");

    // Corrupt BOTH .sav and .bak -> must return Err, not panic
    fs::write(&sav_path, b"\x00\xffgarbage").unwrap();
    fs::write(&bak_path, b"").unwrap();
    assert!(store.load("slot1").is_err(), "both damaged must fail");

    // Corrupt settings.ron -> load_settings never fails, reports problems
    fs::write(d_save.path().join("settings.ron"), "{ \"volume_master\": -9.0, \"unknown_k\": 42, \"frame_cap\": 5 }")
        .unwrap();
    let defaults = angine_engine::core::input::InputConfig::default();
    let (_settings, problems) = store.load_settings(&defaults);
    assert!(!problems.is_empty(), "out-of-range settings should produce problems");

    // Syntax error in settings.ron
    fs::write(d_save.path().join("settings.ron"), "{ broken ron !!!").unwrap();
    let (_settings2, problems2) = store.load_settings(&defaults);
    assert!(!problems2.is_empty(), "broken settings.ron should produce problem");
}

// ============================================================================
// 4. ANIMATION: invalid skeleton/clip/RON, NaN/huge speed/seek/render, full event queue
// ============================================================================

#[test]
fn anim_invalid_inputs_and_nan_and_full_queue() {
    // 0 bones
    assert!(Skeleton::new(vec![], vec![]).is_err());
    // 49 bones (> 48)
    let too_many: Vec<Bone> = (0..49)
        .map(|i| Bone {
            name: format!("b{i}"),
            parent: if i == 0 { None } else { Some(i - 1) },
            rest: Transform::IDENTITY,
            inverse_bind: Mat4::IDENTITY,
        })
        .collect();
    assert!(Skeleton::new(too_many, vec![]).is_err());

    // Parent >= child
    let bad_parent =
        vec![Bone { name: "root".into(), parent: Some(0), rest: Transform::IDENTITY, inverse_bind: Mat4::IDENTITY }];
    assert!(Skeleton::new(bad_parent, vec![]).is_err());

    // Valid 1-bone skeleton & clip
    let rig = Skeleton::new(
        vec![Bone { name: "root".into(), parent: None, rest: Transform::IDENTITY, inverse_bind: Mat4::IDENTITY }],
        vec![Socket { name: "hand".into(), bone: 0, offset: Mat4::IDENTITY }],
    )
    .unwrap();

    // Invalid clips: duration 0, negative, NaN
    for dur in [0.0f64, -1.0, f64::NAN, f64::INFINITY] {
        assert!(
            Clip::new(&rig, dur, &[Tracks { translation: vec![], rotation: vec![], scale: vec![] }]).is_err(),
            "clip with duration {dur} must fail"
        );
    }

    let clip = Clip::new(
        &rig,
        0.5,
        &[Tracks { translation: vec![(0.0, Vec3::ZERO), (0.5, Vec3::Y)], rotation: vec![], scale: vec![] }],
    )
    .unwrap();

    // Broken RON & unknown clip/event
    assert!(Character::parse("bad.ron", "(actions: [", &[("c", &clip)], &["ev"]).is_err());
    assert!(
        Character::parse(
            "unk.ron",
            r#"(actions: [(name: "a", clip: "missing", events: [(time: 0.1, event: "missing_ev")])])"#,
            &[("c", &clip)],
            &["ev"]
        )
        .is_err()
    );

    let ch = Character::parse(
        "ok.ron",
        r#"(actions: [(name: "run", clip: "c", loop: true, events: [(time: 0.1, event: "e0"), (time: 0.2, event: "e1"), (time: 0.3, event: "e2")])])"#,
        &[("c", &clip)],
        &["e0", "e1", "e2"],
    )
    .unwrap();
    let act = ch.action("run").unwrap();
    let mut player = Player::new(1, act);
    let mut q = EventQueue::<AnimEvent>::new(2, WhenFull::Reject);
    let mut pal = Palette::default();

    // High speed crossing 3 markers into capacity-2 queue
    player.set_speed(30.0);
    player.step(Update::Full, &mut q);
    assert!(q.stats().dropped() > 0, "tiny anim event queue should drop excess events");

    // NaN / Inf / negative speed, seek, render, layer weight
    // Note: set_speed explicitly asserts speed.is_finite() (checked in separate probe).
    for bad in [-10.0, 0.0] {
        player.set_speed(bad);
        player.step(Update::Full, &mut q);
    }
    player.seek(-10.0);
    player.layer(Some(act), 1, -1.0);
    player.render(-1.0, &mut pal);
    assert!(
        pal.rows().iter().flatten().flatten().all(|v| v.is_finite()),
        "palette must stay finite for negative inputs"
    );
}

#[test]
fn a_nan_layer_weight_counts_as_zero() {
    let rig = Skeleton::new(
        vec![Bone { name: "root".into(), parent: None, rest: Transform::IDENTITY, inverse_bind: Mat4::IDENTITY }],
        vec![],
    )
    .unwrap();
    let clip = Clip::new(
        &rig,
        0.5,
        &[Tracks { translation: vec![(0.0, Vec3::ZERO), (0.5, Vec3::Y)], rotation: vec![], scale: vec![] }],
    )
    .unwrap();
    let ch = Character::parse("ok.ron", r#"(actions: [(name: "run", clip: "c", loop: true)])"#, &[("c", &clip)], &[])
        .unwrap();
    let act = ch.action("run").unwrap();
    let mut q = EventQueue::<AnimEvent>::new(8, WhenFull::Reject);
    let mut pal = Palette::default();

    let mut p = Player::new(1, act);
    p.layer(Some(act), 1, f32::NAN);
    p.step(Update::Full, &mut q);
    p.render(0.5, &mut pal);
    assert!(pal.rows().iter().flatten().flatten().all(|v| v.is_finite()), "NaN layer weight poisoned palette with NaN");
}

#[test]
fn anim_nan_render_and_seek() {
    let rig = Skeleton::new(
        vec![Bone { name: "root".into(), parent: None, rest: Transform::IDENTITY, inverse_bind: Mat4::IDENTITY }],
        vec![],
    )
    .unwrap();
    let clip = Clip::new(
        &rig,
        0.5,
        &[Tracks { translation: vec![(0.0, Vec3::ZERO), (0.5, Vec3::Y)], rotation: vec![], scale: vec![] }],
    )
    .unwrap();
    let ch = Character::parse("ok.ron", r#"(actions: [(name: "run", clip: "c", loop: true)])"#, &[("c", &clip)], &[])
        .unwrap();
    let act = ch.action("run").unwrap();
    let mut q = EventQueue::<AnimEvent>::new(8, WhenFull::Reject);
    let mut pal = Palette::default();

    let mut p2 = Player::new(1, act);
    p2.step(Update::Full, &mut q);
    p2.render(f32::NAN, &mut pal);
    assert!(pal.rows().iter().flatten().flatten().all(|v| v.is_finite()), "NaN render alpha poisoned palette with NaN");

    let mut p3 = Player::new(1, act);
    p3.seek(f64::NAN);
    p3.render(0.5, &mut pal);
    assert!(pal.rows().iter().flatten().flatten().all(|v| v.is_finite()), "NaN seek poisoned palette with NaN");
}

#[test]
fn probe_story_zero_wrap_and_nan_voice_and_oob_choice() {
    let mut ranges = Vec::new();
    wrap_subtitle("Merhaba dünya", 0, &mut ranges);

    let d = TempDir::new("story-oob");
    make_minimal_story(
        d.path(),
        r#"(
            actors: [(id: "g", name: "n.g")],
            sounds: [(id: "vo")],
            events: ["go"],
            triggers: [(id: "t", on: Event("go"), do: [StartDialogue("d")])],
            dialogues: [(id: "d", nodes: [
                (id: "n1", speaker: "g", line: "l.1", voice: "vo", choices: [(line: "c.1")]),
            ])],
        )"#,
        r#"{ "n.g": "G", "l.1": "Hi", "c.1": "Ok" }"#,
    );
    let mut story = Story::load_dir(d.path()).unwrap();
    let vo = story.id(Space::Sound, "vo").unwrap();
    let go = story.id(Space::Event, "go").unwrap();
    story.set_sound_seconds(vo, f32::NAN);
    story.raise(go);
    story.step(&StoryInput { choose: Some(999), ..Default::default() });
    // After 10 seconds (600 steps), dialogue line "Hi" should have ended and opened choices (not stuck on NaN)
    for _ in 0..200 {
        story.step(&StoryInput { choose: Some(999), ..Default::default() });
        let _ = story.events.drain().count();
    }
    assert!(!story.choices().is_empty(), "NaN voice duration prevented dialogue line from advancing to choices");
}

#[test]
fn probe_audio_zero_rate_and_nan_samples_and_odd_buf() {
    // Probe: NaN samples in sound_from_mono
    let mut audio = Audio::offline(48_000);
    let bad = audio.sound_from_mono(&[f32::NAN; 256], 48_000);
    let _ = audio.play(&bad, PlayOptions::default());
    let out = audio.render(256).unwrap();
    assert!(out.iter().all(|s| s.is_finite()), "NaN input sample leaked NaN into mixer output");

    // Probe: odd length render_into buffer
    let mut odd = [0.0f32; 5];
    let _ = audio.render_into(&mut odd);

    // Probe: zero listener vectors
    let _ = audio.set_listener([0.0; 3], [0.0; 3], [0.0; 3]);
}

#[test]
fn offline_output_reports_the_clamped_rate() {
    let audio = Audio::offline(0);
    assert_eq!(
        audio.sample_rate(),
        audio.output().sample_rate,
        "output().sample_rate ({}) disagrees with sample_rate() ({})",
        audio.output().sample_rate,
        audio.sample_rate()
    );
}

#[test]
fn probe_story_zero_config_and_save_queue_and_ui_edge_cases() {
    // Story config with zero/negative values must fail with E0611
    for cfg in [
        "chars_per_line: 0",
        "lines_per_page: 0",
        "reading_cps: 0.0",
        "reading_cps: -5.0",
        "dialogue_stack: 0",
        "max_actions_per_step: 0",
    ] {
        let d = TempDir::new("story-bad-cfg");
        make_minimal_story(d.path(), &format!("(config: ({cfg}))"), "{}");
        assert!(Story::load_dir(d.path()).is_err(), "config ({cfg}) should be rejected");
    }

    // SaveStore queue full (> 8 different slots)
    let d_story = TempDir::new("save-q-story");
    make_minimal_story(d_story.path(), "(flags: [Bool(\"a\", false)])", "{}");
    let story = Story::load_dir(d_story.path()).unwrap();
    let d_save = TempDir::new("save-q-dir");
    let store: SaveStore<TestGame> = SaveStore::open_in(d_save.path(), "0.1.0").unwrap();
    let mut saw_full = false;
    for i in 0..32 {
        let name = format!("slot{i}");
        if store.checkpoint(&name, "cp", i, &story, TestGame { pos: [0.0; 3], hp: 100.0 }).is_err() {
            saw_full = true;
            break;
        }
    }
    store.flush();
    // (Queue may drain fast on worker thread, so we just assert no panic and clean flush.)
    let _ = saw_full;

    // UI: empty menu & malformed external image in raster
    let font = Font::load(DEFAULT_FONT, 360, false).unwrap();
    let mut ui = Ui::new(font, 640, 256);
    ui.clear();
    let mut state = angine_engine::ui::MenuState::default();
    let map =
        angine_engine::core::input::ActionMap::from_ron_str(include_str!("../src/ui/menu.ron"), "menu.ron").unwrap();
    let actions = angine_engine::ui::MenuActions::bind(&map).unwrap();
    let mut empty_items: [(&str, angine_engine::ui::Item<'_>); 0] = [];
    let activated = ui.menu(
        "Boş Menü",
        &mut empty_items,
        &mut state,
        &actions,
        angine_engine::ui::MenuInput {
            step: angine_engine::core::input::StepInput::default(),
            cursor: [f32::NAN, f32::NAN],
        },
    );
    assert!(activated.is_none());

    // Malformed external image in raster (1 byte for 4x4 RGBA8)
    ui.nine_slice(1, angine_engine::ui::Rect(0.0, 0.0, 64.0, 64.0), 4.0, 0.2, [255, 255, 255, 255]);
    let bad_img = angine_engine::ui::Image { width: 4, height: 4, rgba: &[0u8] };
    let pixels = ui.raster([0, 0, 0, 255], &[bad_img]);
    assert_eq!(pixels.len(), 640 * 360 * 4);
}

#[test]
fn probe_ui_zero_width_and_nan_prompt_and_lines() {
    let font = Font::load(DEFAULT_FONT, 360, false).unwrap();
    // Font::lines with 0, negative, NaN width
    let _a: Vec<_> = font.lines("Merhaba dünya", Size::Body, 0.0).collect();
    let _b: Vec<_> = font.lines("Merhaba dünya", Size::Body, -10.0).collect();
    let _c: Vec<_> = font.lines("Merhaba dünya", Size::Body, f32::NAN).collect();

    // Ui::new with width 0
    let mut ui0 = Ui::new(font, 0, 128);
    ui0.clear();
    ui0.crosshair();
    ui0.prompt("Test", f32::NAN);
    ui0.subtitle(Some("G"), ["Merhaba"]);
    assert!(
        ui0.vertices().iter().all(|v| v.pos[0].is_finite() && v.pos[1].is_finite()),
        "UI vertices contain NaN/Inf when width=0 or prompt progress=NaN"
    );
}

#[test]
fn probe_combat_health_nan_max() {
    let mut deaths = EventQueue::<Death>::new(4, WhenFull::Reject);
    let mut h = Health::new(0.0, 0.0);
    let hit = Damage {
        source: NOBODY,
        target: ObjectId::Moving(1),
        amount: 10.0,
        point: Vec3::ZERO,
        direction: Vec3::NEG_Z,
        impulse: 0.0,
        kind: 0,
    };
    let _ = h.apply(&hit, &mut deaths);
    let mut h_nan = Health::new(f32::NAN, f32::NAN);
    h_nan.tick();
    let _ = h_nan.apply(&hit, &mut deaths);
    assert!(h_nan.current().is_finite(), "Health::new(NaN, NaN) stays NaN");
}

// ============================================================================
// 5. AUDIO: malformed WAV/Ogg, invalid options, NaN, full voices & command ring
// ============================================================================

#[test]
fn audio_malformed_and_invalid_args_and_full_queues() {
    let mut audio = Audio::offline(48_000);

    // Malformed bytes
    for (i, bytes) in [
        &b""[..],
        &b"RIFF"[..],
        &b"OggS\x00\x01\x02"[..],
        &b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x02\x00\x10\x00data\x00\x00\x00\x00"[..],
    ]
    .iter()
    .enumerate()
    {
        assert!(audio.load_bytes(bytes, &format!("bad_{i}.wav")).is_err());
    }

    let tone: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
    let sound = audio.sound_from_mono(&tone, 48_000);

    // Empty mono sound
    let empty_sound = audio.sound_from_mono(&[], 48_000);
    let _ = audio.play(&empty_sound, PlayOptions::default());

    // Invalid PlayOptions (negative, out of range, NaN)
    let bad_opts = [
        PlayOptions { volume: -1.0, ..Default::default() },
        PlayOptions { volume: f32::NAN, ..Default::default() },
        PlayOptions { volume: 100.0, ..Default::default() },
        PlayOptions { pitch: 0.0, ..Default::default() },
        PlayOptions { pitch: -1.0, ..Default::default() },
        PlayOptions { pitch: f32::NAN, ..Default::default() },
        PlayOptions { pan: 2.0, ..Default::default() },
        PlayOptions { occlusion: -0.1, ..Default::default() },
        PlayOptions { occlusion: 1.5, ..Default::default() },
        PlayOptions::default().at([f32::NAN, 0.0, 0.0], 1.0, 10.0),
        PlayOptions::default().at([0.0, 0.0, 0.0], 10.0, 5.0),
    ];
    for (i, opts) in bad_opts.into_iter().enumerate() {
        assert!(audio.play(&sound, opts).is_err(), "bad_opts[{i}] must fail with E0908");
    }

    assert!(audio.set_bus_volume(Bus::Master, -1.0).is_err());
    assert!(audio.set_bus_volume(Bus::Master, f32::NAN).is_err());
    assert!(audio.set_listener([f32::NAN; 3], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]).is_err());

    // Overflow 32 voices -> steals/rejects cleanly
    let mut handles = Vec::new();
    for i in 0..48 {
        let h = audio
            .play(&sound, PlayOptions { volume: 0.2, priority: (i % 5) as u8, looping: true, ..Default::default() })
            .unwrap();
        handles.push(h);
    }
    let out = audio.render(512).unwrap();
    assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.001), "audio output must be finite and limited");
    let st = audio.stats();
    assert!(st.stolen > 0 || st.rejected_lowest > 0, "48 voices should trigger stealing or rejection");

    // Overflow 1024 command ring without rendering
    let mut saw_full = false;
    for _ in 0..1100 {
        if audio.set_volume(handles[0], 0.5).is_err() {
            saw_full = true;
            break;
        }
    }
    assert!(saw_full, "exceeding 1024 queued commands must return E0907");
    let _ = audio.render(64).unwrap();
    audio.update();
}

// ============================================================================
// 6. UI: invalid font, NaN/neg values, full quad capacity, huge Turkish text
// ============================================================================

#[test]
fn ui_invalid_and_overflow_and_turkish() {
    assert!(Font::load(b"not a font", 1080, false).is_err());
    assert!(Font::load(DEFAULT_FONT, 0, false).is_err());
    assert!(Font::load(DEFAULT_FONT, 9000, false).is_err());

    let font = Font::load(DEFAULT_FONT, 360, false).unwrap();
    // Tiny quad capacity -> overflow must be reported by ui.check() (E0851), never panic
    let mut tiny_ui = Ui::new(font, 640, 4);
    tiny_ui.clear();
    tiny_ui.crosshair();
    tiny_ui.subtitle(Some("Nöbetçi"), ["Işığı söndür, Çağrı.", "Öğleden sonra görüşürüz."]);
    assert!(tiny_ui.check().is_err(), "overflowing quad capacity must return E0851");

    // Huge Turkish text + NaN/negative prompt progress
    let font2 = Font::load(DEFAULT_FONT, 360, false).unwrap();
    let mut ui = Ui::new(font2, 640, 8192);
    ui.clear();
    ui.prompt("Çağrı: [E] Pasaportu ver", f32::NAN);
    ui.prompt("Negatif", -2.0);
    ui.prompt("Fazla", 5.0);
    let long_tr = "ĞÜŞİÖÇğüşiöç ".repeat(120);
    ui.subtitle(Some("Şükrü Öğütçü"), [long_tr.as_str(), "İkinci satır çğıöşüÇĞIÖŞÜ"]);
    let choices = [
        UiChoice { label: long_tr.as_str(), disabled: None },
        UiChoice { label: "Kilitli seçenek", disabled: Some("Pasaport eksik, üzgünüz") },
    ];
    ui.choices(&choices, 0);
    // Should not panic; check may succeed or report E0851 if capacity exceeded
    let _ = ui.check();
}

// ============================================================================
// 7. DETERMINISM + ZERO ALLOCATION PER STEP (long seeded run x2)
// ============================================================================

#[derive(Debug, PartialEq)]
struct RunSummary {
    story_count: i32,
    health: f32,
    anim_events: u64,
    audio_hash: u64,
    ui_verts: usize,
    max_step_allocs: u64,
}

fn run_seeded_sim(seed: u64, steps: u32) -> RunSummary {
    let d_story = TempDir::new("det-story");
    make_minimal_story(
        d_story.path(),
        r#"(
            flags: [Int("hits", 0)],
            actors: [(id: "g", name: "n.g")],
            events: ["ping"],
            triggers: [
                (id: "t_ping", on: Event("ping"), repeat: 0.0, do: [Add("hits", 1)]),
                (id: "t_zone", on: Enter(Box(min: (-2, -2, -2), max: (2, 2, 2))), repeat: 0.5, do: [Bark("g", "l.bark")]),
            ],
        )"#,
        r#"{ "n.g": "Nöbetçi", "l.bark": "Dikkatli ol, Çağrı!" }"#,
    );
    let mut story = Story::load_dir(d_story.path()).unwrap();
    let ev_ping = story.id(Space::Event, "ping").unwrap();
    let fl_hits = story.id(Space::Flag, "hits").unwrap();

    let d_items = TempDir::new("det-items");
    fs::write(
        d_items.path().join("pistol.ron"),
        r#"(
            model: "pistol", socket: "hand_r",
            clips: { "draw": "c", "idle": "c", "use": "c", "reload": "c", "holster": "c" },
            use: Shoot(damage: 5.0, kind: "bullet", interval: 0.15, magazine: 12, reserve: 120, speed: 60.0, spread: 0.05),
        )"#,
    )
    .unwrap();
    let clips = [ClipInfo { name: "c", seconds: 0.2, markers: Markers::default() }];
    let names = Names {
        models: &["pistol"],
        sockets: &["hand_r"],
        sounds: &[],
        clips: &clips,
        kinds: &["bullet"],
        events: &[],
    };
    let items = ItemSet::load_dir(d_items.path(), &names).unwrap();
    let pistol = items.get("pistol").unwrap();

    let rig = Skeleton::new(
        vec![Bone { name: "root".into(), parent: None, rest: Transform::IDENTITY, inverse_bind: Mat4::IDENTITY }],
        vec![],
    )
    .unwrap();
    let anim_clip = Clip::new(
        &rig,
        0.5,
        &[Tracks {
            translation: vec![(0.0, Vec3::ZERO), (0.5, Vec3::new(0.0, 0.3, 0.0))],
            rotation: vec![],
            scale: vec![],
        }],
    )
    .unwrap();
    let ch = Character::parse(
        "c.ron",
        r#"(actions: [(name: "walk", clip: "c", loop: true, events: [(time: 0.25, event: "step")])])"#,
        &[("c", &anim_clip)],
        &["step"],
    )
    .unwrap();
    let mut player = Player::new(1, ch.action("walk").unwrap());
    let mut palette = Palette::default();

    let mut audio = Audio::offline(48_000);
    let tone: Vec<f32> = (0..2400).map(|i| (i as f32 * 0.06).sin() * 0.25).collect();
    let sound = audio.sound_from_mono(&tone, 48_000);
    let mut audio_buf = vec![0.0f32; 800 * 2]; // 1/60s stereo, preallocated!

    let font = Font::load(DEFAULT_FONT, 360, false).unwrap();
    let mut ui = Ui::new(font, 640, 2048);

    let world = StaticWorld::default();
    let targets = [Collider::new(1, Shape::cuboid(Vec3::splat(1.0)).unwrap(), Pose::at(Vec3::new(0.0, 0.0, -3.0)))];
    let scene = Scene { world: &world, moving: &targets };

    let mut gun = Weapon::new(pistol, seed);
    let mut ballistics = Ballistics::new(seed ^ 0x9e3779b9);
    let mut health = Health::new(1000.0, 0.0);
    let mut damage = EventQueue::<Damage>::new(64, WhenFull::Reject);
    let mut deaths = EventQueue::<Death>::new(16, WhenFull::Reject);
    let mut anim_events = EventQueue::<AnimEvent>::new(64, WhenFull::Reject);

    let mut rng = Rng::new(seed);
    let mut anim_event_count = 0u64;
    let mut audio_hash = 0xcbf29ce484222325u64;
    let mut max_step_allocs = 0u64;
    let mut last_ui_verts = 0usize;

    for step in 0..steps {
        let px = rng.range(-4.0, 4.0);
        let pz = rng.range(-4.0, 4.0);
        let do_ping = rng.next_u64() % 11 == 0;
        let do_fire = rng.next_u64() % 7 == 0;
        let do_reload = rng.next_u64() % 53 == 0;

        measure::section_begin();

        if do_ping {
            story.raise(ev_ping);
        }
        story.step(&StoryInput { player: [px, 0.0, pz], ..Default::default() });
        for _ in story.events.drain() {}

        let out = gun.step(
            pistol,
            WeaponInput { draw: step == 0, use_pressed: do_fire, reload: do_reload, ..Default::default() },
        );
        if out.fire {
            ballistics.fire(scene, pistol, Vec3::ZERO, Vec3::NEG_Z, NOBODY, &mut damage);
            let _ = audio.play(&sound, PlayOptions { volume: 0.4, bus: Bus::Effects, ..Default::default() });
        }
        ballistics.step(scene, &mut damage);
        health.tick();
        for hit in damage.drain() {
            if hit.target == ObjectId::Moving(1) {
                let _ = health.apply(&hit, &mut deaths);
            }
        }

        player.step(Update::Full, &mut anim_events);
        player.render(0.5, &mut palette);
        anim_event_count += anim_events.drain().count() as u64;

        audio.render_into(&mut audio_buf).unwrap();
        audio.update();

        ui.clear();
        ui.crosshair();
        if let Some((sp, lines)) = story.subtitle() {
            ui.subtitle(sp.map(|id| story.actor_name(id)), lines);
        }
        let _ = ui.check();
        last_ui_verts = ui.vertices().len();

        let allocs = measure::section_end();
        max_step_allocs = max_step_allocs.max(allocs);

        // Hash audio outside allocation section (pure arithmetic anyway)
        for &s in audio_buf.iter().step_by(32) {
            audio_hash ^= u64::from(s.to_bits());
            audio_hash = audio_hash.wrapping_mul(0x100000001b3);
        }
    }

    RunSummary {
        story_count: story.flag(fl_hits),
        health: health.current(),
        anim_events: anim_event_count,
        audio_hash,
        ui_verts: last_ui_verts,
        max_step_allocs,
    }
}

#[test]
fn determinism_and_zero_allocs_per_step() {
    let a = run_seeded_sim(0xDEAD_BEEF_CAFE_1234, 600);
    let b = run_seeded_sim(0xDEAD_BEEF_CAFE_1234, 600);
    assert_eq!(a, b, "seeded 600-step simulation must be bit-for-bit identical");
    assert_eq!(a.max_step_allocs, 0, "step loop must allocate 0 bytes on heap, got {}", a.max_step_allocs);
}
