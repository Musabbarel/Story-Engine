//! A small complete game on `fps::Game`: carry three crates onto the painted spot. Walking, doors, carrying, the
//! story, sounds, pause menu, saves and the headless replay come from the kit; the rule of the game is `Crates`.
//! Run: cargo run --release -p story-engine-pack --example crates

use std::path::Path;
use std::process::ExitCode;

use glam::Vec3;
use serde::{Deserialize, Serialize};
use story_engine::core::error::Errors;
use story_engine::core::measure::CountingAlloc;
use story_engine::fps::{About, Game, Pad, Rules, Saved, Stage, hud, run};
use story_engine::render::RenderConfig;
use story_engine::ui::Ui;
use story_engine_pack::{bake, cached_dir};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const WANTED: usize = 3;
const SPOT: Vec3 = Vec3::new(0.0, 0.0, 9.0);

/// What a save must keep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct State {
    steps: u32,
    delivered: bool,
}

#[derive(Default)]
struct Crates {
    state: State,
    on_spot: usize,
    /// Of the story: what the rule tells it.
    done: u16,
}

impl Rules for Crates {
    /// At the start and after every reset. A name that does not exist is an error with the closest one.
    fn start(&mut self, stage: &mut Stage) -> Result<(), Errors> {
        *self = Crates { done: stage.event("delivered")?, ..Crates::default() };
        Ok(())
    }

    /// 60 times a second.
    fn step(&mut self, stage: &mut Stage, _: Pad) {
        if self.state.delivered {
            return;
        }
        self.state.steps += 1;
        let lies = |i: usize| {
            let prop = &stage.props[i];
            let body = prop.prop.body.and_then(|h| stage.bodies.get(h));
            prop.name.starts_with("crate")
                && stage.carried != Some(i)
                && body.is_some_and(|b| b.pose().position().distance(SPOT) < 1.5)
        };
        self.on_spot = (0..stage.props.len()).filter(|&i| lies(i)).count();
        if self.on_spot >= WANTED {
            self.state.delivered = true;
            stage.raise(self.done);
        }
    }

    fn hud(&mut self, _: &Stage, ui: &mut Ui, _: u32) -> bool {
        let seconds = self.state.steps / 60;
        hud::counter(ui, format_args!("{} / {WANTED}   {}:{:02}", self.on_spot, seconds / 60, seconds % 60));
        false
    }

    fn save(&self, out: &mut Saved) {
        out.set(self.state);
    }

    fn load(&mut self, _: &mut Stage, saved: &Saved) -> Result<(), Errors> {
        self.state = saved.get()?;
        Ok(())
    }
}

fn load() -> Result<Game<Crates>, Errors> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let (models, paks) = (root.join("game/assets"), root.join("target/crates"));
    cached_dir(&models, &paks, Some(("test_world", bake::Settings::preview())))?;
    Game::new(Stage::load(&root.join("pack/examples/crates/data"), &paks)?, Crates::default())
}

fn main() -> ExitCode {
    let about = About {
        binary: "crates",
        title: "Crates",
        game_id: "story-engine-crates",
        version: env!("CARGO_PKG_VERSION"),
        render: RenderConfig::default(),
    };
    run(about, load)
}

#[test]
fn three_crates_on_the_spot_end_the_game_and_a_save_keeps_that() {
    use story_engine::core::input::StepInput;
    use story_engine::fps::FirstPerson;
    use story_engine::physics::Pose;

    let mut game = load().unwrap_or_else(|e| panic!("{e}"));
    let saves = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../target/crates/saves-{}", std::process::id()));
    game.set_save_dir(&saves, "test").unwrap();
    let wait = |game: &mut Game<Crates>, steps| (0..steps).for_each(|_| game.step(&StepInput::default()));
    wait(&mut game, 90);
    assert_eq!(game.rules.on_spot, 0);
    assert!(game.stage.story.subtitle().is_some(), "nobody says what to do");
    for (n, name) in ["crate_07", "crate_08", "crate_09"].into_iter().enumerate() {
        let i = game.stage.prop(name).unwrap();
        let prop = &mut game.stage.props[i].prop;
        game.stage.bodies.despawn(prop.body.unwrap());
        let mut desc = prop.desc.clone();
        desc.pose = Pose::at(SPOT + Vec3::new(n as f32 * 0.8 - 0.8, 0.4, 0.0));
        prop.body = Some(game.stage.bodies.spawn(&desc).unwrap());
    }
    wait(&mut game, 60);
    assert!(game.rules.state.delivered);
    assert_eq!(game.stage.checkpoints, 1);
    let state = game.rules.state;
    game.reset();
    assert_eq!(game.rules.state, State::default());
    assert!(game.load_checkpoint());
    assert_eq!(game.rules.state, state);
}

#[test]
fn the_page_shows_this_program() {
    let (page, own) = (include_str!("../../../docs/ai/fps.md"), include_str!("main.rs"));
    assert!(page.contains(own.split("\n#[test]").next().unwrap()), "copy main.rs into docs/ai/fps.md");
    assert!(page.contains(include_str!("data/story/story.ron")), "copy story.ron into docs/ai/fps.md");
}
