//! Save structs of types whose module does not export them.

use serde::{Deserialize, Serialize};

/// Point, normal, (0 triangle, 1 solid, 2 moving), its index, surface.
pub(crate) type GroundSave = ([f32; 3], [f32; 3], u8, u32, u16);

/// Everything of a `physics::Character` that a save keeps. Its body is saved with `Bodies`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CharacterSave {
    pub(crate) position: [f32; 3],
    pub(crate) velocity: [f32; 3],
    pub(crate) wish: [f32; 3],
    pub(crate) ground: Option<GroundSave>,
    pub(crate) crouching: bool,
    pub(crate) walk_speed: f32,
}
