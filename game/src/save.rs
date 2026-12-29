//! Checkpoints: the one place to replace when the simulation can save its state.
//!
//! shortcut: a save is the input log since the level started, so loading replays it (bit-identical,
//! but load time grows with play time). `Character`, `Weapon` and `anim::Player` can save their
//! state; replace this once `Bodies` can. 30 minutes of play; after that checkpoints are refused.

use std::path::PathBuf;

use angine_engine::core::error::AngineError;
use angine_engine::core::input::{ActionMap, StepInput};
use angine_engine::save::SaveStore;
use angine_engine::story::Story;
use serde::{Deserialize, Serialize};

use crate::Game;

const SLOT: &str = "auto";
const LOG_STEPS: usize = 60 * 60 * 30;

#[derive(Serialize, Deserialize)]
struct SaveData {
    actions: Vec<String>,
    axes: Vec<String>,
    log: Vec<(u64, u64, u64, [f32; 8])>,
}

pub(crate) struct Saves {
    log: Vec<StepInput>,
    full: bool,
    store: Option<SaveStore<SaveData>>,
}

impl Saves {
    pub fn new() -> Self {
        Self { log: Vec::with_capacity(LOG_STEPS), full: false, store: None }
    }

    /// Call with the input of every step simulated.
    pub fn record(&mut self, input: StepInput) {
        if self.log.len() < LOG_STEPS {
            self.log.push(input);
        } else {
            self.full = true;
        }
    }

    /// The level started over.
    pub fn restart(&mut self) {
        self.log.clear();
        self.full = false;
    }

    /// Queues the checkpoint. Allocates the copy of the log.
    pub fn checkpoint(&self, map: &ActionMap, story: &Story, steps: u64) -> bool {
        let Some(store) = self.store.as_ref().filter(|_| !self.full) else { return false };
        let data = SaveData {
            actions: map.action_names().to_vec(),
            axes: map.axis_names().to_vec(),
            log: self.log.iter().map(|s| (s.held, s.pressed, s.released, s.axes)).collect(),
        };
        store.checkpoint(SLOT, "checkpoint_01", steps / 60, story, data).is_ok()
    }

    /// A queued write failed since the last call.
    pub fn failed(&self) -> bool {
        self.store.as_ref().and_then(SaveStore::poll).is_some_and(|r| r.result.is_err())
    }
}

impl Game {
    /// Where checkpoints go. Without it a checkpoint reports that it could not save.
    pub fn set_save_dir(&mut self, dir: impl Into<PathBuf>) -> Result<(), AngineError> {
        self.saves.store = Some(SaveStore::open_in(dir, env!("CARGO_PKG_VERSION"))?);
        Ok(())
    }

    /// Goes back to the last checkpoint. False when there is none or it does not fit this game.
    pub fn load_checkpoint(&mut self) -> bool {
        let map = &self.content.map;
        let loaded = self.saves.store.as_ref().and_then(|s| s.load(SLOT).ok());
        let Some(loaded) = loaded.filter(|l| l.game.actions == map.action_names() && l.game.axes == map.axis_names())
        else {
            self.world.notice = ("hud.load_failed", 180);
            return false;
        };
        self.reset();
        for &(held, pressed, released, axes) in &loaded.game.log {
            let input = StepInput { held, pressed, released, axes };
            self.saves.record(input);
            self.simulate(input);
            self.world.sounds.clear();
            if std::mem::take(&mut self.world.checkpoint) {
                self.world.checkpoints += 1;
                self.world.notice = ("hud.saved", 180);
            }
        }
        // The story is saved by the engine too; a difference means data changed since the save.
        let same = serde_json::to_string(&self.world.story.save()).ok() == serde_json::to_string(&loaded.story).ok();
        self.world.notice = (if same { "hud.loaded" } else { "hud.load_failed" }, 180);
        same
    }
}
