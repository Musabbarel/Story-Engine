//! What a first-person game has in the same form whatever it is about. Plain structs and functions the
//! game calls in order; the only trait is [`FirstPerson`], what the window and headless runner needs.
//!
//! The split:
//! - [`walk`]: the player on foot. Look, walk, run, jump, crouch, footsteps, eye.
//! - [`camera`]: landing dip, blast shake and flashes, the camera of an eye.
//! - [`hands`]: item slots (keys and wheel), draw and holster, hand clips and sounds, throwing, carrying,
//!   dropping.
//! - [`level`]: a level package made into solids, moving props, a hinged door, breakables and rigs.
//! - [`people`]: the bodies of NPCs: clips, head turn, footsteps, death.
//! - [`sound`]: generated sounds, the queue of a step's sounds, looped voices.
//! - [`draw`]: level, props, people and hands into a `DrawList`.
//! - [`view`]: loads the models and draws a frame: draw list, light, particles, camera, UI.
//! - [`hud`]: dialogue, counter, notice, key list, timings.
//! - [`run`]: window loop, pause and settings menu, frame limit, record and replay, headless report.
//!
//! The game keeps: what is in the level and by which node name, its story and text, what a use or a hit
//! does, its numbers, its saves.

pub mod camera;
pub mod draw;
pub mod game;
pub mod hands;
pub mod hud;
pub mod level;
pub mod people;
pub mod run;
pub mod sound;
pub mod stage;
pub mod view;
pub mod walk;

pub use camera::{Boom, Booms};
pub use draw::{Draw, LevelView};
pub use game::{Game, Rules};
pub use hands::{Throw, Toss};
pub use level::{Prop, Rig};
pub use people::Person;
pub use run::{About, FirstPerson, MenuChoice, run, run_with};
pub use sound::{Cues, SoundBank, SoundSet};
pub use stage::{Content, CreditsDef, Happened, Saved, Stage, StageDef, Thing};
pub use view::{ModelPaths, Models, View};
pub use walk::{LOOK, Pad, STICK, Walker};

#[cfg(test)]
mod tests;
