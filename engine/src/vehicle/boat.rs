//! Boat on lift points: each floats on the water above it, so the hull follows the waves by itself.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use super::data::BoatDef;
use super::{Gauges, ModelStep, VehicleModel, bad_save};
use crate::core::error::EngineError;
use crate::core::step::FixedStep;

pub const MAX_PONTOONS: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BoatSave {
    rudder: f32,
    last_rudder: f32,
    propeller: f32,
    last_propeller: f32,
    rpm: f32,
}

#[derive(Clone, Debug)]
pub struct Boat {
    def: BoatDef,
    now: BoatSave,
}

impl Boat {
    /// `def` has passed `VehicleDef::check`.
    pub(super) fn new(def: BoatDef) -> Self {
        Self { def, now: BoatSave::default() }
    }

    pub fn def(&self) -> &BoatDef {
        &self.def
    }

    /// Local rotation of the outboard motor, for drawing.
    pub fn outboard_rotation(&self, alpha: f32) -> Quat {
        Quat::from_rotation_y(-(self.now.last_rudder + (self.now.rudder - self.now.last_rudder) * alpha))
    }

    /// Local rotation of the propeller, for drawing.
    pub fn propeller_rotation(&self, alpha: f32) -> Quat {
        let turned = (self.now.propeller - self.now.last_propeller + PI).rem_euclid(TAU) - PI;
        Quat::from_rotation_z(self.now.last_propeller + turned * alpha)
    }
}

impl VehicleModel for Boat {
    type Save = BoatSave;

    fn step(&mut self, mut ctx: ModelStep<'_>) -> Gauges {
        (self.now.last_rudder, self.now.last_propeller) = (self.now.rudder, self.now.propeller);
        // Waves never rest, so the boat does not sleep on them.
        if ctx.water.is_some() {
            ctx.bodies.set_awake(ctx.body);
        }
        let Some(velocity) = ctx.bodies.mean_velocity(ctx.body) else { return Gauges::default() };
        let body = ctx.bodies.get(ctx.body).expect("has a velocity").clone();
        let dt = FixedStep::dt_seconds();
        let (def, input, mass) = (&self.def, ctx.input, body.mass());
        let (pose, center) = (body.pose(), body.center());
        let up = pose.rotation() * Vec3::Y;
        let level = |axis: Vec3| (pose.rotation() * axis).reject_from_normalized(Vec3::Y).normalize_or_zero();
        let (forward, right) = (level(Vec3::NEG_Z), level(Vec3::X));
        let speed = velocity.dot(forward);

        let turn = def.rudder_rate * dt;
        self.now.rudder += (input.steer * def.max_rudder - self.now.rudder).clamp(-turn, turn);
        let throttle = input.throttle * (1.0 - input.brake);

        let mut under = 0.0;
        let mut thrust = 0.0;
        if let Some(water) = ctx.water {
            let points = def.pontoons.len() as f32;
            let lift = mass * ctx.bodies.gravity.length() * def.buoyancy_scale / points;
            for &point in &def.pontoons {
                let at = pose.position() + pose.rotation() * point;
                let surface = water.sample(at.x, at.z);
                let wet = ((surface.height - at.y) / def.submerge_depth).clamp(0.0, 1.0);
                if wet == 0.0 {
                    continue;
                }
                under += wet / points;
                // Upside down the points would hold the hull just as steadily. There only the weight counts.
                let at = center + (at - center) * up.y.max(0.0);
                let v = velocity.y + body.spin().cross(at - center).y - surface.rise;
                // Never more than what stops the motion if all points do the same.
                let most = 1.0 / (body.response(at, Vec3::Y) * points);
                let damping = (def.water_vertical_damping / points * wet * dt).min(most);
                ctx.bodies.apply_impulse(ctx.body, Vec3::Y * (lift * wet * dt - v * damping), at);
            }

            let slow = |v: f32, drag: f32| -v * (drag * under * dt).min(mass);
            let ahead = forward * slow(speed, def.drag_forward * (1.0 + 3.0 * input.brake));
            let aside = right * slow(velocity.dot(right), def.drag_lateral);
            ctx.bodies.apply_impulse(ctx.body, ahead + aside, center);
            ctx.twist((up.cross(Vec3::Y) * def.righting_stiffness - body.spin() * def.angular_damping) * under * dt);

            // Pushes at the stern, but at the height of the mass centre so that power does not lift the bow.
            let screw = pose.position() + pose.rotation() * def.propeller_offset;
            let surface = water.sample(screw.x, screw.z).height;
            let bite = ((surface - screw.y) / 0.2).clamp(0.0, 1.0);
            let at = Vec3::new(screw.x, center.y, screw.z);
            thrust = throttle * bite;
            let force = if throttle > 0.0 {
                def.thrust * (1.0 - (speed / def.max_speed).clamp(0.0, 1.0).powi(4))
            } else {
                def.reverse_thrust * (1.0 - (-speed / (0.45 * def.max_speed)).clamp(0.0, 1.0).powi(4))
            };
            let jet = Quat::from_rotation_y(-self.now.rudder) * forward * (force * thrust);
            let steering = right * (def.rudder_force * speed * self.now.rudder.sin() * bite);
            ctx.bodies.apply_impulse(ctx.body, (jet + steering) * dt, at);
        }

        let turning = throttle.abs().max(0.5 * speed.abs() / def.max_speed).min(1.0);
        let target = if ctx.occupied { def.idle_rpm + (def.redline_rpm - def.idle_rpm) * turning } else { 0.0 };
        self.now.rpm += (target - self.now.rpm) * 8.0 * dt;
        // Drawn at a quarter of the engine speed, or it would seem to stand still at 60 pictures a second.
        let spin = self.now.rpm / 60.0 * TAU * 0.25 * if throttle < 0.0 { -1.0 } else { 1.0 };
        self.now.propeller = (self.now.propeller + spin * dt).rem_euclid(TAU);

        let mut gauges = Gauges {
            speed_mps: speed,
            gear: if !ctx.occupied {
                0
            } else if throttle < 0.0 {
                -1
            } else {
                1
            },
            steer_angle: self.now.rudder,
            steering_wheel_angle: self.now.rudder * def.steering_wheel_ratio,
            throttle: thrust.abs(),
            slip: (speed.abs() / def.max_speed * under).min(1.0),
            ..Default::default()
        };
        gauges.engine(self.now.rpm, def.redline_rpm);
        gauges
    }

    fn save(&self) -> BoatSave {
        self.now
    }

    fn restore(&mut self, s: &BoatSave) -> Result<(), EngineError> {
        let rudder = self.def.max_rudder * 1.001;
        let ok = s.rudder.abs() <= rudder
            && s.last_rudder.abs() <= rudder
            && (0.0..=TAU).contains(&s.propeller)
            && (0.0..=TAU).contains(&s.last_propeller)
            && (0.0..=self.def.redline_rpm).contains(&s.rpm);
        if !ok {
            return Err(bad_save("Boat", "rudder, propeller, rpm"));
        }
        self.now = *s;
        Ok(())
    }
}
