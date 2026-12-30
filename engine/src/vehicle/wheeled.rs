//! Car on four suspension rays: springs, engine with gears, brakes, steering, arcade grip.
//!
//! Every force of a step is one impulse before `Bodies::step`. An impulse that opposes motion stays
//! stable only if it never takes more speed than there is, so each is limited by the mass felt at its
//! point, divided by the number of wheels that push at the same time (`share`).

use std::f32::consts::{PI, TAU};

use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

use super::data::WheeledDef;
use super::{Gauges, ModelStep, VehicleModel, bad_save};
use crate::core::error::AngineError;
use crate::core::step::FixedStep;
use crate::physics::{Bodies, Filter, Layers, Motion, ObjectId, Pose};

pub const WHEEL_COUNT: usize = 4;

/// The ray starts this far above the mount, inside the chassis, so that a wheel pressed into a kerb
/// still finds the ground.
const RAY_ABOVE: f32 = 0.22;
/// Share of the engine and of the brake for front and rear wheels.
const DRIVE: [f32; WHEEL_COUNT] = [0.2, 0.2, 0.3, 0.3];
const BRAKE: [f32; WHEEL_COUNT] = [0.3, 0.3, 0.2, 0.2];
/// Below this height of the car's up vector it lies on its side or roof.
const TIPPED: f32 = 0.35;
/// Radians per second while it turns itself back over.
const RIGHTING_SPIN: f32 = 2.5;
/// Most speed a wheel gives a loose body under it in one step. Without the limit a car would shoot a
/// light crate through the floor.
const MAX_KICK: f32 = 0.5;

/// Wheels are ordered front left, front right, rear left, rear right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WheelState {
    pub grounded: bool,
    /// From the mount down to the hub, metres.
    pub extension: f32,
    /// Rolled angle, `0..TAU`.
    pub roll: f32,
    /// Radians, positive left.
    pub steer: f32,
    /// `0..=1`: how far the tyre is past its grip.
    pub slip: f32,
    /// Newtons on the ground.
    pub load: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WheeledSave {
    wheels: [WheelState; WHEEL_COUNT],
    last_wheels: [WheelState; WHEEL_COUNT],
    steer: f32,
    rpm: f32,
    gear: i8,
    /// Seconds on the side or roof.
    tipped: f32,
}

#[derive(Clone, Debug)]
pub struct Wheeled {
    def: WheeledDef,
    now: WheeledSave,
}

#[derive(Clone, Copy)]
struct Contact {
    point: Vec3,
    normal: Vec3,
    object: ObjectId,
    ground_velocity: Vec3,
}

impl Wheeled {
    /// `def` has passed `VehicleDef::check`.
    pub(super) fn new(def: WheeledDef) -> Self {
        let wheels = [WheelState { extension: def.suspension_rest, ..Default::default() }; WHEEL_COUNT];
        Self { def, now: WheeledSave { wheels, last_wheels: wheels, steer: 0.0, rpm: 0.0, gear: 1, tipped: 0.0 } }
    }

    pub fn def(&self) -> &WheeledDef {
        &self.def
    }

    pub fn wheels(&self) -> &[WheelState; WHEEL_COUNT] {
        &self.now.wheels
    }

    /// Lies on its side or roof for longer than half a second. With a driver it rights itself after
    /// `auto_right_delay`; when that is 0 the game has to help.
    pub fn is_overturned(&self) -> bool {
        self.now.tipped > 0.5
    }

    /// Hub pose of wheel `index` for drawing, given `Vehicle::body_pose` with the same `alpha`.
    pub fn wheel_pose(&self, body: Pose, index: usize, alpha: f32) -> Pose {
        let (a, b) = (&self.now.last_wheels[index], &self.now.wheels[index]);
        let mix = |a: f32, b: f32| a + (b - a) * alpha;
        // The short way round, also from TAU back to 0.
        let rolled = (b.roll - a.roll + PI).rem_euclid(TAU) - PI;
        let turn = Quat::from_rotation_y(mix(a.steer, b.steer)) * Quat::from_rotation_x(-a.roll - rolled * alpha);
        let hub = self.def.wheel_mounts[index] - Vec3::Y * mix(a.extension, b.extension);
        body.then(Pose::new(hub, turn))
    }

    /// Casts the four rays. Returns the contacts and whether the ground is as it was a step ago.
    fn find_ground(&mut self, ctx: &ModelStep<'_>, pose: Pose) -> ([Option<Contact>; WHEEL_COUNT], bool) {
        let up = pose.rotation() * Vec3::Y;
        let filter = Filter { layers: Layers::ALL, exclude: Some(Bodies::object(ctx.body)) };
        let rest = self.def.suspension_rest;
        let mut same = true;
        let mut contacts = [None; WHEEL_COUNT];
        for (i, wheel) in self.now.wheels.iter_mut().enumerate() {
            let before = (wheel.grounded, wheel.extension);
            let from = pose.position() + pose.rotation() * self.def.wheel_mounts[i] + up * RAY_ABOVE;
            let hit = ctx.scene().raycast(from, -up, RAY_ABOVE + rest + self.def.wheel_radius, filter);
            // A wall beside a wheel is no ground.
            let hit = hit.filter(|h| h.normal.dot(up) > 0.2);
            wheel.grounded = hit.is_some();
            wheel.extension = hit.map_or(rest, |h| (h.distance - RAY_ABOVE - self.def.wheel_radius).clamp(0.0, rest));
            contacts[i] = hit.map(|h| {
                let ground = ctx.bodies.handle(h.object).and_then(|b| ctx.bodies.get(b));
                let ground_velocity = ground.map_or(Vec3::ZERO, |b| b.velocity_at(h.point));
                same &= ground.is_none_or(|b| b.is_asleep() || b.motion() == Motion::Static);
                Contact { point: h.point, normal: h.normal, object: h.object, ground_velocity }
            });
            same &= before.0 == wheel.grounded && (before.1 - wheel.extension).abs() < 0.005;
        }
        (contacts, same)
    }

    /// Unit vectors on the ground: where wheel `index` rolls, and to its right.
    fn directions(&self, index: usize, pose: Pose, normal: Vec3) -> (Vec3, Vec3) {
        let ahead = pose.rotation() * Quat::from_rotation_y(self.now.wheels[index].steer) * Vec3::NEG_Z;
        let along = ahead.reject_from_normalized(normal).normalize_or_zero();
        (along, along.cross(normal))
    }

    /// Changes at most one gear per step. Gaps between the thresholds keep it from hunting.
    fn update_engine(&mut self, speed: f32, throttle: f32, running: bool) {
        let (gears, now) = (&self.def.gears, &mut self.now);
        let last = gears[gears.len() - 1];
        let revs = |gear: i8| speed.max(0.0) / self.def.max_speed * gears[gear as usize - 1] / last;
        now.gear = match now.gear {
            _ if !running => 0,
            _ if speed < -0.35 => -1,
            g if g < 1 => 1,
            g if (g as usize) < gears.len() && revs(g) > 0.95 => g + 1,
            g if g > 1 && revs(g - 1) < 0.75 => g - 1,
            g => g,
        };
        let turning = match now.gear {
            0 => 0.0,
            -1 => -speed / self.def.max_reverse_speed,
            g => revs(g),
        };
        let (idle, redline) = (self.def.idle_rpm, self.def.redline_rpm);
        let target = if running { idle + (redline - idle) * turning.max(throttle * 0.35).min(1.0) } else { 0.0 };
        now.rpm += (target - now.rpm) * 10.0 * FixedStep::dt_seconds();
    }

    fn gauges(&self, speed: f32, throttle: f32) -> Gauges {
        let now = &self.now;
        let mut gauges = Gauges {
            speed_mps: speed,
            gear: now.gear,
            steer_angle: now.steer,
            steering_wheel_angle: now.steer * self.def.steering_wheel_ratio,
            throttle,
            slip: now.wheels.iter().map(|w| w.slip).fold(0.0, f32::max),
            ..Default::default()
        };
        gauges.engine(now.rpm, self.def.redline_rpm);
        gauges
    }
}

fn outer(v: Vec3) -> Mat3 {
    Mat3::from_cols(v * v.x, v * v.y, v * v.z)
}

impl VehicleModel for Wheeled {
    type Save = WheeledSave;

    fn step(&mut self, ctx: ModelStep<'_>) -> Gauges {
        self.now.last_wheels = self.now.wheels;
        let Some(velocity) = ctx.bodies.mean_velocity(ctx.body) else { return Gauges::default() };
        let body = ctx.bodies.get(ctx.body).expect("has a velocity").clone();
        let dt = FixedStep::dt_seconds();
        let (input, gravity, mass) = (ctx.input, ctx.bodies.gravity, body.mass());
        let (pose, center) = (body.pose(), body.center());
        let [right, up, forward] = [Vec3::X, Vec3::Y, Vec3::NEG_Z].map(|axis| pose.rotation() * axis);
        let speed = velocity.dot(forward);

        let fast = (speed.abs() / self.def.steer_speed_ref).min(1.0);
        let most = self.def.max_steer * (1.0 + fast * (self.def.high_speed_steer_factor - 1.0));
        let turn = self.def.steer_rate * dt;
        self.now.steer += (input.steer * most - self.now.steer).clamp(-turn, turn);
        for wheel in &mut self.now.wheels[..2] {
            wheel.steer = self.now.steer;
        }

        let (contacts, same_ground) = self.find_ground(&ctx, pose);
        let on_ground = contacts.iter().flatten().count() as f32;
        let tipped = up.y < TIPPED && on_ground <= 1.0;
        let rights_itself = tipped && ctx.occupied && self.def.auto_right_delay > 0.0;

        if body.is_asleep() {
            let braked = input.handbrake || input.brake > 0.1;
            let rolls = !braked && gravity.dot(forward).abs() > self.def.rolling_resistance * gravity.length();
            if input.throttle == 0.0 && !rolls && same_ground && !rights_itself {
                self.update_engine(0.0, 0.0, ctx.occupied);
                return self.gauges(0.0, 0.0);
            }
            ctx.bodies.wake(ctx.body);
        }

        // Throttle against the motion brakes first.
        let against = input.throttle * speed < 0.0 && speed.abs() > 1.2;
        let brake = if against { input.brake.max(input.throttle.abs()) } else { input.brake };
        let throttle = if against { 0.0 } else { input.throttle };
        let engine = if throttle > 0.0 {
            throttle * self.def.engine_force * (1.0 - (speed / self.def.max_speed).clamp(0.0, 1.0).powi(4))
        } else {
            throttle * self.def.reverse_force * (1.0 - (-speed / self.def.max_reverse_speed).clamp(0.0, 1.0).powi(4))
        };

        // Speed of the car over the ground at `point` along `dir`, and the impulse that would stop it if
        // all wheels do the same.
        let motion = |c: &Contact, point: Vec3, dir: Vec3| {
            let v = (velocity + body.spin().cross(point - center) - c.ground_velocity).dot(dir);
            (v, -v / (body.response(point, dir) * on_ground))
        };
        // Wheels push beside the mass centre, not below it: low forces would tip the car over in turns.
        let beside = |c: &Contact| c.point + up * (center - c.point).dot(up);

        let squeeze = |i: usize| self.def.suspension_rest - self.now.wheels[i].extension;
        let mut loads = [0.0f32; WHEEL_COUNT];
        for (i, c) in contacts.iter().enumerate() {
            let Some(c) = c else { continue };
            let (v, stop) = motion(c, beside(c), c.normal);
            let damping = (-v * self.def.spring_damping * dt).clamp(-stop.abs(), stop.abs()) / dt;
            let roll = (squeeze(i) - squeeze(i ^ 1)) * self.def.anti_roll;
            let limit = 3.5 * mass * gravity.length();
            loads[i] = (squeeze(i) * self.def.spring_stiffness + damping + roll).clamp(0.0, limit);
        }

        // What each wheel can hold back along its rolling direction, newtons.
        let holds: [f32; WHEEL_COUNT] = std::array::from_fn(|i| {
            let hand = if input.handbrake && i >= 2 { self.def.handbrake_force * 0.5 } else { 0.0 };
            let coast = if throttle == 0.0 {
                self.def.rolling_resistance * loads[i] + self.def.coast_drag * speed.abs() / 4.0
            } else {
                0.0
            };
            if contacts[i].is_some() { brake * self.def.brake_force * BRAKE[i] + hand + coast } else { 0.0 }
        });
        let (all_loads, all_holds) = (loads.iter().sum::<f32>().max(1.0), holds.iter().sum::<f32>().max(1.0));

        // Tyres carry the pull of a slope, sideways always and ahead with the brakes. A turned front wheel
        // does a part of both, so to stand still the shares must add up to exactly the pull.
        let ground = contacts.iter().flatten().map(|c| c.normal).sum::<Vec3>().normalize_or(up);
        let mut pull = (gravity * mass * dt).reject_from_normalized(ground);
        if all_holds * dt > pull.length() {
            let mut sum = outer(ground);
            for (i, c) in contacts.iter().enumerate() {
                let Some(c) = c else { continue };
                let (along, side) = self.directions(i, pose, c.normal);
                sum += outer(side) * (loads[i] / all_loads) + outer(along) * (holds[i] / all_holds);
            }
            // Close to singular with too few wheels on the ground.
            if sum.determinant() > 0.01 {
                pull = sum.inverse() * pull;
            }
        }

        for (i, contact) in contacts.iter().enumerate() {
            let locked = input.handbrake && i >= 2;
            let Some(c) = contact else {
                let wheel = &mut self.now.wheels[i];
                (wheel.load, wheel.slip) = (0.0, 0.0);
                let spin = if locked { 0.0 } else { throttle * self.def.max_speed * 0.5 / self.def.wheel_radius };
                wheel.roll = (wheel.roll + spin * dt).rem_euclid(TAU);
                continue;
            };
            let (along, side) = self.directions(i, pose, c.normal);
            let patch = beside(c) - up * self.def.roll_arm;

            let (v_along, stop_along) = motion(c, patch, along);
            let (_, stop_side) = motion(c, patch, side);
            let hold = (stop_along - pull.dot(along) * holds[i] / all_holds).clamp(-holds[i] * dt, holds[i] * dt);
            let push =
                along * (engine * DRIVE[i] * dt + hold) + side * (stop_side - pull.dot(side) * loads[i] / all_loads);

            // One limit for both directions. Past it the grip falls off to `slide_grip_factor`.
            let drifts = locked && velocity.length() > 1.5;
            let grip = self.def.grip * if drifts { self.def.handbrake_grip_factor } else { 1.0 };
            let most = loads[i] * grip * dt;
            let over = (push.length() / most.max(1e-6) - 1.0).clamp(0.0, 1.0);
            let push = push.clamp_length_max(most * (1.0 + over * (self.def.slide_grip_factor - 1.0)));

            let press = c.normal * (loads[i] * dt);
            ctx.bodies.apply_impulse(ctx.body, press, beside(c));
            ctx.bodies.apply_impulse(ctx.body, push, patch);
            if let Some(under) = ctx.bodies.handle(c.object) {
                let kick = MAX_KICK * ctx.bodies.get(under).map_or(0.0, |b| b.mass());
                ctx.bodies.apply_impulse(under, -(press + push).clamp_length_max(kick), c.point);
            }

            let wheel = &mut self.now.wheels[i];
            (wheel.load, wheel.slip) = (loads[i], over);
            let spin = if locked { 0.0 } else { v_along / self.def.wheel_radius };
            wheel.roll = (wheel.roll + spin * dt).rem_euclid(TAU);
        }

        let drag = (self.def.air_drag * velocity.length() * dt).min(0.5 * mass);
        ctx.bodies.apply_impulse(ctx.body, -velocity * drag, center);

        // Arcade: past `max_slip` something pulls the tail back in line.
        let sideways = velocity.dot(right);
        let slip = sideways.abs().atan2(speed.abs());
        if on_ground >= 2.0 && velocity.length() > 2.5 && slip > self.def.max_slip {
            let pull = -right * (sideways * mass * (slip - self.def.max_slip) * 3.5 * dt);
            ctx.bodies.apply_impulse(ctx.body, pull, center - forward * 0.45);
        }

        if tipped && velocity.length() < 3.0 {
            self.now.tipped += dt;
        } else if up.y > 0.7 {
            self.now.tipped = 0.0;
        }
        if ctx.occupied && self.def.auto_right_delay > 0.0 && self.now.tipped > 0.0 {
            // Bodies must not put it to sleep while it waits.
            ctx.bodies.set_awake(ctx.body);
            if self.now.tipped >= self.def.auto_right_delay {
                let axis = up.cross(Vec3::Y).try_normalize().unwrap_or(forward);
                ctx.bodies.set_velocity(ctx.body, body.velocity(), axis * RIGHTING_SPIN);
            }
        }

        self.update_engine(speed, throttle.abs(), ctx.occupied);
        self.gauges(speed, throttle.abs())
    }

    fn save(&self) -> WheeledSave {
        self.now
    }

    fn restore(&mut self, s: &WheeledSave) -> Result<(), AngineError> {
        let (rest, steer) = (0.0..=self.def.suspension_rest, self.def.max_steer * 1.001);
        let wheel = |w: &WheelState| {
            rest.contains(&w.extension)
                && (0.0..=TAU).contains(&w.roll)
                && w.steer.abs() <= steer
                && (0.0..=1.0).contains(&w.slip)
                && (0.0..=f32::MAX).contains(&w.load)
        };
        // Nothing turns the rear wheels, so nothing would turn them back either.
        let straight = [s.wheels, s.last_wheels].iter().all(|w| w[2..].iter().all(|w| w.steer == 0.0));
        let ok = s.wheels.iter().chain(&s.last_wheels).all(wheel)
            && straight
            && s.steer.abs() <= steer
            && (0.0..=self.def.redline_rpm).contains(&s.rpm)
            && (-1..=self.def.gears.len() as i8).contains(&s.gear)
            && (0.0..=f32::MAX).contains(&s.tipped);
        if !ok {
            return Err(bad_save("Wheeled", "wheels, steer, rpm, gear, tipped"));
        }
        self.now = *s;
        Ok(())
    }
}
