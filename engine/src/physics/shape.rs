//! Shapes, poses, bounding boxes and colliders.

use std::sync::Arc;

use glam::{Mat3, Quat, Vec3};

use super::narrow::{Cloud, thickness};
use crate::core::error::{AngineError, HULL_INVALID, SHAPE_INVALID};

pub const MAX_HULL_VERTICES: usize = 32;
/// Smallest accepted radius, half extent or hull thickness, in metres.
const MIN_SIZE: f32 = 1e-3;

/// An angle. Built from degrees or radians by name, so the unit cannot be mixed up.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Radians(f32);

impl Radians {
    pub const fn new(radians: f32) -> Self {
        Self(radians)
    }
    pub const fn from_degrees(degrees: f32) -> Self {
        Self(degrees.to_radians())
    }
    pub const fn get(self) -> f32 {
        self.0
    }
}

/// Material number carried by every collision object (footstep sound, bullet mark).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SurfaceId(pub u16);

/// 32 collision layers as bits. An object is seen by a query when they share at least one bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Layers(pub u32);

impl Layers {
    pub const NONE: Self = Self(0);
    pub const DEFAULT: Self = Self(1);
    pub const ALL: Self = Self(u32::MAX);

    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

/// Position in metres and a unit rotation. `new` normalises, so a pose never scales a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    position: Vec3,
    rotation: Quat,
}

impl Pose {
    /// A rotation that cannot be normalised becomes the identity.
    pub fn new(position: Vec3, rotation: Quat) -> Self {
        let len = rotation.length();
        let usable = len.is_finite() && len > 1e-6;
        Self { position, rotation: if usable { rotation / len } else { Quat::IDENTITY } }
    }
    pub const fn at(position: Vec3) -> Self {
        Self { position, rotation: Quat::IDENTITY }
    }
    pub const fn position(&self) -> Vec3 {
        self.position
    }
    pub const fn rotation(&self) -> Quat {
        self.rotation
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub(super) const EMPTY: Self = Self { min: Vec3::INFINITY, max: Vec3::NEG_INFINITY };

    pub(super) fn around(points: &[Vec3]) -> Self {
        points.iter().fold(Self::EMPTY, |b, &p| Self { min: b.min.min(p), max: b.max.max(p) })
    }
    pub(super) fn union(self, o: Self) -> Self {
        Self { min: self.min.min(o.min), max: self.max.max(o.max) }
    }
    pub(super) fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    pub(super) fn half(&self) -> Vec3 {
        (self.max - self.min) * 0.5
    }
    pub(super) fn half_area(&self) -> f32 {
        let d = self.max - self.min;
        d.x * d.y + d.y * d.z + d.z * d.x
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Kind {
    Sphere {
        radius: f32,
    },
    /// Segment along local Y from -half to +half, inflated by radius.
    Capsule {
        radius: f32,
        half: f32,
    },
    Box {
        half: Vec3,
    },
    Hull(Arc<[Vec3]>),
}

/// A validated collision shape around its local origin. Cloning never allocates.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape(pub(super) Kind);

impl Shape {
    pub fn sphere(radius: f32) -> Result<Self, AngineError> {
        check("sphere radius", radius, MIN_SIZE)?;
        Ok(Self(Kind::Sphere { radius }))
    }

    /// Capsule along local Y. `height` is the full height, caps included: at least `2 * radius`.
    pub fn capsule(radius: f32, height: f32) -> Result<Self, AngineError> {
        check("capsule radius", radius, MIN_SIZE)?;
        check("capsule height", height, 2.0 * radius)?;
        Ok(Self(Kind::Capsule { radius, half: height * 0.5 - radius }))
    }

    /// Box from its half extents (half of width, height, depth).
    pub fn cuboid(half: Vec3) -> Result<Self, AngineError> {
        for h in half.to_array() {
            check("box half extent", h, MIN_SIZE)?;
        }
        Ok(Self(Kind::Box { half }))
    }

    /// Convex hull of 4 to 32 points that are not all in one plane. Points inside the hull are
    /// allowed and only cost time. Allocates once; clones share the points.
    pub fn hull(points: &[Vec3]) -> Result<Self, AngineError> {
        let bad = |measured: String, limit: &str| Err(AngineError::new(HULL_INVALID, "Shape::hull", measured, limit));
        if !(4..=MAX_HULL_VERTICES).contains(&points.len()) {
            return bad(format!("{} points", points.len()), "4..=32 points");
        }
        if let Some(i) = points.iter().position(|p| !p.is_finite()) {
            return bad(format!("point {i} is not finite"), "finite coordinates");
        }
        let t = thickness(points);
        if t < f64::from(MIN_SIZE) {
            return bad(format!("{t} m thick"), "at least 0.001 m thick in every direction");
        }
        Ok(Self(Kind::Hull(points.into())))
    }

    pub fn aabb(&self, pose: Pose) -> Aabb {
        let around = |half: Vec3| Aabb { min: pose.position - half, max: pose.position + half };
        match &self.0 {
            Kind::Sphere { radius } => around(Vec3::splat(*radius)),
            Kind::Capsule { radius, half } => {
                around((pose.rotation * Vec3::new(0.0, *half, 0.0)).abs() + Vec3::splat(*radius))
            }
            Kind::Box { half } => {
                let m = Mat3::from_quat(pose.rotation);
                around(m.x_axis.abs() * half.x + m.y_axis.abs() * half.y + m.z_axis.abs() * half.z)
            }
            Kind::Hull(points) => {
                let m = Mat3::from_quat(pose.rotation);
                points.iter().fold(Aabb::EMPTY, |b, &p| {
                    let w = pose.position + m * p;
                    Aabb { min: b.min.min(w), max: b.max.max(w) }
                })
            }
        }
    }

    /// World-space point cloud plus radius: the only form the narrowphase works on.
    pub(super) fn cloud(&self, pose: Pose) -> Cloud {
        let m = Mat3::from_quat(pose.rotation).as_dmat3();
        let origin = pose.position.as_dvec3();
        let at = |p: Vec3| origin + m * p.as_dvec3();
        match &self.0 {
            Kind::Sphere { radius } => Cloud::new([origin], *radius),
            Kind::Capsule { radius, half } => {
                let h = Vec3::new(0.0, *half, 0.0);
                Cloud::new([at(-h), at(h)], *radius)
            }
            Kind::Box { half } => {
                let sign = |bits: usize, bit: usize| if bits & bit == 0 { -1.0 } else { 1.0 };
                let corner = |i| at(*half * Vec3::new(sign(i, 1), sign(i, 2), sign(i, 4)));
                Cloud::new((0..8).map(corner), 0.0)
            }
            Kind::Hull(points) => Cloud::new(points.iter().map(|&p| at(p)), 0.0),
        }
    }
}

fn check(what: &str, value: f32, min: f32) -> Result<(), AngineError> {
    if value.is_finite() && value >= min {
        return Ok(());
    }
    Err(AngineError::new(SHAPE_INVALID, what, format!("{value} m"), format!("finite and >= {min} m")))
}

/// A shape placed in the world. `id` is yours: queries report it back in `ObjectId`.
#[derive(Clone, Debug, PartialEq)]
pub struct Collider {
    pub id: u32,
    pub layers: Layers,
    pub surface: SurfaceId,
    shape: Shape,
    pose: Pose,
    aabb: Aabb,
}

impl Collider {
    /// Layer `DEFAULT`, surface 0. Set the public fields to change them.
    pub fn new(id: u32, shape: Shape, pose: Pose) -> Self {
        let aabb = shape.aabb(pose);
        Self { id, layers: Layers::DEFAULT, surface: SurfaceId(0), shape, pose, aabb }
    }
    pub const fn shape(&self) -> &Shape {
        &self.shape
    }
    pub const fn pose(&self) -> Pose {
        self.pose
    }
    pub const fn aabb(&self) -> Aabb {
        self.aabb
    }
    /// The only way to move a collider: keeps the bounding box in step with the pose.
    pub fn set_pose(&mut self, pose: Pose) {
        self.pose = pose;
        self.aabb = self.shape.aabb(pose);
    }
}
