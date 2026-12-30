//! What a story and data files of another game make the first-person kit do: attacks, death, camera, fades, events.
//! The level and the models are those of the test world, the data files a changed copy.

mod common;

use std::path::{Path, PathBuf};

use common::{Driver, root};
use glam::Vec3;
use story_engine::combat::Damage;
use story_engine::core::error::Errors;
use story_engine::core::input::StepInput;
use story_engine::fps::{FirstPerson, Game, Pad, Rules, Saved, Stage};
use story_engine::physics::Pose;

/// Writes down what it is told.
#[derive(Default)]
struct Notes {
    said: Vec<String>,
    starts: u32,
    survives: bool,
    /// Raised before the next step of the stage.
    raise: Option<&'static str>,
    refuse: bool,
}

impl Rules for Notes {
    fn start(&mut self, _: &mut Stage) -> Result<(), Errors> {
        self.starts += 1;
        Ok(())
    }
    fn step(&mut self, stage: &mut Stage, _: Pad) {
        if let Some(name) = self.raise.take() {
            let event = stage.event(name).unwrap();
            stage.raise(event);
        }
    }
    fn hit(&mut self, stage: &mut Stage, prop: usize, _: &Damage) {
        self.said.push(format!("hit {}", stage.props[prop].name));
    }
    fn interacted(&mut self, _: &mut Stage, name: &str) {
        self.said.push(format!("used {name}"));
    }
    fn event(&mut self, _: &mut Stage, name: &str) {
        self.said.push(format!("event {name}"));
    }
    fn died(&mut self, _: &mut Stage) -> bool {
        self.said.push("died".into());
        self.survives
    }
    fn save(&self, out: &mut Saved) {
        out.set(self.said.len());
    }
    fn load(&mut self, _: &mut Stage, saved: &Saved) -> Result<(), Errors> {
        let _: usize = saved.get()?;
        if self.refuse {
            return Err(story_engine::fps::level::fail("notes", "refused", "none").into());
        }
        Ok(())
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// The data of the test world with (file, old, new) changes.
fn data(name: &str, edits: &[(&str, &str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("kit-{name}-{}", std::process::id()));
    copy_dir(&root().join("data"), &dir);
    for (file, old, new) in edits {
        let path = dir.join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(old), "{file} has no `{old}`");
        std::fs::write(path, text.replacen(old, new, 1)).unwrap();
    }
    dir
}

fn paks() -> PathBuf {
    // Packs what is missing.
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| drop(Driver::new()));
    root().join("../target/test-dunyasi/plain")
}

fn game(name: &str, edits: &[(&str, &str, &str)]) -> Game<Notes> {
    let stage = Stage::load(&data(name, edits), &paks()).unwrap_or_else(|e| panic!("{e}"));
    let mut game = Game::new(stage, Notes::default()).unwrap_or_else(|e| panic!("{e}"));
    let saves = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("kit-saves-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&saves);
    game.set_save_dir(&saves, "0.1.0").unwrap();
    game
}

fn problems(name: &str, edits: &[(&str, &str, &str)]) -> String {
    Stage::load(&data(name, edits), &paks()).err().unwrap_or_else(|| panic!("{name} loads")).to_string()
}

fn wait(game: &mut Game<Notes>, steps: u32) {
    (0..steps).for_each(|_| game.step(&StepInput::default()));
}

fn press(game: &Game<Notes>, action: &str) -> StepInput {
    let bit = 1u64 << game.action_map().action_names().iter().position(|a| a == action).unwrap();
    StepInput { held: bit, pressed: bit, ..StepInput::default() }
}

fn stand(game: &mut Game<Notes>, at: Vec3) {
    let walker = &mut game.stage.walker;
    (walker.player.position, walker.previous_feet) = (at, at);
}

/// The guard attacks whoever they see, for a third of the health.
const HOSTILE: (&str, &str, &str) = (
    "npcs/npc_guard.ron",
    "look: (distance: 6.0, angle: 1.6),",
    "sight: (distance: 8.0, angle: 3.0), attack: (range: 2.0, every: 0.5, damage: 34.0),
     reactions: [(on: Seen, do: Attack)],",
);
const BESIDE: Vec3 = Vec3::new(10.0, 0.0, 9.6);

#[test]
fn an_attack_hurts_and_death_goes_back_to_the_start_without_a_checkpoint() {
    let mut g = game("strike", &[HOSTILE]);
    let start = g.stage.walker.player.position;
    stand(&mut g, BESIDE);
    let mut healths = vec![100.0];
    for _ in 0..600 {
        wait(&mut g, 1);
        let health = g.stage.health.current();
        if healths.last() != Some(&health) {
            healths.push(health);
        }
        if g.rules.starts == 2 {
            break;
        }
    }
    assert_eq!(healths, [100.0, 66.0, 32.0, 100.0]);
    assert_eq!((g.rules.starts, g.rules.said.as_slice()), (2, ["died".to_owned()].as_slice()));
    assert_eq!((g.stage.walker.player.position, g.stage.steps), (start, 0));
}

#[test]
fn what_stands_between_stops_an_attack() {
    let mut g = game("wall", &[HOSTILE]);
    stand(&mut g, BESIDE);
    for _ in 0..300 {
        if g.stage.health.current() < 100.0 {
            break;
        }
        wait(&mut g, 1);
    }
    assert!(g.stage.health.current() < 100.0);
    // A crate between them is in the way.
    let crate_01 = g.stage.prop("crate_01").unwrap();
    let body = g.stage.props[crate_01].prop.body.unwrap();
    let health = g.stage.health.current();
    let mut blocked = 0;
    for _ in 0..90 {
        stand(&mut g, BESIDE);
        let between = (g.stage.npcs.position(0) + BESIDE) * 0.5 + Vec3::Y * 1.1;
        g.stage.bodies.teleport(body, story_engine::physics::Pose::at(between));
        wait(&mut g, 1);
        blocked += u32::from(g.stage.npcs.strike(0).is_some());
    }
    assert_eq!(g.stage.health.current(), health);
    assert!(blocked >= 2, "{blocked} attacks");
}

#[test]
fn death_goes_back_to_the_checkpoint_also_after_a_load_in_a_new_session() {
    let edits = [HOSTILE];
    let mut g = game("death", &edits);
    stand(&mut g, Vec3::new(0.0, 0.0, 9.0));
    wait(&mut g, 5);
    assert_eq!(g.stage.checkpoints, 1);
    let kill = |g: &mut Game<Notes>| {
        stand(g, BESIDE);
        let starts = g.rules.starts;
        for _ in 0..600 {
            wait(g, 1);
            if g.rules.said.last().is_some_and(|s| s == "died") {
                break;
            }
        }
        assert_eq!(g.rules.said, ["died"]);
        g.rules.said.clear();
        assert_eq!(g.rules.starts, starts, "started over");
        assert!(g.stage.walker.player.position.distance(Vec3::new(0.0, 0.0, 9.0)) < 0.5);
        assert_eq!((g.stage.health.current(), g.stage.checkpoints), (100.0, 1));
    };
    kill(&mut g);
    // The same folder, another run of the program.
    let saves = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("kit-saves-death-{}", std::process::id()));
    let mut next = Game::new(Stage::load(&data("death", &edits), &paks()).unwrap(), Notes::default()).unwrap();
    next.set_save_dir(&saves, "0.1.0").unwrap();
    assert!(next.load_checkpoint());
    kill(&mut next);
    // Started over on purpose: the old checkpoint is not where this run came from.
    next.reset();
    stand(&mut next, BESIDE);
    let starts = next.rules.starts;
    for _ in 0..600 {
        wait(&mut next, 1);
        if next.rules.starts > starts {
            return;
        }
    }
    panic!("the player did not go back to the start");
}

#[test]
fn rules_may_keep_a_dead_player_and_a_dead_one_is_not_saved() {
    let mut g = game("ghost", &[HOSTILE]);
    g.rules.survives = true;
    stand(&mut g, BESIDE);
    wait(&mut g, 400);
    assert_eq!(g.rules.said, ["died"]);
    assert!(g.stage.health.is_dead());
    stand(&mut g, Vec3::new(0.0, 0.0, 9.0));
    wait(&mut g, 5);
    assert_eq!(g.stage.checkpoints, 0, "a save nobody can live on with");
}

const SHOW: (&str, &str, &str) = (
    "story/story.ron",
    "    triggers: [",
    r#"    sequences: [(id: "show", tracks: [[Lock, Camera("route_01"), FadeOut(0.5), Wait(1.0), FadeIn(0.5),
        Wait(0.5), Sound("boom"), Unlock]])],
    sounds: [(id: "boom")], cameras: ["route_01"],
    triggers: [
        (id: "show", on: Event("start_show"), do: [StartSequence("show")]),"#,
);
const EVENTS: (&str, &str, &str) = ("story/story.ron", "events: [", r#"events: ["start_show", "boom", "#);

#[test]
fn the_story_takes_the_camera_fades_and_gives_both_back() {
    let mut g = game("show", &[EVENTS, SHOW]);
    wait(&mut g, 30);
    let mut feet = g.stage.walker.player.position;
    g.rules.raise = Some("start_show");
    let walk = {
        let axis = g.action_map().axis_names().iter().position(|a| a == "move_y").unwrap();
        let mut input = StepInput::default();
        input.axes[axis] = 1.0;
        input
    };
    let mut darkest: f32 = 0.0;
    let mut saved = None;
    for n in 0..100 {
        g.step(&walk);
        darkest = darkest.max(g.stage.fade.0);
        if n == 10 {
            // Come to a stop.
            feet = g.stage.walker.player.position;
        }
        if n == 20 {
            assert!(g.stage.camera.is_some() && g.stage.fade.0 > 0.2 && g.stage.fade.0 < 1.0);
            let text = serde_json::to_vec(&(g.save(), g.stage.story.save())).unwrap();
            saved = Some((text, g.stage.fade.0));
        }
    }
    let level = &g.stage.content.level;
    let node = story_engine::fps::level::spawn(level, "route_01").unwrap().node;
    assert_eq!(g.stage.camera, Some(level.node_world(node)));
    assert_eq!(darkest, 1.0);
    assert!(g.stage.walker.player.position.distance(feet) < 0.01, "walked while the story had control");
    (0..100).for_each(|_| g.step(&walk));
    assert_eq!((g.stage.camera, g.stage.fade.0), (None, 0.0));
    assert!(g.stage.walker.player.position.distance(feet) > 0.5);
    // Rules hear an event they raised in `step` like any other.
    assert_eq!(g.rules.said, ["event start_show"]);
    // In the middle of it, saved and loaded.
    let (text, darkness) = saved.unwrap();
    let (stage, story) = serde_json::from_slice(&text).unwrap();
    g.resume(&stage, &story).unwrap();
    assert_eq!(g.stage.fade.0, darkness);
    assert!(g.stage.camera.is_some());
    wait(&mut g, 200);
    assert_eq!((g.stage.camera, g.stage.fade.0), (None, 0.0));
}

#[test]
fn a_load_the_rules_refuse_changes_nothing() {
    let mut g = game("refuse", &[]);
    stand(&mut g, Vec3::new(0.0, 0.0, 9.0));
    wait(&mut g, 60);
    let before = g.snapshot();
    g.rules.refuse = true;
    assert!(!g.load_checkpoint());
    assert_eq!(g.snapshot(), before);
}

#[test]
fn typos_are_reported_together_with_the_closest_name() {
    let text = problems(
        "typo-mirror",
        &[
            ("stage.ron", "timings: true", r#"timings: true, mirrors: {"gras": (0.1, 0.1, 0.0)}"#),
            ("tables/materials.ron", "dust_glass", "dust_glas"),
        ],
    );
    assert!(text.contains("`gras`") && text.contains("did you mean `grass`"), "{text}");
    assert!(text.contains("`dust_glas`") && text.contains("did you mean `dust_glass`"), "{text}");
    let cases: [(&str, &str, &str, &[&str]); 9] = [
        ("slot", r#""pistol""#, r#""pistl""#, &["`pistl`", "did you mean `pistol`"]),
        ("prop", r#""crate""#, r#""crat""#, &["`crat`", "did you mean `crate_01`"]),
        ("level", r#""test_world""#, r#""test_word""#, &["test_word", "did you mean `test_world`"]),
        ("model", r#""boat""#, r#""boot""#, &["boot", "did you mean `boat`"]),
        ("field", "timings", "timing", &["timing", "timings"]),
        ("kind", "Still", "Stil", &["Stil", "Still"]),
        ("speed", "timings: true", "walk_speed: -3.0", &["walk_speed", "-3"]),
        ("health", "timings: true", "health: -1.0", &["health", "-1"]),
        ("density", "density: 120.0", "density: 0.0", &["ball", "density"]),
    ];
    let mut wrong = Vec::new();
    for (name, old, new, needles) in cases {
        let dir = data(&format!("typo-{name}"), &[("stage.ron", old, new)]);
        match Stage::load(&dir, &paks()) {
            Ok(_) => wrong.push(format!("{name}: loads")),
            Err(e) => {
                let text = e.to_string();
                if !needles.iter().all(|n| text.contains(n)) || !text.starts_with('E') {
                    wrong.push(format!("{name}: {text}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_event_of_the_story_sets_off_charges_and_breaks_things() {
    let trigger = (
        "story/story.ron",
        "    triggers: [",
        r#"    triggers: [
        (id: "ruin", on: Event("start_show"), do: [Emit("boom"), Emit("glass_broken")]),"#,
    );
    let fuse = ("explosives/barrel.ron", "triggers: [Damage]", r#"triggers: [Damage, Event("boom")]"#);
    let mut g = game("events", &[EVENTS, trigger, fuse]);
    wait(&mut g, 10);
    let charges = g.stage.explosives.iter().count();
    assert!(charges > 0);
    let broken = |g: &Game<Notes>| (0..g.stage.breakables.len()).filter(|&i| g.stage.fractures.detached(i) > 0).count();
    assert_eq!(broken(&g), 0);
    g.rules.raise = Some("start_show");
    wait(&mut g, 60);
    assert_eq!(g.stage.explosives.iter().count(), 0);
    for name in ["event start_show", "event boom", "event glass_broken"] {
        assert_eq!(g.rules.said.iter().filter(|s| *s == name).count(), 1, "{name}: {:?}", g.rules.said);
    }
    assert!(broken(&g) > 0);
}

#[test]
fn a_mine_that_stands_still_can_be_saved_after_it_went_off() {
    let still = ("stage.ron", r#"name: "barrel", as: Carry"#, r#"name: "barrel", as: Still"#);
    let mut g = game("mine", &[still]);
    let barrel = g.stage.explosives.iter().next().unwrap().0;
    g.stage.explosives.detonate(barrel);
    wait(&mut g, 60);
    let (save, story) = (g.save(), g.stage.story.save());
    g.resume(&save, &story).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn a_save_keeps_props_that_the_rules_moved_or_took_away() {
    let mut g = game("moved", &[]);
    let [moved, gone, door] = ["crate_07", "crate_08", "door_01"].map(|n| g.stage.prop(n).unwrap());
    for i in [moved, gone, door] {
        g.stage.bodies.despawn(g.stage.props[i].prop.body.unwrap());
    }
    let mut desc = g.stage.props[moved].prop.desc.clone();
    desc.pose = Pose::at(Vec3::new(0.0, 0.31, 9.0));
    g.stage.props[moved].prop.body = Some(g.stage.bodies.spawn(&desc).unwrap());
    wait(&mut g, 60);
    let (save, story) = (g.save(), g.stage.story.save());
    let before = g.snapshot();
    g.reset();
    g.resume(&save, &story).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(g.snapshot(), before);
    let body = |i: usize| g.stage.props[i].prop.body.and_then(|h| g.stage.bodies.get(h));
    assert!(body(moved).unwrap().pose().position().distance(Vec3::new(0.0, 0.3, 9.0)) < 0.1);
    assert!(body(gone).is_none() && body(door).is_none());
    wait(&mut g, 60);
}

#[test]
fn a_game_without_reset_and_load_keys_plays() {
    let mut g = game(
        "keys",
        &[
            ("input.ron", r#""reset": [Key(F5), Pad(Select)],"#, ""),
            ("input.ron", r#""load": [Key(F9), Pad(Mode)],"#, ""),
        ],
    );
    let jump = press(&g, "jump");
    wait(&mut g, 30);
    let y = g.stage.walker.player.position.y;
    g.step(&jump);
    wait(&mut g, 5);
    assert!(g.stage.walker.player.position.y > y + 0.1);
}

#[test]
fn mirrors_of_the_stage_reach_the_renderer() {
    use story_engine::core::measure::Scopes;
    use story_engine::render::{RenderConfig, Renderer};
    let picture = |name: &str, edits: &[(&str, &str, &str)]| {
        let mut g = game(name, edits);
        wait(&mut g, 30);
        g.stage.walker.pitch = -0.7;
        let config = RenderConfig { mirror_scale: 1.0, ..RenderConfig::default() };
        let size = (320, 180);
        let mut renderer = Renderer::headless(size, &config).unwrap();
        FirstPerson::load(&mut g, &mut renderer).unwrap();
        let mut scopes = Scopes::default();
        let mut after = 0;
        while after < 3 {
            g.prepare(&mut renderer, size, 1.0).unwrap();
            g.present(&mut renderer, size, None, &mut scopes).unwrap();
            after += u32::from(g.ready());
        }
        renderer.read_pixels().unwrap()
    };
    let plain = picture("dull", &[]);
    let mirror = ("stage.ron", "timings: true", r#"mirrors: {"concrete": (0.9, 0.0, 0.0)}"#);
    assert!(picture("mirror", &[mirror]) != plain);
}

#[test]
fn a_story_sound_is_heard_at_the_ear() {
    let trigger = (
        "story/story.ron",
        "    triggers: [",
        r#"    sounds: [(id: "click")],
    triggers: [
        (id: "bell", on: Event("start_show"), do: [PlaySound("click")]),"#,
    );
    let mut g = game("sound", &[EVENTS, trigger]);
    wait(&mut g, 30);
    g.stage.sounds.clear();
    g.rules.raise = Some("start_show");
    wait(&mut g, 3);
    let click = g.stage.content.sounds.id("click").unwrap();
    let eye = g.stage.eye();
    assert_eq!(g.stage.sounds.drain().collect::<Vec<_>>(), [(click, eye)]);
}

#[test]
fn eating_and_drinking_heal() {
    let mut g = game("cup", &[]);
    let target = story_engine::physics::Bodies::object(g.stage.walker.player.body());
    let (point, direction) = (Vec3::ZERO, Vec3::X);
    let source = story_engine::combat::NOBODY;
    g.stage.damage.push(Damage { source, target, amount: 60.0, point, direction, impulse: 0.0, kind: 0 });
    let cup = g.stage.slot("cup").unwrap();
    g.stage.give(cup);
    wait(&mut g, 120);
    assert_eq!(g.stage.health.current(), 40.0);
    let drink = press(&g, "fire");
    for full in [65.0, 90.0, 100.0] {
        g.step(&drink);
        wait(&mut g, 120);
        assert_eq!(g.stage.health.current(), full);
    }
}

#[test]
fn the_players_settings_change_holding_and_subtitles() {
    use story_engine::save::{Settings, SubtitleSize};
    let hold = (
        "story/story.ron",
        r#"prompt: "prompt.door", distance: 2.5, kind: Press"#,
        r#"prompt: "prompt.door", distance: 2.5, kind: Hold(1.0)"#,
    );
    let mut g = game("settings", &[hold]);
    let door = g.stage.prop("door_01").unwrap();
    let mut settings = Settings::new(g.action_map().config().clone());
    let mut open_after_a_tap = |g: &mut Game<Notes>, hold: bool| {
        settings.hold_to_press = hold;
        settings.subtitle_size = SubtitleSize::Large;
        settings.subtitle_background = false;
        FirstPerson::settings(g, &settings);
        // It holds after starting over.
        g.reset();
        stand(g, Vec3::new(-10.0, 0.0, -1.6));
        wait(g, 5);
        let tap = press(g, "use");
        g.step(&tap);
        wait(g, 5);
        g.stage.props[door].open
    };
    assert!(!open_after_a_tap(&mut g, true));
    assert!(open_after_a_tap(&mut g, false));
    let ui = FirstPerson::ui(&mut g);
    assert!(matches!(ui.subtitle_size, story_engine::ui::Size::SubtitleLarge) && !ui.subtitle_background);
}
