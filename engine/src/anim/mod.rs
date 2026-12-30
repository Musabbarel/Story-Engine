//! CPU skeletal animation. See docs/ai/animation.md for coordinate and timing conventions.
mod character;
mod clip;
mod player;
pub use character::*;
pub use clip::*;
pub use player::*;

use crate::core::error::*;
use glam::{Mat4, Quat, Vec3};
use std::sync::Arc;

pub const MAX_BONES: usize = 48;
type Pose = [Transform; MAX_BONES];

#[derive(Clone, Copy, Debug)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}
impl Transform {
    pub const IDENTITY: Self = Self { translation: Vec3::ZERO, rotation: Quat::IDENTITY, scale: Vec3::ONE };
    fn matrix(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
    fn mix(self, b: Self, t: f32) -> Self {
        Self {
            translation: self.translation.lerp(b.translation, t),
            rotation: self.rotation.lerp(b.rotation, t),
            scale: self.scale.lerp(b.scale, t),
        }
    }
}

#[derive(Clone)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub rest: Transform,
    pub inverse_bind: Mat4,
}
pub struct Socket {
    pub name: String,
    pub bone: usize,
    pub offset: Mat4,
}
/// Shared by its clips, actions and players: a clone is two reference counts.
#[derive(Clone)]
pub struct Skeleton {
    bones: Arc<[Bone]>,
    sockets: Arc<[Socket]>,
}
impl Skeleton {
    pub fn new(bones: Vec<Bone>, sockets: Vec<Socket>) -> Result<Self, EngineError> {
        if !(1..=MAX_BONES).contains(&bones.len()) {
            return Err(EngineError::new(ANIM_BONES, "skeleton", bones.len().to_string(), "1..48"));
        }
        for (i, b) in bones.iter().enumerate() {
            if let Some(p) = b.parent
                && p >= i
            {
                return Err(EngineError::new(ANIM_PARENT, &b.name, p.to_string(), format!("parent < {i}")));
            }
            if b.name.trim().is_empty()
                || bones[..i].iter().any(|a| a.name == b.name)
                || !b.rest.rotation.is_normalized()
                || !b.rest.translation.is_finite()
                || !b.rest.scale.is_finite()
                || !b.inverse_bind.is_finite()
            {
                return Err(EngineError::new(ANIM_BONE, &b.name, i.to_string(), ANIM_BONE.fix));
            }
        }
        for (i, s) in sockets.iter().enumerate() {
            if s.name.trim().is_empty()
                || sockets[..i].iter().any(|a| a.name == s.name)
                || s.bone >= bones.len()
                || !s.offset.is_finite()
            {
                return Err(EngineError::new(ANIM_BONE, &s.name, s.bone.to_string(), ANIM_BONE.fix));
            }
        }
        Ok(Self { bones: bones.into(), sockets: sockets.into() })
    }
    pub fn bone(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }
    /// Clips and actions fit a player only when they were built on the same skeleton.
    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.bones, &other.bones)
    }
    pub fn socket(&self, name: &str) -> Option<&Socket> {
        self.sockets.iter().find(|s| s.name == name)
    }
    pub fn bones(&self) -> &[Bone] {
        &self.bones
    }
    pub fn sockets(&self) -> &[Socket] {
        &self.sockets
    }
    fn globals(&self, pose: &Pose, out: &mut [Mat4; MAX_BONES]) {
        for (i, b) in self.bones.iter().enumerate() {
            let m = pose[i].matrix();
            out[i] = b.parent.map_or(m, |p| out[p] * m);
        }
    }
}

#[cfg(test)]
mod tests;
