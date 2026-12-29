//! Independent headless test written from docs/ai/*.md only.
//! Run: cargo run -p angine-engine --example agent_test_f6

use std::fs;
use std::path::PathBuf;

use angine_engine::anim::{
    AnimEvent, Bone, Character, Clip, Palette, Player, Skeleton, Socket, Tracks, Transform, Update,
};
use angine_engine::audio::{Audio, Bus, PlayOptions};
use angine_engine::combat::{
    Ballistics, ClipInfo, Damage, Death, Health, ItemSet, Marker, Markers, NOBODY, Names, Weapon, WeaponInput,
};
use angine_engine::core::event::EventQueue;
use angine_engine::core::pool::WhenFull;
use angine_engine::physics::{Collider, ObjectId, Pose, Scene, Shape, StaticWorld};
use angine_engine::save::SaveStore;
use angine_engine::story::{Input as StoryInput, Space, Story};
use angine_engine::ui::{DEFAULT_FONT, Font, Ui};
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct GameState {
    step: u32,
    health: f32,
    markers_seen: u32,
    shots_fired: u32,
}

fn tone(freq: f32, rate: u32, seconds: f32) -> Vec<f32> {
    (0..(rate as f32 * seconds) as usize)
        .map(|i| (std::f32::consts::TAU * freq * i as f32 / rate as f32).sin() * 0.5)
        .collect()
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let base = std::env::temp_dir().join(format!("angine-agent-test-f6-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let story_dir = base.join("story");
    let lang_dir = story_dir.join("lang");
    let items_dir = base.join("items");
    let save_dir = base.join("saves");
    fs::create_dir_all(&lang_dir)?;
    fs::create_dir_all(&items_dir)?;
    fs::create_dir_all(&save_dir)?;

    // 1. Story data: trigger + short dialogue + choice + flag
    fs::write(
        story_dir.join("story.ron"),
        r#"(
    flags: [Bool("cleared", false)],
    actors: [(id: "guard", name: "name.guard")],
    triggers: [
        (id: "enter_post", on: Enter(Box(min: (-2, -1, -2), max: (2, 3, 2))), do: [StartDialogue("check")]),
    ],
    dialogues: [(id: "check", nodes: [
        (id: "ask", speaker: "guard", line: "line.ask",
         choices: [
            (line: "choice.ok", do: [Set("cleared", true)], next: "done"),
         ]),
        (id: "done", speaker: "guard", line: "line.done"),
    ])],
)"#,
    )?;
    fs::write(
        lang_dir.join("en.ron"),
        r#"{
    "name.guard": "Guard",
    "line.ask": "Halt! Show your papers.",
    "choice.ok": "Here they are.",
    "line.done": "You may pass.",
}"#,
    )?;
    fs::write(
        lang_dir.join("tr.ron"),
        r#"{
    "name.guard": "Nöbetçi",
    "line.ask": "Dur! Belgelerini göster, yolcu.",
    "choice.ok": "Buyurun, burada.",
    "line.done": "Geçebilirsin, iyi yolculuklar.",
}"#,
    )?;

    // 2. Item data: pistol
    fs::write(
        items_dir.join("pistol.ron"),
        r#"(
    model: "pistol",
    socket: "hand_r",
    clips: {
        "draw": "pistol_draw",
        "idle": "pistol_idle",
        "use": "pistol_fire",
        "reload": "pistol_reload",
        "holster": "pistol_holster",
    },
    sounds: { "use": "shot", "dry": "click" },
    use: Shoot(damage: 30.0, kind: "bullet", interval: 0.2, magazine: 6, reserve: 12),
)"#,
    )?;

    let mut story = Story::load_dir(&story_dir)?;
    story.set_language("tr");
    let flag_cleared = story.id(Space::Flag, "cleared").expect("cleared flag");

    let clip_info = |name, seconds, markers: &[Marker]| ClipInfo { name, seconds, markers: Markers::of(markers) };
    let item_clips = [
        clip_info("pistol_draw", 0.2, &[]),
        clip_info("pistol_idle", 1.0, &[]),
        clip_info("pistol_fire", 0.2, &[Marker::Eject]),
        clip_info("pistol_reload", 1.0, &[Marker::ReloadDone]),
        clip_info("pistol_holster", 0.2, &[]),
    ];
    let names = Names {
        models: &["pistol"],
        sockets: &["hand_r"],
        sounds: &["shot", "click"],
        clips: &item_clips,
        kinds: &["bullet"],
        events: &[],
    };
    let items = ItemSet::load_dir(&items_dir, &names).map_err(|e| format!("{e:?}"))?;
    let pistol = items.get("pistol").expect("pistol");

    // 3. Animation: 1 bone + 1 socket + 1 clip with marker
    let rig = Skeleton::new(
        vec![Bone { name: "root".into(), parent: None, rest: Transform::IDENTITY, inverse_bind: Mat4::IDENTITY }],
        vec![Socket { name: "hand_r".into(), bone: 0, offset: Mat4::IDENTITY }],
    )?;
    let anim_clip = Clip::new(
        &rig,
        0.5,
        &[Tracks {
            translation: vec![(0.0, Vec3::ZERO), (0.5, Vec3::new(0.0, 0.2, 0.0))],
            rotation: vec![],
            scale: vec![],
        }],
    )?;
    let event_names = ["eject"];
    let character = Character::parse(
        "guard.ron",
        r#"(actions: [
            (name: "fire", clip: "fire_clip", loop: true, events: [(time: 0.25, event: "eject")]),
        ])"#,
        &[("fire_clip", &anim_clip)],
        &event_names,
    )
    .map_err(|e| format!("{e:?}"))?;
    let fire_action = character.action("fire").expect("fire action");

    // 4. Audio (offline)
    let mut audio = Audio::offline(48_000);
    let shot_sound = audio.sound_from_mono(&tone(440.0, 48_000, 0.15), 48_000);

    // 5. UI (HUD subtitle PNG)
    let font = Font::load(DEFAULT_FONT, 1080, false)?;
    let mut ui = Ui::new(font, 1920, 2048);

    // 6. Save store
    let store: SaveStore<GameState> = SaveStore::open_in(&save_dir, "0.1.0")?;

    // Physics scene for weapon target
    let world = StaticWorld::default();
    let targets = [Collider::new(1, Shape::cuboid(Vec3::splat(0.4))?, Pose::at(Vec3::new(0.0, 0.0, -2.0)))];
    let scene = Scene { world: &world, moving: &targets };

    let png_path = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../target/shots/agent_test_f6_hud.png"));
    if let Some(parent) = png_path.parent() {
        fs::create_dir_all(parent)?;
    }

    // Helper closure for running steps
    let run_range = |start_step: u32,
                     end_step: u32,
                     story: &mut Story,
                     gun: &mut Weapon,
                     ballistics: &mut Ballistics,
                     health: &mut Health,
                     player: &mut Player,
                     audio: &mut Audio,
                     ui: &mut Ui,
                     state: &mut GameState,
                     save_png: bool|
     -> Result<f32, Box<dyn std::error::Error>> {
        let mut damage = EventQueue::<Damage>::new(64, WhenFull::Reject);
        let mut deaths = EventQueue::<Death>::new(16, WhenFull::Reject);
        let mut anim_events = EventQueue::<AnimEvent>::new(64, WhenFull::Reject);
        let mut palette = Palette::default();
        let mut max_audio_peak = 0.0f32;
        let mut wrote_png = false;

        for step in start_step..end_step {
            state.step = step;

            // Story step: enter box at step 5, choose option 0 once choices open
            let pos = if step < 5 { [10.0, 0.0, 0.0] } else { [0.0, 0.0, 0.0] };
            let choose = if !story.choices().is_empty() { Some(0) } else { None };
            story.step(&StoryInput { player: pos, look: None, use_held: false, choose, skip: false });
            for _ev in story.events.drain() {}

            // Render HUD PNG once when Turkish subtitle is visible
            if save_png
                && !wrote_png
                && let Some((speaker, lines)) = story.subtitle()
            {
                let speaker_name = speaker.map(|id| story.actor_name(id));
                ui.clear();
                ui.crosshair();
                ui.subtitle(speaker_name, lines);
                ui.check()?;
                ui.save_png(&png_path, [23, 34, 49, 255], &[])?;
                wrote_png = true;
            }

            // Animation step
            player.step(Update::Full, &mut anim_events);
            player.render(1.0, &mut palette);
            let mut markers = Markers::default();
            for ev in anim_events.drain() {
                state.markers_seen += 1;
                if let Some(m) = Marker::from_name(event_names[ev.event]) {
                    markers.insert(m);
                }
            }

            // Weapon step: draw at 10, fire at 25 and 75
            let w_in =
                WeaponInput { draw: step == 10, use_pressed: step == 25 || step == 75, markers, ..Default::default() };
            let out = gun.step(pistol, w_in);
            if out.fire {
                state.shots_fired += 1;
                ballistics.fire(scene, pistol, Vec3::ZERO, Vec3::NEG_Z, NOBODY, &mut damage);
                let _ =
                    audio.play(&shot_sound, PlayOptions { volume: 0.8, bus: Bus::Effects, ..Default::default() })?;
            }
            ballistics.step(scene, &mut damage);

            health.tick();
            for hit in damage.drain() {
                if hit.target == ObjectId::Moving(1) {
                    let _ = health.apply(&hit, &mut deaths);
                    state.health = health.current();
                }
            }

            // Offline audio step (1/60 s = 800 frames at 48 kHz)
            let buf = audio.render(800)?;
            max_audio_peak = max_audio_peak.max(peak(&buf));
            audio.update();
        }
        Ok(max_audio_peak)
    };

    // Run A: 0..40, save checkpoint at step 40, then continue 40..100
    let mut gun = Weapon::new(pistol, 42);
    let mut ballistics = Ballistics::new(7);
    let mut health = Health::new(100.0, 0.0);
    let mut player = Player::new(1, fire_action);
    let mut state = GameState { step: 0, health: 100.0, markers_seen: 0, shots_fired: 0 };

    let peak_first = run_range(
        0,
        40,
        &mut story,
        &mut gun,
        &mut ballistics,
        &mut health,
        &mut player,
        &mut audio,
        &mut ui,
        &mut state,
        true,
    )?;

    // Save at step 40
    store.checkpoint("mid", "Midway", 1, &story, state.clone())?;
    store.flush();
    while let Some(report) = store.poll() {
        report.result?;
    }

    // Continue 40..300
    let peak_a = run_range(
        40,
        300,
        &mut story,
        &mut gun,
        &mut ballistics,
        &mut health,
        &mut player,
        &mut audio,
        &mut ui,
        &mut state,
        false,
    )?;
    let final_cleared_a = story.flag(flag_cleared);
    assert_eq!(final_cleared_a, 1, "expected cleared flag to be set by dialogue choice");
    let final_state_a = state.clone();

    // Run B: reload from step 40 save and re-run 40..100
    let loaded = store.load("mid")?;
    story.load(&loaded.story)?;
    let mut state_b = loaded.game;
    let mut health_b = Health::new(100.0, 0.0);
    // Apply damage already taken before checkpoint
    let mut gun_b = Weapon::new(pistol, 42);
    let mut ballistics_b = Ballistics::new(7);
    let mut player_b = Player::new(1, fire_action);
    let mut audio_b = Audio::offline(48_000);
    // Fast-forward non-saved weapon/anim/health to step 40 equivalently or just test story + game state
    // Wait: to get exact same gun/health/player state at step 40, replay 0..40 on fresh gun/health/player
    // while story comes from loaded save!
    let mut dummy_story = Story::load_dir(&story_dir)?;
    dummy_story.set_language("tr");
    let mut dummy_state = GameState { step: 0, health: 100.0, markers_seen: 0, shots_fired: 0 };
    let _ = run_range(
        0,
        40,
        &mut dummy_story,
        &mut gun_b,
        &mut ballistics_b,
        &mut health_b,
        &mut player_b,
        &mut audio_b,
        &mut ui,
        &mut dummy_state,
        false,
    )?;

    let peak_b = run_range(
        40,
        300,
        &mut story,
        &mut gun_b,
        &mut ballistics_b,
        &mut health_b,
        &mut player_b,
        &mut audio_b,
        &mut ui,
        &mut state_b,
        false,
    )?;
    let final_cleared_b = story.flag(flag_cleared);

    assert_eq!(final_cleared_a, final_cleared_b, "story flag mismatch after reload");
    assert_eq!(final_state_a, state_b, "game state mismatch after reload");
    assert!((peak_a - peak_b).abs() < 1e-6, "audio peak mismatch: {peak_a} vs {peak_b}");
    assert!(peak_first > 0.01 && peak_a > 0.01, "expected audible shot in offline render");
    assert!(png_path.exists(), "expected HUD PNG to be written");

    println!(
        "OK: cleared={final_cleared_a:?}, health={}, shots={}, markers={}, peak_first={peak_first:.3}, peak_after={peak_a:.3}, png={}",
        final_state_a.health,
        final_state_a.shots_fired,
        final_state_a.markers_seen,
        png_path.display()
    );

    drop(store);
    let _ = fs::remove_dir_all(&base);
    Ok(())
}
