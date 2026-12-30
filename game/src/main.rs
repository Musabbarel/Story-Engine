//! `test-dunyasi`: the test world in a window, or replayed from recorded input without one. The window,
//! pause menu, replay and report are `story_engine::fps::run`.
//! Run: cargo run --release -p story-engine-game

mod view;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use glam::Vec3;
use story_engine::audio::Audio;
use story_engine::core::error::{self, EngineError};
use story_engine::core::input::{ActionMap, StepInput};
use story_engine::core::measure::{CountingAlloc, Scopes};
use story_engine::fps::{About, FirstPerson, MenuChoice, hud};
use story_engine::render::{Outcome, Renderer};
use story_engine::ui::Ui;
use story_engine_game::{Game, SoundBank};
use story_engine_pack::{Package, bake};

use view::View;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn repo(path: &str) -> PathBuf {
    let built = Path::new(env!("CARGO_MANIFEST_DIR"));
    if built.is_dir() {
        return built.join(path);
    }
    // An exe copied to another PC: the `game` folder (assets, data) next to it.
    let exe = std::env::current_exe().unwrap_or_default();
    exe.parent().unwrap_or(Path::new("")).join("game").join(path)
}

/// Packs the three models where the renderer can load them; the level with baked sky light. The
/// level of the run before is the bake cache.
fn packages() -> Result<(Package, [PathBuf; 7]), Vec<EngineError>> {
    let dir = repo("../target/test-dunyasi");
    std::fs::create_dir_all(&dir).map_err(|e| {
        vec![EngineError::new(error::PACKAGE_WRITE, dir.display().to_string(), e.to_string(), "a folder")]
    })?;
    let paths = ["world", "person", "hands", "car", "boat", "road", "pool"].map(|n| dir.join(format!("{n}.pak")));
    let settings = bake::Settings { sky: Vec3::new(0.5, 0.58, 0.75), samples: 8, ..bake::Settings::preview() };
    let old = Package::load(&paths[0]).ok();
    let mut level = None;
    for (name, path) in ["test_world", "person", "hands", "car", "boat", "road", "pool"].iter().zip(&paths) {
        let glb = repo(&format!("assets/{name}.glb"));
        let (package, report) = if level.is_none() {
            bake::build(&glb, settings, old.as_ref())
        } else {
            story_engine_pack::build(&glb, true)
        };
        let package = package.filter(|_| report.ok()).ok_or(report.errors)?;
        package.save(path).map_err(|e| vec![e])?;
        level.get_or_insert(package);
    }
    Ok((level.expect("all were packed"), paths))
}

/// The game with its sounds and its drawer.
struct App {
    game: Game,
    paths: [PathBuf; 7],
    bank: Option<SoundBank>,
    view: Option<View>,
}

fn load() -> Result<App, Vec<EngineError>> {
    let (level, paths) = packages()?;
    let game = Game::load_level(repo("assets"), repo("data"), Some(level))?;
    Ok(App { game, paths, bank: None, view: None })
}

impl FirstPerson for App {
    fn action_map(&self) -> &ActionMap {
        self.game.action_map()
    }
    fn step(&mut self, input: &StepInput) {
        self.game.step(input);
    }
    fn text(&self, key: &str) -> &str {
        hud::line(&self.game.world().story, key)
    }
    fn position(&self) -> Vec3 {
        self.game.player_position()
    }
    fn set_save_dir(&mut self, dir: &Path) -> Result<(), EngineError> {
        self.game.set_save_dir(dir)
    }
    fn set_camera_effects(&mut self, on: bool) {
        self.game.camera_dip = on;
    }
    fn menu_choice(&self) -> Option<MenuChoice> {
        Some(MenuChoice {
            label: "menu.place",
            options: &[("place.yard", "place_yard"), ("place.road", "place_road"), ("place.lake", "place_lake")],
            current: self.game.place() as usize,
        })
    }
    fn open_audio(&mut self, audio: &Audio) {
        self.bank = Some(SoundBank::new(audio));
    }
    fn sounds(&mut self, audio: &mut Audio) {
        if let Some(bank) = &self.bank {
            self.game.sounds(audio, bank);
        }
    }
    fn load(&mut self, renderer: &mut Renderer) -> Result<(), EngineError> {
        self.view = Some(View::new(renderer, self.paths.each_ref().map(PathBuf::as_path))?);
        Ok(())
    }
    fn ready(&self) -> bool {
        self.view.as_ref().is_some_and(View::ready)
    }
    fn ui(&mut self) -> &mut Ui<'static> {
        self.game.ui_mut()
    }
    fn prepare(&mut self, renderer: &mut Renderer, size: (u32, u32), alpha: f32) -> Result<(), EngineError> {
        let Some(view) = &mut self.view else { return Ok(()) };
        view.prepare(renderer, &mut self.game, size, alpha)
    }
    fn present(
        &mut self,
        renderer: &mut Renderer,
        size: (u32, u32),
        hud_fps: Option<u32>,
        scopes: &mut Scopes,
    ) -> Result<Outcome, EngineError> {
        if let Some(fps) = hud_fps {
            self.game.draw_ui(fps);
        }
        let Some(view) = &mut self.view else { return Ok(Outcome::Skipped) };
        view.present(renderer, &mut self.game, size, scopes)
    }
}

fn main() -> ExitCode {
    let about = About {
        binary: "test-dunyasi",
        title: "Story Engine test dünyası",
        game_id: "story-engine-test-world",
        version: env!("CARGO_PKG_VERSION"),
        render: view::config(),
    };
    story_engine::fps::run(about, load)
}
