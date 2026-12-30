//! Shapes, poses, bounding boxes and colliders.

use std::sync::Arc;

use glam::{DMat3, DVec3, Mat3, Quat, Vec3};

use super::narrow::{Cloud, thickness};
use crate::core::error::{EngineError, HULL_INVALID, SHAPE_INVALID};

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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SurfaceId(pub u16);

/// 32 collision layers as bits. An object is seen by a query when they share at least one bit.
/// The default is `NONE`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pose {
    position: Vec3,
    rotation: Quat,
}

impl Pose {
    /// A validated saved rotation already has the exact bits used by the simulation.
    pub(crate) fn from_saved(position: Vec3, rotation: Quat) -> Self {
        Self { position, rotation }
    }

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
    /// `local` is given in this pose's frame; the result is in the frame this pose is in.
    pub(crate) fn then(&self, local: Pose) -> Pose {
        Pose::new(self.position + self.rotation * local.position, self.rotation * local.rotation)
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
    Hull(Arc<Hull>),
}

/// A validated collision shape around its local origin. Cloning never allocates.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape(pub(super) Kind);

impl Shape {
    pub fn sphere(radius: f32) -> Result<Self, EngineError> {
        check("sphere radius", radius, MIN_SIZE)?;
        Ok(Self(Kind::Sphere { radius }))
    }

    /// Capsule along local Y. `height` is the full height, caps included: at least `2 * radius`.
    pub fn capsule(radius: f32, height: f32) -> Result<Self, EngineError> {
        check("capsule radius", radius, MIN_SIZE)?;
        check("capsule height", height, 2.0 * radius)?;
        Ok(Self(Kind::Capsule { radius, half: height * 0.5 - radius }))
    }

    /// Box from its half extents (half of width, height, depth).
    pub fn cuboid(half: Vec3) -> Result<Self, EngineError> {
        for h in half.to_array() {
            check("box half extent", h, MIN_SIZE)?;
        }
        Ok(Self(Kind::Box { half }))
    }

    /// Convex hull of 4 to 32 points that are not all in one plane. Points inside the hull are
    /// allowed and only cost time. Allocates once; clones share the points.
    pub fn hull(points: &[Vec3]) -> Result<Self, EngineError> {
        let bad = |measured: String, limit: &str| Err(EngineError::new(HULL_INVALID, "Shape::hull", measured, limit));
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
        Ok(Self(Kind::Hull(Arc::new(Hull::new(points)))))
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
            Kind::Hull(hull) => {
                let m = Mat3::from_quat(pose.rotation);
                hull.points.iter().fold(Aabb::EMPTY, |b, &p| {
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
            Kind::Hull(hull) => Cloud::new(hull.points.iter().map(|&p| at(p)), 0.0),
        }
    }
}

/// Corners of a box face, counter-clockwise from outside. Corner bits: 1 = +x, 2 = +y, 4 = +z.
/// Order: -x, +x, -y, +y, -z, +z.
const BOX_FACES: [[u8; 4]; 6] = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];

/// Mass properties of a solid of density 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct UnitMass {
    pub volume: f32,
    pub center: Vec3,
    /// About `center`.
    pub inertia: Mat3,
}

#[derive(Debug, PartialEq)]
pub(super) struct Hull {
    pub(super) points: Arc<[Vec3]>,
    /// Outward normal and range in `corners`.
    faces: Vec<(Vec3, u16, u16)>,
    corners: Vec<u8>,
    mass: UnitMass,
    /// Distance from the mass centre to the nearest face.
    inner_radius: f32,
}

impl Hull {
    /// Finds the faces by testing the plane of every point triple. Slow, but only at load, for at
    /// most 32 points.
    fn new(points: &[Vec3]) -> Self {
        let p: Vec<DVec3> = points.iter().map(|p| p.as_dvec3()).collect();
        let size = p.iter().map(|q| q.distance(p[0])).fold(0.0, f64::max);
        let flat = 1e-5 * size;
        let mut planes: Vec<(DVec3, f64)> = Vec::new();
        let (mut faces, mut corners) = (Vec::new(), Vec::new());
        for i in 0..p.len() {
            for j in 0..i {
                for k in 0..j {
                    let n = (p[j] - p[i]).cross(p[k] - p[i]);
                    if n.length() < flat * size {
                        continue;
                    }
                    for n in [n.normalize(), -n.normalize()] {
                        let d = n.dot(p[i]);
                        let is_outer = p.iter().all(|q| n.dot(*q) <= d + flat);
                        if is_outer && !planes.iter().any(|q| q.0.dot(n) > 1.0 - 1e-6) {
                            planes.push((n, d));
                            let first = corners.len();
                            corners.extend(outline(&p, n, d - flat));
                            faces.push((n.as_vec3(), first as u16, corners.len() as u16));
                        }
                    }
                }
            }
        }
        // Sum over tetrahedra from the first point: volume, first and second moments.
        let (mut volume, mut first_moment, mut second) = (0.0, DVec3::ZERO, DMat3::ZERO);
        for &(_, first, end) in &faces {
            let loop_ = &corners[first as usize..end as usize];
            for w in loop_[1..].windows(2) {
                let [a, b, c] = [loop_[0], w[0], w[1]].map(|i| p[i as usize] - p[0]);
                let v = a.dot(b.cross(c)) / 6.0;
                let sum = a + b + c;
                volume += v;
                first_moment += sum * (v / 4.0);
                for q in [a, b, c, sum] {
                    second += outer(q) * (v / 20.0);
                }
            }
        }
        let center = first_moment / volume;
        let second = second - outer(center) * volume;
        let trace = second.x_axis.x + second.y_axis.y + second.z_axis.z;
        let inertia = DMat3::from_diagonal(DVec3::splat(trace)) - second;
        let center = center + p[0];
        let inner = planes.iter().map(|(n, d)| d - n.dot(center)).fold(f64::INFINITY, f64::min);
        let mass = UnitMass { volume: volume as f32, center: center.as_vec3(), inertia: inertia.as_mat3() };
        Self { points: points.into(), faces, corners, mass, inner_radius: inner as f32 }
    }
}

fn outer(q: DVec3) -> DMat3 {
    DMat3::from_cols(q * q.x, q * q.y, q * q.z)
}

/// Counter-clockwise convex outline of the points above `min` along `n`.
fn outline(p: &[DVec3], n: DVec3, min: f64) -> Vec<u8> {
    let (x, y) = n.any_orthonormal_pair();
    // `x`, `y`, `n` must be right-handed for the order to be counter-clockwise from outside.
    let y = if x.cross(y).dot(n) < 0.0 { -y } else { y };
    let mut on: Vec<(f64, f64, u8)> =
        (0u8..).zip(p).filter(|(_, q)| n.dot(**q) >= min).map(|(i, q)| (q.dot(x), q.dot(y), i)).collect();
    on.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    on.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    // Monotone chain: lower half forwards, upper half backwards.
    let mut out: Vec<(f64, f64, u8)> = Vec::new();
    for pass in 0..2 {
        let start = out.len();
        for &q in &on {
            while out.len() >= start + 2 {
                let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
                if (b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0) > 0.0 {
                    break;
                }
                out.pop();
            }
            out.push(q);
        }
        out.pop();
        if pass == 0 {
            on.reverse();
        }
    }
    out.iter().map(|q| q.2).collect()
}

/// How far the solver's copy of a shape lies inside the real one, in metres. See `core`.
const INSET: f32 = 0.01;

impl Shape {
    pub(super) fn unit_mass(&self) -> UnitMass {
        let pi = std::f32::consts::PI;
        let (volume, inertia) = match &self.0 {
            Kind::Sphere { radius } => {
                let v = 4.0 / 3.0 * pi * radius.powi(3);
                (v, Vec3::splat(0.4 * v * radius * radius))
            }
            Kind::Capsule { radius: r, half } => {
                let (tube, ball) = (pi * r * r * 2.0 * half, 4.0 / 3.0 * pi * r.powi(3));
                let along = tube * 0.5 * r * r + ball * 0.4 * r * r;
                let across =
                    tube * (r * r / 4.0 + half * half / 3.0) + ball * (0.4 * r * r + half * half + 0.75 * half * r);
                (tube + ball, Vec3::new(across, along, across))
            }
            Kind::Box { half } => {
                let v = 8.0 * half.x * half.y * half.z;
                let q = *half * *half;
                (v, Vec3::new(q.y + q.z, q.x + q.z, q.x + q.y) * (v / 3.0))
            }
            Kind::Hull(hull) => return hull.mass,
        };
        UnitMass { volume, center: Vec3::ZERO, inertia: Mat3::from_diagonal(inertia) }
    }

    /// Radius of a ball around the mass centre that fits inside.
    pub(super) fn inner_radius(&self) -> f32 {
        match &self.0 {
            Kind::Sphere { radius } | Kind::Capsule { radius, .. } => *radius,
            Kind::Box { half } => half.min_element(),
            Kind::Hull(hull) => hull.inner_radius,
        }
    }

    /// The shape made slightly smaller, without radius. Touching solids still have a gap between
    /// their cores, so GJK gives the contact direction and the slower EPA is rarely needed.
    pub(super) fn core(&self, pose: Pose) -> Cloud {
        match &self.0 {
            Kind::Box { half } => {
                Self(Kind::Box { half: *half - half.min(Vec3::splat(4.0 * INSET)) * 0.25 }).cloud(pose)
            }
            Kind::Hull(hull) => {
                let center = hull.mass.center;
                let reach = hull.points.iter().map(|p| p.distance(center)).fold(0.0, f32::max);
                let shrink = 1.0 - (INSET / reach).min(0.25);
                let m = Mat3::from_quat(pose.rotation).as_dmat3();
                let at = |p: &Vec3| pose.position.as_dvec3() + m * (center + (*p - center) * shrink).as_dvec3();
                Cloud::new(hull.points.iter().map(at), 0.0)
            }
            _ => self.cloud(pose),
        }
    }

    /// The flat face that points most along `dir` (local, unit): its normal and corner numbers. A
    /// capsule answers with its axis, a ball with its centre; their normal is `dir` itself.
    pub(super) fn face(&self, dir: Vec3) -> (Vec3, &[u8]) {
        match &self.0 {
            Kind::Sphere { .. } => (dir, &[0]),
            Kind::Capsule { .. } => (dir, &[0, 1]),
            Kind::Box { .. } => {
                let axis = dir.abs().max_position();
                let mut normal = Vec3::ZERO;
                normal[axis] = 1f32.copysign(dir[axis]);
                (normal, &BOX_FACES[2 * axis + usize::from(dir[axis] > 0.0)])
            }
            Kind::Hull(hull) => {
                let mut best = (f32::NEG_INFINITY, &hull.faces[0]);
                for f in &hull.faces {
                    let d = f.0.dot(dir);
                    if d > best.0 {
                        best = (d, f);
                    }
                }
                let &(normal, first, end) = best.1;
                (normal, &hull.corners[first as usize..end as usize])
            }
        }
    }
}

fn check(what: &str, value: f32, min: f32) -> Result<(), EngineError> {
    if value.is_finite() && value >= min {
        return Ok(());
    }
    Err(EngineError::new(SHAPE_INVALID, what, format!("{value} m"), format!("finite and >= {min} m")))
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
    pub(super) fn set_shape(&mut self, shape: Shape, pose: Pose) {
        self.shape = shape;
        self.set_pose(pose);
    }
    /// The only way to move a collider: keeps the bounding box in step with the pose.
    pub fn set_pose(&mut self, pose: Pose) {
        self.pose = pose;
        self.aabb = self.shape.aabb(pose);
    }
}
