//! Cars, boats, a water surface, an endless road and the origin shift for long drives.
//! See `docs/ai/vehicles.md`.
//!
//! `Vehicle` is what all of them share: seat, entering and leaving, cameras, gauges. How it moves is a
//! `VehicleModel`: `Wheeled` and `Boat` are ready, a game can write its own. Units: metres, seconds,
//! radians, newtons. Y up, forward -Z. Nothing here allocates after loading, except saving.

mod boat;
mod data;
mod road;
mod shell;
#[cfg(test)]
mod tests;
mod water;
mod wheeled;

pub use boat::{Boat, BoatSave, MAX_PONTOONS};
pub use data::{
    BoatDef, CameraDef, DriveDef, Names, Parts, RoadDef, RoadTileDef, SeatDef, Sounds, VehicleDef, VehicleSet,
    WaterDef, WaveDef, WheeledDef,
};
pub use road::{ActiveTile, MAX_ACTIVE_TILES, MAX_STORY_QUEUE, OriginSave, OriginShifter, Road, RoadSave};
pub use shell::{CameraMode, CameraView, Vehicle, VehicleSave};
pub use water::{MAX_WAVES, Water, WaterSample, WaterSave};
pub use wheeled::{WHEEL_COUNT, WheelState, Wheeled, WheeledSave};

use glam::Vec3;
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::core::error::{EngineError, VEHICLE_SAVE};
use crate::core::pool::Handle;
use crate::physics::{Bodies, Body, Motion, Scene, Shape, StaticWorld};

/// What the driver does. The same for every model; values out of range are clamped, NaN counts as 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VehicleInput {
    /// `-1..=1`: 1 is full power ahead, -1 backwards. Against the motion a car brakes first.
    pub throttle: f32,
    /// `-1..=1`: 1 is full left.
    pub steer: f32,
    /// `0..=1`.
    pub brake: f32,
    pub handbrake: bool,
}

impl VehicleInput {
    fn clean(self) -> Self {
        let within = |v: f32, min: f32| if v.is_finite() { v.clamp(min, 1.0) } else { 0.0 };
        Self {
            throttle: within(self.throttle, -1.0),
            steer: within(self.steer, -1.0),
            brake: within(self.brake, 0.0),
            handbrake: self.handbrake,
        }
    }
}

/// Values for needles, steering wheel and sound, after each step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Gauges {
    /// Along the vehicle's forward axis, negative backwards. Metres per second.
    pub speed_mps: f32,
    pub rpm: f32,
    /// `rpm / redline_rpm`, `0..=1`.
    pub rpm_norm: f32,
    /// -1 reverse, 0 engine off, from 1 the forward gears.
    pub gear: i8,
    /// Of the front wheels or the rudder, radians, positive left.
    pub steer_angle: f32,
    /// Of the steering wheel in the cockpit, radians.
    pub steering_wheel_angle: f32,
    /// Share of the engine's force in use, `0..=1`.
    pub throttle: f32,
    /// `0..=1`: tyres sliding, or spray at the hull.
    pub slip: f32,
    /// Playback speed for the engine loop, 0 when the engine is off.
    pub engine_pitch: f32,
    /// `0..=1`.
    pub engine_volume: f32,
}

impl Gauges {
    pub fn speed_kmh(&self) -> f32 {
        self.speed_mps.abs() * 3.6
    }

    fn engine(&mut self, rpm: f32, redline: f32) {
        (self.rpm, self.rpm_norm) = (rpm, (rpm / redline).clamp(0.0, 1.0));
        if rpm > 1.0 {
            self.engine_pitch = 0.65 + 1.1 * self.rpm_norm;
            self.engine_volume = (0.25 + 0.55 * self.throttle + 0.2 * self.rpm_norm).min(1.0);
        }
    }

    fn lerp(self, to: Self, alpha: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * alpha.clamp(0.0, 1.0);
        Self {
            speed_mps: mix(self.speed_mps, to.speed_mps),
            rpm: mix(self.rpm, to.rpm),
            rpm_norm: mix(self.rpm_norm, to.rpm_norm),
            gear: to.gear,
            steer_angle: mix(self.steer_angle, to.steer_angle),
            steering_wheel_angle: mix(self.steering_wheel_angle, to.steering_wheel_angle),
            throttle: mix(self.throttle, to.throttle),
            slip: mix(self.slip, to.slip),
            engine_pitch: mix(self.engine_pitch, to.engine_pitch),
            engine_volume: mix(self.engine_volume, to.engine_volume),
        }
    }

    /// Every value in the range its field promises, also from a game's own model. NaN counts as 0.
    fn clean(self) -> Self {
        let within = |v: f32, min: f32, max: f32| if v.is_finite() { v.clamp(min, max) } else { 0.0 };
        let any = |v: f32| within(v, f32::MIN, f32::MAX);
        Self {
            speed_mps: any(self.speed_mps),
            rpm: within(self.rpm, 0.0, f32::MAX),
            rpm_norm: within(self.rpm_norm, 0.0, 1.0),
            gear: self.gear.max(-1),
            steer_angle: any(self.steer_angle),
            steering_wheel_angle: any(self.steering_wheel_angle),
            throttle: within(self.throttle, 0.0, 1.0),
            slip: within(self.slip, 0.0, 1.0),
            engine_pitch: within(self.engine_pitch, 0.0, f32::MAX),
            engine_volume: within(self.engine_volume, 0.0, 1.0),
        }
    }
}

/// What a model gets in each step.
pub struct ModelStep<'a> {
    pub world: &'a StaticWorld,
    /// The game's one water surface, if this place has any.
    pub water: Option<&'a Water>,
    pub bodies: &'a mut Bodies,
    /// The hull or chassis.
    pub body: Handle<Body>,
    /// Clamped. An empty vehicle gets no throttle and the handbrake.
    pub input: VehicleInput,
    pub occupied: bool,
}

impl ModelStep<'_> {
    /// For rays and sweeps against level and bodies.
    pub fn scene(&self) -> Scene<'_> {
        Scene { world: self.world, moving: self.bodies.colliders() }
    }

    /// Turns the body by an angular impulse in newton metre seconds, without pushing it.
    pub fn twist(&mut self, impulse: Vec3) {
        let Some(axis) = impulse.try_normalize() else { return };
        let Some(center) = self.bodies.get(self.body).map(Body::center) else { return };
        let arm = axis.any_orthonormal_vector();
        let push = impulse.cross(arm) * 0.5;
        self.bodies.apply_impulse(self.body, push, center + arm);
        self.bodies.apply_impulse(self.body, -push, center - arm);
    }
}

/// How a vehicle moves. Implement it in the game for a plane or a sledge; `Vehicle::new` adds the seat,
/// the cameras and the save.
pub trait VehicleModel {
    type Save: Clone + Serialize + DeserializeOwned;

    /// One 60 Hz step, before `Bodies::step`: gives impulses to the body and returns the gauges. An
    /// impulse that holds the vehicle against gravity must use `Bodies::mean_velocity`. No allocation.
    fn step(&mut self, ctx: ModelStep<'_>) -> Gauges;

    fn save(&self) -> Self::Save;

    /// Must leave the model as it was when it refuses.
    fn restore(&mut self, saved: &Self::Save) -> Result<(), EngineError>;
}

/// Highest count and distance a save may hold: far from overflow, and exact in `f64`.
const SAVE_MAX: u64 = 1 << 52;

/// Whether `body` is there and has exactly these shapes. A handle from another save can point to anything.
fn is_made_of(bodies: &Bodies, body: Handle<Body>, motion: Motion, shapes: &[Shape]) -> bool {
    bodies.get(body).is_some_and(|b| b.motion() == motion) && bodies.parts(body).map(|c| c.shape()).eq(shapes)
}

fn bad_save(what: &str, field: &str) -> EngineError {
    EngineError::new(VEHICLE_SAVE, what, field, "values this vehicle data can have, from the same save")
}
