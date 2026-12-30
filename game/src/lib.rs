//! The test world: the first-person kit with everything in it, and what only this game has: targets that fall over,
//! and a road and a lake with a vehicle each.

pub mod drive;
pub mod view;

use std::path::{Path, PathBuf};

use glam::{Quat, Vec3};
use story_engine::audio::{Audio, VoiceHandle};
use story_engine::combat::Damage;
use story_engine::core::error::{EngineError, Errors};
use story_engine::core::names::Names;
use story_engine::fps::level::{node_bounds, node_pose};
use story_engine::fps::sound::{SoundBank, keep_loop, listen};
use story_engine::fps::{self, MenuChoice, Pad, Rules, Saved, Stage, View, hud};
use story_engine::physics::Pose;
use story_engine::render::Renderer;
use story_engine::save::SaveStore;
use story_engine::ui::Ui;
use story_engine::vehicle::VehicleSet;
use story_engine_pack::bake;

pub use drive::{Away, Place, Ride};

pub type Game = fps::Game<TestWorld>;

/// Steps a target takes to fall back and stand up again.
pub const TARGET_STEPS: u32 = 90;
/// Moving parts the vehicle files may name.
const PARTS: [&str; 4] = ["driver_seat", "steering_wheel", "speed_needle", "rpm_needle"];

pub struct Target {
    /// Index into `Stage::props`.
    pub prop: usize,
    base: Pose,
    /// The bottom of the mesh.
    pivot: Vec3,
    pub left: u32,
    pub hits: u32,
}

/// The rules of the test world.
#[derive(Default)]
pub struct TestWorld {
    pub targets: Vec<Target>,
    vehicles: Option<VehicleSet>,
    /// The road or the lake while the player is there; the yard waits as it was.
    pub away: Option<Box<Away>>,
    saves: Option<SaveStore<drive::AwaySave>>,
    /// The engine and skid loops of the vehicle.
    loops: [Option<VoiceHandle>; 2],
    outdoors: Option<view::Outdoors>,
}

/// The game from the packages in `paks`, which are packed first where a model of `game/assets` is newer; the level
/// with baked sky light when `lit`.
pub fn load(root: &Path, paks: &Path, lit: bool) -> Result<Game, Errors> {
    let sky = bake::Settings { sky: Vec3::new(0.5, 0.58, 0.75), samples: 8, ..bake::Settings::preview() };
    story_engine_pack::cached_dir(&root.join("assets"), paks, lit.then_some(("test_world", sky)))?;
    Game::new(Stage::load(&root.join("data"), paks)?, TestWorld::default())
}

/// The folder with `assets` and `data`.
pub fn root() -> PathBuf {
    let built = Path::new(env!("CARGO_MANIFEST_DIR"));
    if built.is_dir() {
        return built.to_path_buf();
    }
    // An exe copied to another PC: the `game` folder next to it.
    let exe = std::env::current_exe().unwrap_or_default();
    exe.parent().unwrap_or(Path::new("")).join("game")
}

/// All state as text, of the place the player is in. Allocates; for tests.
pub fn snapshot(game: &mut Game) -> String {
    match &game.rules.away {
        Some(away) => away.snapshot(),
        None => game.snapshot(),
    }
}

impl TestWorld {
    pub fn place(&self) -> Place {
        self.away.as_ref().map_or(Place::Yard, |a| a.place)
    }

    /// Builds only the place gone to. Allocates.
    pub fn travel(&mut self, stage: &Stage, place: Place) {
        if place == self.place() {
            return;
        }
        self.away = None;
        if place != Place::Yard {
            // The files were checked at the start, so a failure here leaves the player in the yard.
            self.away = self.build(stage, place).map_err(|e| eprintln!("{e}")).ok();
        }
    }

    fn build(&self, stage: &Stage, place: Place) -> Result<Box<Away>, Errors> {
        let set = self.vehicles.as_ref().expect("loaded in `start`");
        Ok(Box::new(Away::new(stage, set, place)?))
    }

    /// The place as it was when saved. Changes nothing when that cannot be read.
    fn load_away(&mut self, stage: &Stage) -> Result<(), Errors> {
        let store = self.saves.as_ref().ok_or_else(|| fps::level::fail("saves", "no folder yet", "set_save_dir"))?;
        let place = self.place();
        let save = store.load_bounded(place.slot(), 1024 * 1024)?;
        let mut away = self.build(stage, place)?;
        let bad = || fps::level::fail(place.slot(), "not of this place", "a save of these vehicle files");
        away.adopt(&save.game).ok_or_else(bad)?;
        self.away = Some(away);
        Ok(())
    }
}

impl Rules for TestWorld {
    fn start(&mut self, stage: &mut Stage) -> Result<(), Errors> {
        self.targets.clear();
        for (prop, p) in stage.props.iter().enumerate().filter(|(_, p)| p.name.starts_with("target_")) {
            let level = &stage.content.level;
            let (min, _) = node_bounds(level, p.prop.node)?;
            let base = node_pose(level, p.prop.node).0;
            let pivot = base.position() + base.rotation() * Vec3::new(0.0, min.y, 0.0);
            self.targets.push(Target { prop, base, pivot, left: 0, hits: 0 });
        }
        if self.vehicles.is_none() {
            let dir = stage.content.data.join("vehicles");
            let load =
                |names: &Names| VehicleSet::load_dir(dir, &Names { models: &["car", "boat"], parts: &PARTS, ..*names });
            self.vehicles = Some(stage.content.with_names(load)?);
        }
        Ok(())
    }

    fn away(&mut self, stage: &mut Stage, pad: Pad) -> Option<Vec3> {
        if let Some(i) = Place::ACTIONS.iter().position(|a| pad.pressed(a)) {
            self.travel(stage, Place::ALL[i]);
            return Some(self.away.as_ref().map_or(stage.walker.player.position, |a| a.walker.player.position));
        }
        let place = self.away.as_ref()?.place;
        if pad.pressed("reset") {
            self.away = self.build(stage, place).ok().or(self.away.take());
        } else if pad.pressed("load") {
            let loaded = self.load_away(stage);
            if let Err(e) = &loaded {
                eprintln!("{e}");
            }
            self.away.as_mut()?.notice = (if loaded.is_ok() { "hud.loaded" } else { "hud.load_failed" }, 180);
        } else {
            let away = self.away.as_mut()?;
            let was = away.seated();
            away.step(pad);
            // Saved on F6 and on getting out. Allocates, like every save of a place.
            if pad.pressed("save") || (was && !away.seated()) {
                let queued = self.saves.as_ref().is_some_and(|s| {
                    s.checkpoint(place.slot(), place.slot(), away.steps / 60, &stage.story, away.save()).is_ok()
                });
                away.notice = (if queued { "hud.saved" } else { "hud.save_failed" }, 180);
            }
            if self.saves.as_ref().and_then(SaveStore::poll).is_some_and(|r| r.result.is_err()) {
                away.notice = ("hud.save_failed", 180);
            }
        }
        self.away.as_ref().map(|a| a.walker.player.position)
    }

    fn step(&mut self, stage: &mut Stage, _: Pad) {
        for t in &mut self.targets {
            let mut pose = t.base;
            if t.left > 0 {
                t.left -= 1;
                // Falls back quickly, stands up slowly.
                let done = (TARGET_STEPS - t.left) as f32;
                let tilt = if done < 10.0 { done / 10.0 } else { t.left as f32 / (TARGET_STEPS - 10) as f32 };
                let turn = Quat::from_axis_angle(t.base.rotation() * Vec3::X, -1.2 * tilt);
                pose = Pose::new(t.pivot + turn * (t.base.position() - t.pivot), turn * t.base.rotation());
            }
            if let Some(h) = stage.props[t.prop].prop.body {
                stage.bodies.move_kinematic(h, pose);
            }
        }
    }

    fn hit(&mut self, _: &mut Stage, prop: usize, _: &Damage) {
        if let Some(t) = self.targets.iter_mut().find(|t| t.prop == prop && t.left == 0) {
            t.left = TARGET_STEPS;
            t.hits += 1;
        }
    }

    fn save(&self, out: &mut Saved) {
        out.set_each(self.targets.iter().map(|t| (t.left, t.hits)));
    }

    fn load(&mut self, _: &mut Stage, saved: &Saved) -> Result<(), Errors> {
        let saved: Vec<(u32, u32)> = saved.get()?;
        if saved.len() != self.targets.len() || saved.iter().any(|t| t.0 > TARGET_STEPS || t.1 >= i32::MAX as u32) {
            return Err(fps::level::fail("targets", format!("{saved:?}"), "steps left and hits of each").into());
        }
        for (t, saved) in self.targets.iter_mut().zip(saved) {
            (t.left, t.hits) = saved;
        }
        Ok(())
    }

    fn open_saves(&mut self, dir: &Path, version: &str) -> Result<(), Errors> {
        self.saves = Some(SaveStore::open_in(dir, version)?);
        Ok(())
    }

    fn menu(&self) -> Option<MenuChoice> {
        Some(MenuChoice {
            label: "menu.place",
            options: &[("place.yard", "place_yard"), ("place.road", "place_road"), ("place.lake", "place_lake")],
            current: self.place() as usize,
        })
    }

    fn loaded(&mut self, _: &Stage, view: &mut View, renderer: &mut Renderer) -> Result<(), Errors> {
        self.outdoors = Some(view::Outdoors::new(view, renderer)?);
        Ok(())
    }

    fn draw(&mut self, _: &Stage, view: &mut View, aspect: f32, alpha: f32) -> Result<bool, EngineError> {
        if let (Some(away), Some(outdoors)) = (&self.away, &mut self.outdoors) {
            outdoors.draw(away, view, aspect, alpha)?;
        }
        Ok(self.away.is_some())
    }

    fn hud(&mut self, stage: &Stage, ui: &mut Ui, fps: u32) -> bool {
        let Some(a) = &self.away else { return false };
        let story = &stage.story;
        let seated = a.seated();
        if !seated {
            ui.crosshair();
            if a.can_enter() {
                let key = if a.place == Place::Road { "prompt.car_in" } else { "prompt.boat_in" };
                ui.prompt(hud::line(story, key), 0.0);
            }
        }
        ui.timings(fps, &[]);
        hud::keys(ui, story, if seated { &DRIVE_KEYS } else { &FOOT_KEYS });
        if seated {
            hud::counter(ui, format_args!("{:.0} km/h", a.gauges(1.0).speed_kmh()));
        }
        if a.notice.1 > 0 {
            hud::notice(ui, hud::line(story, a.notice.0));
        }
        true
    }

    fn sounds(&mut self, _: &mut Stage, audio: &mut Audio, bank: &SoundBank) -> bool {
        // The loops follow the gauges of the vehicle and stop without one running.
        let wanted = self.away.as_ref().filter(|a| a.seated()).map(|a| a.loops());
        for (i, handle) in self.loops.iter_mut().enumerate() {
            let want = wanted
                .map(|w| w[i])
                .map(|(sound, volume, pitch, at)| (sound.and_then(|s| bank.get(s)), volume, pitch, at));
            keep_loop(audio, handle, want);
        }
        let Some(away) = &mut self.away else { return false };
        let view = away.camera_view(1.0);
        listen(audio, view.position, view.rotation);
        for (sound, at) in away.sounds.drain() {
            bank.play_at(audio, sound, at, 0.6);
        }
        true
    }
}

/// Lines `keys.<name>` of the language file.
const FOOT_KEYS: [&str; 9] = ["move", "run", "jump", "crouch", "use", "save", "load", "reset", "place"];
const DRIVE_KEYS: [&str; 9] = ["gas", "steer", "handbrake", "camera", "leave", "save", "load", "reset", "place"];
