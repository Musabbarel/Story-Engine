//! Physics: collision queries and the character controller. See docs/ai/physics.md.
//!
//! Units: metres, seconds, radians. Y up, right-handed.

mod bodies;
mod body;
mod bvh;
mod character;
mod contact;
mod joint;
mod narrow;
mod shape;
mod solver;
#[cfg(test)]
mod tests;
mod world;

pub use bodies::{Bodies, BodiesConfig, BodiesSave, BodyStats, Impact, Material};
pub use body::{Body, BodyDesc, MAX_PARTS, Motion};
pub use character::{Character, CharacterConfig, CharacterEvents, CharacterInput, CharacterSave, Ground};
pub use joint::{Joint, JointDesc};
pub use shape::{Aabb, Collider, Layers, MAX_HULL_VERTICES, Pose, Radians, Shape, SurfaceId};
pub use world::{Filter, Hit, ObjectId, Overlap, Scene, StaticWorld, Triangle};
