//! {title}. Walking, items, talking, saves, the menu and the headless replay come from the engine's first-person
//! kit; what only this game does is in `rules.rs`.

#[cfg(test)]
mod play;
mod rules;

use std::path::PathBuf;
use std::process::ExitCode;

use story_engine::core::error::Errors;
use story_engine::core::measure::CountingAlloc;
use story_engine::fps::{About, Game, Stage, run};
use story_engine::render::RenderConfig;
use story_engine_pack::{bake, cached_dir};

use rules::Coffee;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// The folder with `data/` and `assets/`: the one of the program in a shipped game, else the project.
fn root() -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_owned()));
    beside.filter(|dir| dir.join("data").is_dir()).unwrap_or_else(|| env!("CARGO_MANIFEST_DIR").into())
}

fn load() -> Result<Game<Coffee>, Errors> {
    let root = root();
    // Models are packed once, and again when they change.
    let paks = root.join("target/paks");
    cached_dir(&root.join("assets"), &paks, Some(("level", bake::Settings::preview())))?;
    Game::new(Stage::load(&root.join("data"), &paks)?, Coffee::default())
}

fn main() -> ExitCode {
    let about = About {
        binary: "{name}",
        title: "{title}",
        game_id: "{name}",
        version: env!("CARGO_PKG_VERSION"),
        render: RenderConfig::default(),
    };
    run(about, load)
}
