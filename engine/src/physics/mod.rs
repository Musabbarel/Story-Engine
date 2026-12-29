//! Physics: collision queries and the character controller. See docs/ai/physics.md.
//!
//! Units: metres, seconds, radians. Y up, right-handed.

mod bvh;
mod character;
mod narrow;
mod shape;
#[cfg(test)]
mod tests;
mod world;

pub use character::{Character, CharacterConfig, CharacterEvents, CharacterInput, Ground};
pub use shape::{Aabb, Collider, Layers, MAX_HULL_VERTICES, Pose, Radians, Shape, SurfaceId};
pub use world::{Filter, Hit, ObjectId, Overlap, Scene, StaticWorld, Triangle};
