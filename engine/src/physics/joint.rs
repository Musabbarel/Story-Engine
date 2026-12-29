//! Joints between two bodies, or a body and the world.

use glam::{Quat, Vec3, Vec3A};

use super::body::Body;
use super::shape::Radians;
use super::solver::{JointKind, JointRow, hinge_angle};
use crate::core::error::{AngineError, JOINT_INVALID};
use crate::core::pool::Handle;

/// A joint to create. Positions and axes are in the world, at the poses the bodies have then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointDesc {
    anchor: Vec3,
    axis: Vec3,
    kind: JointKind,
}

impl JointDesc {
    /// Holds the bodies together at `anchor`; they can turn in every direction.
    pub const fn ball(anchor: Vec3) -> Self {
        Self { anchor, axis: Vec3::X, kind: JointKind::Ball }
    }
    /// Glues the bodies together at `anchor`.
    pub const fn fixed(anchor: Vec3) -> Self {
        Self { anchor, axis: Vec3::X, kind: JointKind::Fixed }
    }
    /// Door or lid: turns about `axis` through `anchor`. The angle is 0 now and grows when the first
    /// body turns counter-clockwise, seen against the axis direction.
    pub const fn hinge(anchor: Vec3, axis: Vec3) -> Self {
        Self { anchor, axis, kind: JointKind::Hinge { limits: None, speed: 0.0, torque: 0.0, friction: 0.0 } }
    }
    /// Smallest and largest hinge angle. The range must contain 0 and stay within 175 degrees.
    pub const fn limits(mut self, min: Radians, max: Radians) -> Self {
        if let JointKind::Hinge { limits, .. } = &mut self.kind {
            *limits = Some((min.get(), max.get()));
        }
        self
    }
    /// Torque in newton metres that a hinge resists with. Holds a door where it is left.
    pub const fn friction(mut self, newton_metres: f32) -> Self {
        if let JointKind::Hinge { friction, .. } = &mut self.kind {
            *friction = newton_metres;
        }
        self
    }

    pub(super) fn check(&self) -> Result<(), AngineError> {
        let bad =
            |what: &str, measured: String, limit: &str| Err(AngineError::new(JOINT_INVALID, what, measured, limit));
        if !self.anchor.is_finite() || self.axis.try_normalize().is_none() {
            return bad("anchor or axis", format!("{} / {}", self.anchor, self.axis), "finite, axis not zero");
        }
        if let JointKind::Hinge { limits, friction, .. } = self.kind {
            let end = 175f32.to_radians();
            if let Some((min, max)) = limits.filter(|l| !(-end..=0.0).contains(&l.0) || !(0.0..=end).contains(&l.1)) {
                let measured = format!("{} to {} degrees", min.to_degrees(), max.to_degrees());
                return bad("hinge limits", measured, "-175..=0 to 0..=175 degrees");
            }
            if !(friction.is_finite() && friction >= 0.0) {
                return bad("hinge friction", format!("{friction} N m"), "finite and >= 0");
            }
        }
        Ok(())
    }
}

/// A live joint. Opaque: use the `Bodies` methods that take its handle.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Joint {
    pub(super) a: Handle<Body>,
    pub(super) b: Option<Handle<Body>>,
    pub(super) row: JointRow,
}

impl Joint {
    pub(super) fn new(
        a: Handle<Body>,
        ba: Option<&Body>,
        b: Option<Handle<Body>>,
        bb: Option<&Body>,
        d: JointDesc,
    ) -> Self {
        // The joint frame has its X along the axis and is the same in both bodies now.
        let frame = Quat::from_rotation_arc(Vec3::X, d.axis.normalize());
        let local = |b: Option<&Body>| match b {
            Some(b) => {
                let back = b.pose.rotation().conjugate();
                (back * (d.anchor - b.center()), back * frame)
            }
            None => (d.anchor, frame),
        };
        let ((anchor_a, frame_a), (anchor_b, frame_b)) = (local(ba), local(bb));
        let row = JointRow {
            a: 0,
            b: 0,
            anchor_a,
            anchor_b,
            frame_a,
            frame_b,
            between: Vec3::ZERO,
            kind: d.kind,
            impulse: Vec3A::ZERO,
            turn_impulse: Vec3A::ZERO,
            motor_impulse: 0.0,
            limit_impulse: [0.0; 2],
        };
        Self { a, b, row }
    }

    pub(super) fn prepare(&mut self, a: &Body, b: Option<&Body>, world: u32) {
        self.row.a = self.a.slot() as u32;
        self.row.b = self.b.map_or(world, |b| b.slot() as u32);
        self.row.between = a.center() - b.map_or(Vec3::ZERO, |b| b.center());
    }

    pub(super) fn angle(&self, a: Quat, b: Quat) -> Option<f32> {
        matches!(self.row.kind, JointKind::Hinge { .. })
            .then(|| hinge_angle(a * self.row.frame_a, b * self.row.frame_b))
    }

    /// False when nothing changed or the joint is no hinge.
    pub(super) fn set_motor(&mut self, new_speed: f32, new_torque: f32) -> bool {
        let JointKind::Hinge { speed, torque, .. } = &mut self.row.kind else { return false };
        let usable = new_speed.is_finite() && new_torque.is_finite();
        if !usable || (*speed, *torque) == (new_speed, new_torque.max(0.0)) {
            return false;
        }
        (*speed, *torque) = (new_speed, new_torque.max(0.0));
        true
    }
}
