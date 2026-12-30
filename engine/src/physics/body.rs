//! Rigid bodies: what a body is, and how its mass follows from its shapes.

use glam::{Mat3, Vec3};

use super::shape::{Layers, Pose, Shape, SurfaceId};
use crate::core::error::{AngineError, BODY_INVALID};

pub const MAX_PARTS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Motion {
    /// Never moves by itself.
    Static,
    /// Moves with the velocity you set and pushes dynamic bodies. Nothing pushes it.
    Kinematic,
    /// Moved by gravity, contacts and impulses.
    Dynamic,
}

/// Everything needed to spawn a body. Can be kept and reused; `Bodies::spawn` never allocates.
#[derive(Clone, Debug)]
pub struct BodyDesc {
    pub pose: Pose,
    /// Metres per second.
    pub velocity: Vec3,
    /// Radians per second about the world axes.
    pub spin: Vec3,
    pub layers: Layers,
    /// Layers this body collides with. Both sides must accept each other.
    pub collides_with: Layers,
    pub surface: SurfaceId,
    /// Share of spin lost per second. Stands in for rolling resistance.
    pub spin_damping: f32,
    /// Checked for tunnelling every step. For thrown and very fast bodies only.
    pub fast: bool,
    /// Fracture piece: when the pool is full, the oldest sleeping one makes room.
    pub piece: bool,
    pub(super) motion: Motion,
    pub(super) density: f32,
    /// Kilograms and mass centre that replace what shape and density give.
    pub(super) weight: Option<(f32, Vec3)>,
    pub(super) parts: [Option<(Shape, Pose)>; MAX_PARTS],
}

impl BodyDesc {
    /// `density` in kg per cubic metre: wood 650, brick 1800, concrete 2400, steel 7800.
    pub fn dynamic(shape: Shape, density: f32, pose: Pose) -> Result<Self, AngineError> {
        if !(density.is_finite() && density >= 1.0) {
            let limit = "finite and >= 1 kg/m3";
            return Err(AngineError::new(BODY_INVALID, "density", format!("{density} kg/m3"), limit));
        }
        Ok(Self { motion: Motion::Dynamic, density, ..Self::fixed(shape, pose) })
    }
    pub fn kinematic(shape: Shape, pose: Pose) -> Self {
        Self { motion: Motion::Kinematic, ..Self::fixed(shape, pose) }
    }
    /// A body that never moves, for things that appear or vanish during play.
    pub fn fixed(shape: Shape, pose: Pose) -> Self {
        Self {
            pose,
            velocity: Vec3::ZERO,
            spin: Vec3::ZERO,
            layers: Layers::DEFAULT,
            collides_with: Layers::ALL,
            surface: SurfaceId(0),
            spin_damping: 0.5,
            fast: false,
            piece: false,
            motion: Motion::Static,
            density: 0.0,
            weight: None,
            parts: [Some((shape, Pose::at(Vec3::ZERO))), None, None, None],
        }
    }
    /// Adds a shape at `place` relative to the body. At most four shapes in total.
    pub fn with(mut self, shape: Shape, place: Pose) -> Result<Self, AngineError> {
        match self.parts.iter_mut().find(|p| p.is_none()) {
            Some(slot) => *slot = Some((shape, place)),
            None => return Err(AngineError::new(BODY_INVALID, "BodyDesc::with", "5 shapes", "4 shapes per body")),
        }
        Ok(self)
    }

    /// Sets the mass in kilograms and the mass centre in the body's frame. For things that are no solid
    /// block, such as a car with its engine low down. The spread of the mass stays that of the shapes.
    pub fn weighing(mut self, mass: f32, center: Vec3) -> Self {
        self.weight = Some((mass, center));
        self
    }

    /// Mass, mass centre and inertia about it, in the body's frame.
    pub(super) fn mass(&self) -> (f32, Vec3, Mat3) {
        let parts = || self.parts.iter().flatten().map(|(shape, place)| (shape.unit_mass(), place));
        let volume: f32 = parts().map(|(m, _)| m.volume).sum();
        let center = parts().map(|(m, p)| (p.position() + p.rotation() * m.center) * m.volume).sum::<Vec3>() / volume;
        let mut inertia = Mat3::ZERO;
        for (m, p) in parts() {
            let turn = Mat3::from_quat(p.rotation());
            let d = p.position() + p.rotation() * m.center - center;
            let shift =
                Mat3::from_diagonal(Vec3::splat(d.length_squared())) - Mat3::from_cols(d * d.x, d * d.y, d * d.z);
            inertia += turn * m.inertia * turn.transpose() + shift * m.volume;
        }
        match self.weight {
            Some((mass, center)) => (mass, center, inertia * (mass / volume)),
            None => (volume * self.density, center, inertia * self.density),
        }
    }

    pub(super) fn is_usable(&self) -> bool {
        let pose = self.pose.position().is_finite() && self.pose.rotation().is_finite();
        let places = self.parts.iter().flatten().all(|p| p.1.position().is_finite());
        pose && places
            && self.velocity.is_finite()
            && self.spin.is_finite()
            && self.weight.is_none_or(|(mass, center)| mass.is_finite() && mass >= 0.001 && center.is_finite())
            && self.spin_damping.is_finite()
            && self.spin_damping >= 0.0
    }
}

/// A body in the world. Read it through `Bodies::get`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Body {
    pub(super) motion: Motion,
    pub(super) pose: Pose,
    /// Pose before the last step, for drawing in between.
    pub(super) last_pose: Pose,
    pub(super) velocity: Vec3,
    pub(super) spin: Vec3,
    /// Mass centre in the body's frame.
    pub(super) center: Vec3,
    pub(super) mass: f32,
    pub(super) inv_mass: f32,
    /// About the mass centre, in the body's frame.
    pub(super) inertia: Mat3,
    pub(super) inv_inertia: Mat3,
    pub(super) keep_spin: f32,
    pub(super) collides_with: Layers,
    pub(super) layers: Layers,
    /// Indices of its colliders.
    pub(super) parts: [u32; MAX_PARTS],
    pub(super) part_count: u32,
    /// Farthest point from the mass centre.
    pub(super) reach: f32,
    pub(super) fast: bool,
    pub(super) piece: bool,
    pub(super) asleep: bool,
    /// Seconds without real motion.
    pub(super) still: f32,
    /// Bodies that fell asleep together share a number.
    pub(super) group: u32,
    pub(super) born: u64,
    pub(super) joints: u32,
    /// Slot of a body it passes through, or `u32::MAX`.
    pub(super) ignores: u32,
}

impl Body {
    pub fn pose(&self) -> Pose {
        self.pose
    }
    /// Pose for drawing, with the `alpha` of `StepPlan`.
    pub fn pose_between(&self, alpha: f32) -> Pose {
        let position = self.last_pose.position().lerp(self.pose.position(), alpha);
        Pose::new(position, self.last_pose.rotation().slerp(self.pose.rotation(), alpha))
    }
    /// Of the mass centre, metres per second.
    pub fn velocity(&self) -> Vec3 {
        self.velocity
    }
    /// Radians per second about the world axes.
    pub fn spin(&self) -> Vec3 {
        self.spin
    }
    /// Kilograms. 0 for a body that is not dynamic.
    pub fn mass(&self) -> f32 {
        self.mass
    }
    pub fn motion(&self) -> Motion {
        self.motion
    }
    pub fn is_asleep(&self) -> bool {
        self.asleep
    }
    /// Mass centre in the world.
    pub fn center(&self) -> Vec3 {
        self.pose.position() + self.pose.rotation() * self.center
    }
    /// Velocity of the point of the body that is at `point`, in the world.
    pub fn velocity_at(&self, point: Vec3) -> Vec3 {
        self.velocity + self.spin.cross(point - self.center())
    }
    /// Speed along unit vector `dir` that one newton second along `dir` at world `point` adds there: the
    /// inverse of the mass felt at that point.
    pub fn response(&self, point: Vec3, dir: Vec3) -> f32 {
        let turn = self.inv_inertia * (self.pose.rotation().conjugate() * (point - self.center()).cross(dir));
        self.inv_mass + (self.pose.rotation() * turn).cross(point - self.center()).dot(dir)
    }
    /// Upper bound for the speed of any of its points.
    pub(super) fn point_speed(&self) -> f32 {
        self.velocity.length() + self.spin.length() * self.reach
    }
    pub(super) fn is_moving(&self) -> bool {
        match self.motion {
            Motion::Static => false,
            Motion::Kinematic => self.velocity != Vec3::ZERO || self.spin != Vec3::ZERO,
            Motion::Dynamic => !self.asleep,
        }
    }
}
