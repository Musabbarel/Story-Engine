//! What the data files cannot say: once the coffee is picked up it cools down, and the guard's crate is put beside
//! the guard.

use glam::{Quat, Vec3, vec3};
use serde::{Deserialize, Serialize};
use story_engine::core::error::Errors;
use story_engine::fps::{Pad, Rules, Saved, Stage, hud};
use story_engine::physics::Pose;
use story_engine::ui::Ui;

/// Steps (60 a second) until the coffee is cold.
pub const HOT: u32 = 45 * 60;

/// Where the crate is put.
pub const SEAT: Vec3 = vec3(5.2, 0.36, 0.0);

/// What a save must keep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub has_cup: bool,
    /// Steps the coffee stays hot.
    pub warm: u32,
}

#[derive(Default)]
pub struct Coffee {
    pub state: State,
    /// Index of `crate_01` in `stage.props`.
    pub crate_prop: usize,
    /// Story events, looked up once.
    got: u16,
    hot: u16,
    cold: u16,
}

impl Rules for Coffee {
    /// At the start and after every reset. A name that does not exist is an error with the closest one.
    fn start(&mut self, stage: &mut Stage) -> Result<(), Errors> {
        *self = Coffee {
            state: State::default(),
            crate_prop: stage.prop("crate_01")?,
            got: stage.event("got_cup")?,
            hot: stage.event("served_hot")?,
            cold: stage.event("served_cold")?,
        };
        Ok(())
    }

    /// 60 times a second. Nothing here may allocate.
    fn step(&mut self, _: &mut Stage, _: Pad) {
        self.state.warm = self.state.warm.saturating_sub(1);
    }

    /// The player used something the story has an interactable for.
    fn interacted(&mut self, stage: &mut Stage, name: &str) {
        if name == "cup" && !self.state.has_cup {
            self.state = State { has_cup: true, warm: HOT };
            stage.raise(self.got);
            self.pull_up_crate(stage);
        }
    }

    /// An event of the story; `served` is what the guard's dialogue raises.
    fn event(&mut self, stage: &mut Stage, name: &str) {
        if name == "served" {
            stage.raise(if self.state.warm > 0 { self.hot } else { self.cold });
        }
    }

    fn hud(&mut self, _: &Stage, ui: &mut Ui, _: u32) -> bool {
        if self.state.has_cup {
            hud::counter(ui, format_args!("Hot: {} s", self.state.warm.div_ceil(60)));
        }
        // False: the kit's own HUD is drawn too.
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

impl Coffee {
    /// A prop moves by taking its body out and putting it in again. Saves keep where it is.
    fn pull_up_crate(&self, stage: &mut Stage) {
        if stage.carried == Some(self.crate_prop) {
            stage.carried = None;
        }
        let prop = &mut stage.props[self.crate_prop].prop;
        if let Some(body) = prop.body.take() {
            stage.bodies.despawn(body);
        }
        prop.desc.pose = Pose::new(SEAT, Quat::IDENTITY);
        prop.body = stage.bodies.spawn(&prop.desc);
    }
}
