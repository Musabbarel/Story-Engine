//! `test-dunyasi`: the test world in a window, or replayed from recorded input without one. Window, pause menu, replay
//! and report are `story_engine::fps::run`.
//! Run: cargo run --release -p story-engine-game

use std::process::ExitCode;

use story_engine::core::measure::CountingAlloc;
use story_engine::fps::About;
use story_engine::render::RenderConfig;
use story_engine_game::{load, root};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn main() -> ExitCode {
    let about = About {
        binary: "test-dunyasi",
        title: "Story Engine test dünyası",
        game_id: "story-engine-test-world",
        version: env!("CARGO_PKG_VERSION"),
        render: RenderConfig { shadow_size: 1024, ..RenderConfig::default() },
    };
    story_engine::fps::run(about, || load(&root(), &root().join("../target/test-dunyasi"), true))
}
