//! Non-player characters: data, a small state machine, waypoint routes. Docs: docs/ai/npc.md.
//!
//! One `Npcs::step` per 60 Hz tick. It draws and plays nothing: read `Npcs::anim`.

mod data;
mod nav;
mod runtime;
#[cfg(test)]
mod tests;

pub use data::{CharacterNames, Names, NpcSet, RouteMode};
pub use runtime::{Anim, NpcEvent, NpcInput, Npcs, NpcsBodiesSave, NpcsSave, State, Target};

use crate::physics::Layers;

pub const MAX_NPCS: usize = 16;
pub const MAX_POINTS: usize = 128;
/// Stops of one route: the saved stop index is a `u8`.
pub const MAX_STOPS: usize = 256;
/// Layer of the NPC bodies. They collide with every other layer, the player's included, but not
/// with each other; they steer around instead.
pub const NPC_LAYER: Layers = Layers(1 << 30);
/// What stops an NPC, its feet and its eyes.
const SOLID: Layers = Layers(!NPC_LAYER.0);
