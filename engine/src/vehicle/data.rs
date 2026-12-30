//! RON files of vehicles, water and road. All problems of all files are reported in one run.

use std::path::Path;

use glam::{Vec2, Vec3};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

use super::boat::MAX_PONTOONS;
use super::road::MAX_ACTIVE_TILES;
use super::water::MAX_WAVES;
use super::wheeled::WHEEL_COUNT;
use crate::core::error::{
    EngineError, ErrorInfo, Errors, VEHICLE_FILE, VEHICLE_LIMIT, VEHICLE_PARSE, VEHICLE_UNKNOWN_NAME, VEHICLE_VALUE,
};
use crate::core::names::Names;
use crate::physics::{BodyDesc, Pose, Shape};

const MAX_EXITS: usize = 6;
const MAX_GEARS: usize = 8;
const MAX_TILES: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields, bound = "T: Default + Deserialize<'de>")]
pub struct Sounds<T> {
    /// Loop. Play it with `Gauges::engine_pitch` and `engine_volume`.
    pub engine: Option<T>,
    /// Loop. Play it as loud as `Gauges::slip`.
    pub skid: Option<T>,
    pub enter: Option<T>,
    pub exit: Option<T>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields, bound = "T: Default + Deserialize<'de>")]
pub struct Parts<T> {
    pub seat: Option<T>,
    pub steering_wheel: Option<T>,
    pub speed_needle: Option<T>,
    pub rpm_needle: Option<T>,
}

/// Places are relative to the vehicle, metres.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SeatDef {
    pub offset: Vec3,
    /// Eyes of the driver.
    pub eye: Vec3,
    /// Farthest distance from the seat to the feet for entering.
    pub enter_radius: f32,
    /// Where the feet go on leaving, best first.
    pub exits: Vec<Vec3>,
}

impl Default for SeatDef {
    fn default() -> Self {
        Self {
            offset: Vec3::new(-0.35, 0.30, -0.10),
            eye: Vec3::new(-0.35, 0.85, -0.10),
            enter_radius: 2.8,
            exits: vec![
                Vec3::new(-1.45, 0.05, -0.10),
                Vec3::new(1.45, 0.05, -0.10),
                Vec3::new(0.0, 0.05, 2.85),
                Vec3::new(0.0, 1.35, 0.0),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CameraDef {
    /// Vertical, radians. `fov_y_deg` in files.
    #[serde(rename = "fov_y_deg", deserialize_with = "degrees")]
    pub fov_y: f32,
    /// Length of the chase camera's boom, metres.
    pub chase_distance: f32,
    /// Gives the slope of the boom: metres up on `chase_distance` metres back.
    pub chase_height: f32,
    /// The chase camera looks at this point of the vehicle.
    pub chase_pivot: Vec3,
    /// Distance the chase camera keeps from walls.
    pub probe_radius: f32,
    /// How fast the chase camera swings behind the vehicle, share per second.
    pub chase_follow_rate: f32,
}

impl Default for CameraDef {
    fn default() -> Self {
        Self {
            fov_y: 65.0_f32.to_radians(),
            chase_distance: 5.5,
            chase_height: 1.9,
            chase_pivot: Vec3::new(0.0, 0.8, 0.0),
            probe_radius: 0.22,
            chase_follow_rate: 6.0,
        }
    }
}

/// Fits `game/assets/car.glb` by default.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WheeledDef {
    /// Upper ends of the springs: front left, front right, rear left, rear right.
    pub wheel_mounts: Vec<Vec3>,
    pub wheel_radius: f32,
    /// Longest way from mount to hub.
    pub suspension_rest: f32,
    /// N/m per wheel.
    pub spring_stiffness: f32,
    /// N per m/s per wheel.
    pub spring_damping: f32,
    /// N per metre of height difference between left and right wheel.
    pub anti_roll: f32,
    /// N at the wheels, at low speed. Fades to 0 at `max_speed`.
    pub engine_force: f32,
    pub reverse_force: f32,
    /// m/s.
    pub max_speed: f32,
    pub max_reverse_speed: f32,
    /// N.
    pub brake_force: f32,
    pub handbrake_force: f32,
    /// Front wheels, radians. `max_steer_deg` in files.
    #[serde(rename = "max_steer_deg", deserialize_with = "degrees")]
    pub max_steer: f32,
    /// Share of `max_steer` left at `steer_speed_ref` and faster.
    pub high_speed_steer_factor: f32,
    /// m/s.
    pub steer_speed_ref: f32,
    /// Radians per second.
    pub steer_rate: f32,
    /// Newtons of tyre force per newton of load.
    pub grip: f32,
    /// Share of the grip a sliding tyre has.
    pub slide_grip_factor: f32,
    /// Share of the grip the rear tyres have while the handbrake locks them. Lets the tail swing out.
    pub handbrake_grip_factor: f32,
    /// Drift angle from which the car is helped back, radians. `max_slip_deg` in files.
    #[serde(rename = "max_slip_deg", deserialize_with = "degrees")]
    pub max_slip: f32,
    /// How far below the mass centre the tyres push. More makes it lean more.
    pub roll_arm: f32,
    /// N per (m/s)^2.
    pub air_drag: f32,
    /// N per N of load. Without throttle it holds the car on slopes up to this gradient.
    pub rolling_resistance: f32,
    /// Engine brake with the throttle released, N per m/s.
    pub coast_drag: f32,
    /// Ratios of the forward gears, first gear first. The last one is at `redline_rpm` at `max_speed`.
    pub gears: Vec<f32>,
    pub idle_rpm: f32,
    pub redline_rpm: f32,
    /// Turn of the steering wheel per turn of the front wheels.
    pub steering_wheel_ratio: f32,
    /// Seconds on its side or roof before it turns back over, with a driver. 0: never.
    pub auto_right_delay: f32,
}

impl Default for WheeledDef {
    fn default() -> Self {
        Self {
            wheel_mounts: vec![
                Vec3::new(-0.80, -0.08, -1.32),
                Vec3::new(0.80, -0.08, -1.32),
                Vec3::new(-0.80, -0.08, 1.28),
                Vec3::new(0.80, -0.08, 1.28),
            ],
            wheel_radius: 0.33,
            suspension_rest: 0.30,
            spring_stiffness: 28_000.0,
            spring_damping: 3_800.0,
            anti_roll: 7_000.0,
            engine_force: 8_400.0,
            reverse_force: 4_500.0,
            max_speed: 34.0,
            max_reverse_speed: 11.0,
            brake_force: 14_500.0,
            handbrake_force: 10_000.0,
            max_steer: 32.0_f32.to_radians(),
            high_speed_steer_factor: 0.28,
            steer_speed_ref: 28.0,
            steer_rate: 4.5,
            grip: 1.35,
            slide_grip_factor: 0.78,
            handbrake_grip_factor: 0.42,
            max_slip: 28.0_f32.to_radians(),
            roll_arm: 0.10,
            air_drag: 0.45,
            rolling_resistance: 0.015,
            coast_drag: 90.0,
            gears: vec![3.6, 2.2, 1.5, 1.1, 0.85],
            idle_rpm: 850.0,
            redline_rpm: 6_500.0,
            steering_wheel_ratio: 10.0,
            auto_right_delay: 0.8,
        }
    }
}

/// Fits `game/assets/boat.glb` by default.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BoatDef {
    /// 4 to 8 points at the bottom of the hull that the water lifts.
    pub pontoons: Vec<Vec3>,
    /// Depth at which a point has its full lift, metres.
    pub submerge_depth: f32,
    /// Lift of all points under water, in weights of the boat.
    pub buoyancy_scale: f32,
    /// Against bobbing, N per m/s, all points together.
    pub water_vertical_damping: f32,
    /// N. Fades to 0 at `max_speed`.
    pub thrust: f32,
    pub reverse_thrust: f32,
    /// m/s. Backwards it reaches less than half.
    pub max_speed: f32,
    pub propeller_offset: Vec3,
    /// Radians. `max_rudder_deg` in files.
    #[serde(rename = "max_rudder_deg", deserialize_with = "degrees")]
    pub max_rudder: f32,
    /// Radians per second.
    pub rudder_rate: f32,
    /// Side force of the water on the turned rudder, N per m/s. Steers without power.
    pub rudder_force: f32,
    /// N per m/s ahead.
    pub drag_forward: f32,
    /// N per m/s sideways.
    pub drag_lateral: f32,
    /// N m per rad/s.
    pub angular_damping: f32,
    /// Turns it upright, also after a capsize, N m.
    pub righting_stiffness: f32,
    pub idle_rpm: f32,
    pub redline_rpm: f32,
    /// Turn of the steering wheel per turn of the rudder.
    pub steering_wheel_ratio: f32,
}

impl Default for BoatDef {
    fn default() -> Self {
        Self {
            pontoons: vec![
                Vec3::new(-0.85, -0.22, -1.75),
                Vec3::new(0.85, -0.22, -1.75),
                Vec3::new(-0.95, -0.26, 0.00),
                Vec3::new(0.95, -0.26, 0.00),
                Vec3::new(-0.85, -0.24, 1.80),
                Vec3::new(0.85, -0.24, 1.80),
            ],
            submerge_depth: 0.42,
            buoyancy_scale: 2.5,
            water_vertical_damping: 1_800.0,
            thrust: 4_400.0,
            reverse_thrust: 2_200.0,
            max_speed: 18.0,
            propeller_offset: Vec3::new(0.0, -0.20, 2.00),
            max_rudder: 28.0_f32.to_radians(),
            rudder_rate: 3.5,
            rudder_force: 320.0,
            drag_forward: 160.0,
            drag_lateral: 1_400.0,
            angular_damping: 2_800.0,
            righting_stiffness: 7_500.0,
            idle_rpm: 700.0,
            redline_rpm: 5_200.0,
            steering_wheel_ratio: 6.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub enum DriveDef {
    Wheeled(WheeledDef),
    Boat(BoatDef),
}

#[derive(Clone, Debug, PartialEq)]
pub struct VehicleDef {
    /// File name without `.ron`.
    pub name: String,
    /// Index into `Names::models`.
    pub model: u16,
    pub mass: f32,
    /// Of the collision hull.
    pub half_extents: Vec3,
    pub center_of_mass: Vec3,
    pub seat: SeatDef,
    pub camera: CameraDef,
    pub sounds: Sounds<u16>,
    pub parts: Parts<u16>,
    pub drive: DriveDef,
}

/// A vehicle file as written, with names.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    model: String,
    mass: f32,
    half_extents: Vec3,
    #[serde(default)]
    center_of_mass: Vec3,
    #[serde(default)]
    seat: SeatDef,
    #[serde(default)]
    camera: CameraDef,
    #[serde(default)]
    sounds: Sounds<String>,
    #[serde(default)]
    parts: Parts<String>,
    drive: DriveDef,
}

impl VehicleDef {
    /// The car of `game/assets/car.glb`, without sounds.
    pub fn default_car() -> Self {
        Self {
            name: "car".into(),
            model: 0,
            mass: 1_200.0,
            half_extents: Vec3::new(0.90, 0.42, 2.05),
            center_of_mass: Vec3::new(0.0, -0.18, 0.0),
            seat: SeatDef::default(),
            camera: CameraDef::default(),
            sounds: Sounds::default(),
            parts: Parts::default(),
            drive: DriveDef::Wheeled(WheeledDef::default()),
        }
    }

    /// The boat of `game/assets/boat.glb`, without sounds.
    pub fn default_boat() -> Self {
        Self {
            name: "boat".into(),
            mass: 650.0,
            half_extents: Vec3::new(0.95, 0.35, 2.25),
            center_of_mass: Vec3::new(0.0, -0.22, 0.05),
            seat: SeatDef {
                offset: Vec3::new(0.0, 0.25, 0.35),
                eye: Vec3::new(0.0, 1.05, 0.35),
                enter_radius: 3.0,
                exits: vec![
                    Vec3::new(-1.55, 0.20, 0.20),
                    Vec3::new(1.55, 0.20, 0.20),
                    Vec3::new(0.0, 0.25, 2.85),
                    Vec3::new(0.0, 0.40, 0.35),
                ],
            },
            camera: CameraDef { chase_distance: 6.5, chase_height: 2.3, ..CameraDef::default() },
            drive: DriveDef::Boat(BoatDef::default()),
            ..Self::default_car()
        }
    }

    /// Chassis or hull: a box with slanted ends below, so that kerbs lift it instead of stopping it.
    pub(super) fn body_desc(&self, pose: Pose) -> Result<BodyDesc, EngineError> {
        let h = self.half_extents;
        let mut corners = [Vec3::ZERO; 12];
        for (i, corner) in corners.iter_mut().enumerate() {
            let side = if i % 2 == 0 { -1.0 } else { 1.0 };
            let end = if i / 2 % 2 == 0 { -1.0 } else { 1.0 };
            let shape = [Vec3::new(0.92, -1.0, 0.82), Vec3::new(1.0, -0.5, 1.0), Vec3::new(0.9, 1.0, 0.9)][i / 4];
            *corner = shape * h * Vec3::new(side, 1.0, end);
        }
        let desc = BodyDesc::dynamic(Shape::hull(&corners)?, 1.0, pose)?;
        Ok(desc.weighing(self.mass, self.center_of_mass))
    }

    /// Reads one file. `name` is its name without `.ron`.
    pub fn parse(name: &str, text: &str, names: &Names) -> Result<Self, Errors> {
        let mut c = Check::new(name);
        let Some(file) = c.parse::<File>(text) else { return Err(c.errors.into()) };
        let (s, p) = (&file.sounds, &file.parts);
        let def = Self {
            name: name.into(),
            model: c.name("model", Some(&file.model), names.models).unwrap_or(0),
            mass: file.mass,
            half_extents: file.half_extents,
            center_of_mass: file.center_of_mass,
            seat: file.seat,
            camera: file.camera,
            sounds: Sounds {
                engine: c.name("sounds.engine", s.engine.as_ref(), names.sounds),
                skid: c.name("sounds.skid", s.skid.as_ref(), names.sounds),
                enter: c.name("sounds.enter", s.enter.as_ref(), names.sounds),
                exit: c.name("sounds.exit", s.exit.as_ref(), names.sounds),
            },
            parts: Parts {
                seat: c.name("parts.seat", p.seat.as_ref(), names.parts),
                steering_wheel: c.name("parts.steering_wheel", p.steering_wheel.as_ref(), names.parts),
                speed_needle: c.name("parts.speed_needle", p.speed_needle.as_ref(), names.parts),
                rpm_needle: c.name("parts.rpm_needle", p.rpm_needle.as_ref(), names.parts),
            },
            drive: file.drive,
        };
        c.errors.extend(def.check().err().into_iter().flatten());
        c.done(def)
    }

    /// Every value that is out of range.
    pub fn check(&self) -> Result<(), Errors> {
        let mut c = Check::new(&self.name);
        c.range("mass", self.mass, 10.0, 100_000.0);
        c.size("half_extents", self.half_extents, 0.1, 30.0);
        c.near("center_of_mass", self.center_of_mass);
        c.near("seat.offset", self.seat.offset);
        c.near("seat.eye", self.seat.eye);
        c.range("seat.enter_radius", self.seat.enter_radius, 0.5, 20.0);
        c.count("seat.exits", self.seat.exits.len(), 1, MAX_EXITS);
        for &exit in &self.seat.exits {
            c.near("seat.exits", exit);
        }
        let camera = &self.camera;
        c.degrees("camera.fov_y_deg", camera.fov_y, 25.0, 120.0);
        c.range("camera.chase_distance", camera.chase_distance, 1.0, 50.0);
        c.range("camera.chase_height", camera.chase_height, -5.0, 25.0);
        c.near("camera.chase_pivot", camera.chase_pivot);
        c.range("camera.probe_radius", camera.probe_radius, 0.05, 1.5);
        c.range("camera.chase_follow_rate", camera.chase_follow_rate, 0.5, 60.0);
        match &self.drive {
            DriveDef::Wheeled(drive) => drive.check(self.mass, &mut c),
            DriveDef::Boat(drive) => drive.check(&mut c),
        }
        c.done(())
    }
}

impl WheeledDef {
    fn check(&self, mass: f32, c: &mut Check) {
        c.count("drive.wheel_mounts", self.wheel_mounts.len(), WHEEL_COUNT, WHEEL_COUNT);
        for &mount in &self.wheel_mounts {
            c.near("drive.wheel_mounts", mount);
        }
        if let [fl, fr, rl, rr] = self.wheel_mounts[..]
            && !(fl.x < fr.x && rl.x < rr.x && fl.z < rl.z && fr.z < rr.z)
        {
            let order = "front left, front right, rear left, rear right";
            c.push(VEHICLE_VALUE, "drive.wheel_mounts", "wrong order", order);
        }
        c.range("drive.wheel_radius", self.wheel_radius, 0.08, 2.5);
        c.range("drive.suspension_rest", self.suspension_rest, 0.05, 2.0);
        if mass > 0.0 && self.suspension_rest > 0.0 {
            // Softer lies on its belly, stiffer shakes at 60 steps per second.
            let least = mass * 9.81 / 4.0 / self.suspension_rest * 1.1;
            c.range("drive.spring_stiffness", self.spring_stiffness, least, (mass * 600.0).max(least));
        }
        c.range("drive.max_speed", self.max_speed, 1.0, 100.0);
        c.range("drive.max_reverse_speed", self.max_reverse_speed, 1.0, 60.0);
        for (field, force) in [
            ("drive.engine_force", self.engine_force),
            ("drive.reverse_force", self.reverse_force),
            ("drive.brake_force", self.brake_force),
            ("drive.handbrake_force", self.handbrake_force),
            ("drive.spring_damping", self.spring_damping),
        ] {
            c.range(field, force, 50.0, 1_000_000.0);
        }
        c.range("drive.anti_roll", self.anti_roll, 0.0, 200_000.0);
        c.degrees("drive.max_steer_deg", self.max_steer, 5.0, 65.0);
        c.range("drive.high_speed_steer_factor", self.high_speed_steer_factor, 0.05, 1.0);
        c.range("drive.steer_speed_ref", self.steer_speed_ref, 1.0, 150.0);
        c.range("drive.steer_rate", self.steer_rate, 0.5, 30.0);
        c.range("drive.grip", self.grip, 0.2, 5.0);
        c.range("drive.slide_grip_factor", self.slide_grip_factor, 0.2, 1.0);
        c.range("drive.handbrake_grip_factor", self.handbrake_grip_factor, 0.1, 1.0);
        c.degrees("drive.max_slip_deg", self.max_slip, 5.0, 75.0);
        c.range("drive.roll_arm", self.roll_arm, 0.0, 2.0);
        c.range("drive.air_drag", self.air_drag, 0.0, 200.0);
        c.range("drive.rolling_resistance", self.rolling_resistance, 0.0, 0.5);
        c.range("drive.coast_drag", self.coast_drag, 0.0, 5_000.0);
        c.count("drive.gears", self.gears.len(), 1, MAX_GEARS);
        for &gear in &self.gears {
            c.range("drive.gears", gear, 0.1, 20.0);
        }
        if self.gears.windows(2).any(|g| g[0] <= g[1]) {
            c.push(VEHICLE_VALUE, "drive.gears", "wrong order", "each ratio smaller than the one before");
        }
        c.engine(self.idle_rpm, self.redline_rpm, self.steering_wheel_ratio);
        c.range("drive.auto_right_delay", self.auto_right_delay, 0.0, 30.0);
    }
}

impl BoatDef {
    fn check(&self, c: &mut Check) {
        c.count("drive.pontoons", self.pontoons.len(), 4, MAX_PONTOONS);
        for &point in &self.pontoons {
            c.near("drive.pontoons", point);
        }
        c.range("drive.submerge_depth", self.submerge_depth, 0.05, 5.0);
        c.range("drive.buoyancy_scale", self.buoyancy_scale, 1.1, 10.0);
        c.range("drive.water_vertical_damping", self.water_vertical_damping, 10.0, 1_000_000.0);
        c.range("drive.thrust", self.thrust, 50.0, 500_000.0);
        c.range("drive.reverse_thrust", self.reverse_thrust, 50.0, 500_000.0);
        c.range("drive.max_speed", self.max_speed, 1.0, 80.0);
        c.near("drive.propeller_offset", self.propeller_offset);
        c.degrees("drive.max_rudder_deg", self.max_rudder, 5.0, 65.0);
        c.range("drive.rudder_rate", self.rudder_rate, 0.5, 30.0);
        c.range("drive.rudder_force", self.rudder_force, 0.0, 50_000.0);
        c.range("drive.drag_forward", self.drag_forward, 1.0, 50_000.0);
        c.range("drive.drag_lateral", self.drag_lateral, 1.0, 100_000.0);
        c.range("drive.angular_damping", self.angular_damping, 0.0, 200_000.0);
        c.range("drive.righting_stiffness", self.righting_stiffness, 0.0, 200_000.0);
        c.engine(self.idle_rpm, self.redline_rpm, self.steering_wheel_ratio);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaveDef {
    /// Half the height from trough to crest, metres.
    pub amplitude: f32,
    pub wavelength: f32,
    /// m/s.
    pub speed: f32,
    /// Where it travels, (x, z). Any length but 0.
    pub direction: Vec2,
    /// Radians.
    #[serde(default)]
    pub phase: f32,
}

/// `water.ron`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaterDef {
    /// Y of the calm surface.
    #[serde(default)]
    pub base_height: f32,
    pub waves: Vec<WaveDef>,
}

impl WaterDef {
    pub fn parse(text: &str) -> Result<Self, Errors> {
        let mut c = Check::new("water");
        let Some(def) = c.parse::<Self>(text) else { return Err(c.errors.into()) };
        c.range("base_height", def.base_height, -10_000.0, 10_000.0);
        c.count("waves", def.waves.len(), 0, MAX_WAVES);
        for (i, w) in def.waves.iter().enumerate() {
            c.range(&format!("waves[{i}].amplitude"), w.amplitude, 0.0, 20.0);
            c.range(&format!("waves[{i}].wavelength"), w.wavelength, 0.5, 1_000.0);
            c.range(&format!("waves[{i}].speed"), w.speed, 0.0, 100.0);
            c.range(&format!("waves[{i}].phase"), w.phase, -1_000.0, 1_000.0);
            if w.direction.try_normalize().is_none() {
                c.push(VEHICLE_VALUE, &format!("waves[{i}].direction"), w.direction.to_string(), "not (0, 0)");
            }
        }
        c.done(def)
    }
}

/// A straight piece of road. The slab, the kerbs and the barriers on their outer edges are solid.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadTileDef {
    /// Also the zone of `road.glb` to draw.
    pub name: String,
    /// Along the road, metres.
    pub length: f32,
    /// Between the kerbs.
    pub width: f32,
    /// 0: no kerb, the ground goes on level.
    #[serde(default)]
    pub curb_height: f32,
    #[serde(default)]
    pub curb_width: f32,
    /// 0: no barrier.
    #[serde(default)]
    pub wall_height: f32,
    /// How often it comes up, relative to the others. 0: only through `Road::queue_story_tile`.
    pub weight: u32,
}

/// `road.ron`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoadDef {
    pub active_tiles: usize,
    /// Tiles kept behind the vehicle. The road ends there, so it is also how far one can drive back.
    pub behind_tiles: usize,
    pub tiles: Vec<RoadTileDef>,
}

impl RoadDef {
    pub fn parse(text: &str) -> Result<Self, Errors> {
        let mut c = Check::new("road");
        let Some(def) = c.parse::<Self>(text) else { return Err(c.errors.into()) };
        def.check()?;
        Ok(def)
    }

    /// Every value that is out of range.
    pub fn check(&self) -> Result<(), Errors> {
        let mut c = Check::new("road");
        c.count("active_tiles", self.active_tiles, 2, MAX_ACTIVE_TILES);
        c.count("behind_tiles", self.behind_tiles, 0, self.active_tiles.clamp(2, MAX_ACTIVE_TILES) - 2);
        c.count("tiles", self.tiles.len(), 1, MAX_TILES);
        for (i, t) in self.tiles.iter().enumerate() {
            if t.name.is_empty() || self.tiles[..i].iter().any(|other| other.name == t.name) {
                c.push(VEHICLE_VALUE, &format!("tiles[{i}].name"), &*t.name, "a name no other tile has");
            }
            c.range(&format!("tiles[{i}].length"), t.length, 2.0, 500.0);
            c.range(&format!("tiles[{i}].width"), t.width, 2.0, 100.0);
            c.range(&format!("tiles[{i}].curb_height"), t.curb_height, 0.0, 2.0);
            c.range(&format!("tiles[{i}].wall_height"), t.wall_height, 0.0, 20.0);
            let least = if t.curb_height > 0.0 || t.wall_height > 0.0 { 0.2 } else { 0.0 };
            c.range(&format!("tiles[{i}].curb_width"), t.curb_width, least, 20.0);
        }
        if self.tiles.iter().all(|t| t.weight == 0) {
            c.push(VEHICLE_VALUE, "tiles.weight", "all 0", "one tile with at least 1");
        }
        c.done(())
    }
}

/// A folder `vehicles/`: `water.ron`, `road.ron` and one file per vehicle.
#[derive(Clone, Debug, Default)]
pub struct VehicleSet {
    pub vehicles: Vec<VehicleDef>,
    pub water: Option<WaterDef>,
    pub road: Option<RoadDef>,
}

impl VehicleSet {
    pub fn load_dir(dir: impl AsRef<Path>, names: &Names) -> Result<Self, Errors> {
        let dir = dir.as_ref();
        let fail = |path: &Path, e: std::io::Error| {
            EngineError::new(VEHICLE_FILE, path.display().to_string(), e.to_string(), "readable file")
        };
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(|e| fail(dir, e))? {
            let path = entry.map_err(|e| fail(dir, e))?.path();
            if path.extension().is_some_and(|x| x == "ron") {
                let text = std::fs::read_to_string(&path).map_err(|e| fail(&path, e))?;
                files.push((path.file_stem().unwrap_or_default().to_string_lossy().into_owned(), text));
            }
        }
        files.sort();
        let files: Vec<(&str, &str)> = files.iter().map(|(name, text)| (&**name, &**text)).collect();
        Self::parse_files(&files, names)
    }

    /// `files` holds names without `.ron` and contents.
    pub fn parse_files(files: &[(&str, &str)], names: &Names) -> Result<Self, Errors> {
        let (mut set, mut errors) = (Self::default(), Vec::new());
        for &(name, text) in files {
            let result = match name {
                "water" => WaterDef::parse(text).map(|def| set.water = Some(def)),
                "road" => RoadDef::parse(text).map(|def| set.road = Some(def)),
                _ => VehicleDef::parse(name, text, names).map(|def| set.vehicles.push(def)),
            };
            errors.extend(result.err().into_iter().flatten());
        }
        if errors.is_empty() { Ok(set) } else { Err(errors.into()) }
    }

    /// For `set[id]`. Valid for this set only.
    pub fn id(&self, name: &str) -> Option<u16> {
        self.vehicles.iter().position(|v| v.name == name).map(|i| i as u16)
    }

    pub fn get(&self, name: &str) -> Option<&VehicleDef> {
        self.id(name).map(|id| &self[id])
    }
}

impl std::ops::Index<u16> for VehicleSet {
    type Output = VehicleDef;
    fn index(&self, id: u16) -> &VehicleDef {
        &self.vehicles[usize::from(id)]
    }
}

// --------------------------------------------------------------- checking

fn degrees<'de, D: Deserializer<'de>>(from: D) -> Result<f32, D::Error> {
    f32::deserialize(from).map(f32::to_radians)
}

/// Levenshtein edit distance over characters, for closest-name typo hints.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for x in a.chars() {
        let mut prev = row[0];
        row[0] += 1;
        for (i, y) in b.chars().enumerate() {
            let cost = (prev + usize::from(x != y)).min(row[i] + 1).min(row[i + 1] + 1);
            prev = row[i + 1];
            row[i + 1] = cost;
        }
    }
    row.last().copied().unwrap_or(0)
}

pub(super) fn closest<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> String {
    known
        .min_by_key(|k| distance(name, k))
        .map_or_else(|| "a registered name".into(), |k| format!("did you mean `{k}`?"))
}

struct Check {
    file: String,
    errors: Vec<EngineError>,
}

impl Check {
    fn new(name: &str) -> Self {
        Self { file: format!("{name}.ron"), errors: Vec::new() }
    }

    fn done<T>(self, def: T) -> Result<T, Errors> {
        if self.errors.is_empty() { Ok(def) } else { Err(self.errors.into()) }
    }

    fn push(&mut self, info: &'static ErrorInfo, field: &str, measured: impl Into<String>, limit: impl Into<String>) {
        self.errors.push(EngineError::new(info, format!("{} {field}", self.file), measured, limit));
    }

    fn parse<T: DeserializeOwned>(&mut self, text: &str) -> Option<T> {
        // Lets files write `Wheeled(max_speed: 34)` instead of `Wheeled((max_speed: 34))`.
        let ron = crate::core::data_ron().with_default_extension(ron::extensions::Extensions::UNWRAP_VARIANT_NEWTYPES);
        let result = ron.from_str(text);
        result.map_err(|e| self.push(VEHICLE_PARSE, "", e.to_string(), "docs/ai/vehicles.md")).ok()
    }

    fn range(&mut self, field: &str, v: f32, min: f32, max: f32) {
        if !(min..=max).contains(&v) {
            self.push(VEHICLE_VALUE, field, v.to_string(), format!("{min}..={max}"));
        }
    }

    /// `radians` was written in degrees.
    fn degrees(&mut self, field: &str, radians: f32, min: f32, max: f32) {
        // Tolerates the rounding of the conversion.
        if !(min - 0.001..=max + 0.001).contains(&radians.to_degrees()) {
            self.push(VEHICLE_VALUE, field, format!("{:.3}", radians.to_degrees()), format!("{min}..={max}"));
        }
    }

    fn size(&mut self, field: &str, v: Vec3, min: f32, max: f32) {
        if !v.to_array().iter().all(|x| (min..=max).contains(x)) {
            self.push(VEHICLE_VALUE, field, v.to_string(), format!("each {min}..={max}"));
        }
    }

    /// A place on the vehicle.
    fn near(&mut self, field: &str, v: Vec3) {
        self.size(field, v, -30.0, 30.0);
    }

    fn count(&mut self, field: &str, n: usize, min: usize, max: usize) {
        if !(min..=max).contains(&n) {
            self.push(VEHICLE_LIMIT, field, n.to_string(), format!("{min}..={max}"));
        }
    }

    fn engine(&mut self, idle: f32, redline: f32, wheel_ratio: f32) {
        self.range("drive.idle_rpm", idle, 100.0, 5_000.0);
        self.range("drive.redline_rpm", redline, idle + 200.0, 25_000.0);
        self.range("drive.steering_wheel_ratio", wheel_ratio, 0.5, 30.0);
    }

    fn name(&mut self, field: &str, name: Option<&String>, known: &[&str]) -> Option<u16> {
        let name = name?;
        let found = known.iter().position(|k| k == name);
        if found.is_none() {
            self.push(VEHICLE_UNKNOWN_NAME, field, name, closest(name, known.iter().copied()));
        }
        found.map(|i| i as u16)
    }
}
