//! What every vehicle shares: the seat, entering and leaving, both cameras, gauges and the save.

use std::f32::consts::{PI, TAU};

use glam::{Mat3, Quat, Vec3};
use serde::{Deserialize, Serialize};

use super::data::{CameraDef, DriveDef, Parts, SeatDef, Sounds, VehicleDef};
use super::water::Water;
use super::{Boat, Gauges, ModelStep, VehicleInput, VehicleModel, Wheeled, bad_save, is_made_of};
use crate::core::error::{EngineError, VEHICLE_LIMIT, VEHICLE_VALUE};
use crate::core::pool::Handle;
use crate::core::step::FixedStep;
use crate::physics::{
    Bodies, Body, Character, Filter, Hit, Layers, Motion, ObjectId, Overlap, Pose, Scene, Shape, StaticWorld,
};

/// Needles of `car.glb` and `boat.glb` turn this far from zero to full scale.
const NEEDLE_SWEEP: f32 = 240.0 / 360.0 * TAU;
/// The driver's eyes in the capsule, as a share of its height. Puts the capsule inside the cabin.
const EYES: f32 = 0.9;
/// Feet may be this far above the ground when leaving, metres.
const STEP_OUT: f32 = 0.9;
/// An exit may touch something this deep: the capsule stands on slopes with its round end.
const EXIT_TOUCH: f32 = 0.03;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraMode {
    #[default]
    Cockpit,
    Chase,
}

/// Looks along `rotation * -Z`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraView {
    pub position: Vec3,
    pub rotation: Quat,
    /// Vertical, radians.
    pub fov_y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Shell {
    body: Handle<Body>,
    occupied: bool,
    /// Capsule of the character in the seat.
    driver: Option<Handle<Body>>,
    /// Rotation of the vehicle when it last carried the driver, to let it out after the body is gone.
    #[serde(default)]
    carried: Quat,
    camera_mode: CameraMode,
    look_yaw: f32,
    look_pitch: f32,
    /// Heading and length of the chase camera's boom, a step ago and now.
    boom: [(f32, f32); 2],
    gauges: [Gauges; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VehicleSave<S> {
    shell: Shell,
    model: S,
}

/// A vehicle with movement model `M`. Its body lives in `Bodies`.
#[derive(Clone, Debug)]
pub struct Vehicle<M: VehicleModel> {
    seat: SeatDef,
    camera: CameraDef,
    probe: Shape,
    sounds: Sounds<u16>,
    parts: Parts<u16>,
    /// Shapes and mass of the body, to recognise it in a save.
    hull: Vec<Shape>,
    mass: f32,
    now: Shell,
    pub model: M,
}

impl Vehicle<Wheeled> {
    pub fn spawn_car(def: &VehicleDef, pose: Pose, bodies: &mut Bodies) -> Result<Self, EngineError> {
        match &def.drive {
            DriveDef::Wheeled(drive) => Self::spawn(def, pose, bodies, Wheeled::new(drive.clone())),
            DriveDef::Boat(_) => Err(EngineError::new(VEHICLE_VALUE, &*def.name, "drive: Boat", "drive: Wheeled")),
        }
    }
}

impl Vehicle<Boat> {
    pub fn spawn_boat(def: &VehicleDef, pose: Pose, bodies: &mut Bodies) -> Result<Self, EngineError> {
        match &def.drive {
            DriveDef::Boat(drive) => Self::spawn(def, pose, bodies, Boat::new(drive.clone())),
            DriveDef::Wheeled(_) => Err(EngineError::new(VEHICLE_VALUE, &*def.name, "drive: Wheeled", "drive: Boat")),
        }
    }
}

impl<M: VehicleModel> Vehicle<M> {
    fn spawn(def: &VehicleDef, pose: Pose, bodies: &mut Bodies, model: M) -> Result<Self, EngineError> {
        if let Some(error) = def.check().into_iter().next() {
            return Err(error);
        }
        let body = bodies
            .spawn(&def.body_desc(pose)?)
            .ok_or_else(|| EngineError::new(VEHICLE_LIMIT, &*def.name, "no free body", "BodiesConfig::bodies"))?;
        Ok(Self { sounds: def.sounds, parts: def.parts, ..Self::new(body, &def.seat, def.camera, bodies, model)? })
    }

    /// Puts seat, cameras and gauges around a body and a model of the game's own.
    pub fn new(
        body: Handle<Body>,
        seat: &SeatDef,
        camera: CameraDef,
        bodies: &Bodies,
        model: M,
    ) -> Result<Self, EngineError> {
        let heading = bodies.get(body).map_or(0.0, |b| heading(b.pose().rotation()));
        let now = Shell {
            body,
            occupied: false,
            driver: None,
            carried: Quat::IDENTITY,
            camera_mode: CameraMode::Cockpit,
            look_yaw: 0.0,
            look_pitch: 0.0,
            boom: [(heading, camera.chase_distance); 2],
            gauges: [Gauges::default(); 2],
        };
        Ok(Self {
            seat: seat.clone(),
            camera,
            probe: Shape::sphere(camera.probe_radius)?,
            sounds: Sounds::default(),
            parts: Parts::default(),
            hull: bodies.parts(body).map(|c| c.shape().clone()).collect(),
            mass: bodies.get(body).map_or(0.0, Body::mass),
            now,
            model,
        })
    }

    pub fn body(&self) -> Handle<Body> {
        self.now.body
    }

    /// Indices into `Names::sounds`.
    pub fn sounds(&self) -> Sounds<u16> {
        self.sounds
    }

    /// Indices into `Names::parts`.
    pub fn parts(&self) -> Parts<u16> {
        self.parts
    }

    /// Where to draw it, with `StepPlan::alpha`.
    pub fn body_pose(&self, bodies: &Bodies, alpha: f32) -> Pose {
        bodies.get(self.now.body).map_or(Pose::at(Vec3::ZERO), |b| b.pose_between(alpha))
    }

    // ------------------------------------------------------------ gauges

    pub fn gauges(&self) -> &Gauges {
        &self.now.gauges[1]
    }

    pub fn gauges_between(&self, alpha: f32) -> Gauges {
        self.now.gauges[0].lerp(self.now.gauges[1], alpha)
    }

    /// Local rotation of the steering wheel node.
    pub fn steering_wheel_rotation(&self, alpha: f32) -> Quat {
        Quat::from_rotation_z(self.gauges_between(alpha).steering_wheel_angle)
    }

    /// Local rotation of the speed needle. `full_scale` is the highest number on the dial, metres per second.
    pub fn speed_needle_rotation(&self, alpha: f32, full_scale: f32) -> Quat {
        let share = self.gauges_between(alpha).speed_mps.abs() / full_scale;
        Quat::from_rotation_z(-share.clamp(0.0, 1.0) * NEEDLE_SWEEP)
    }

    pub fn rpm_needle_rotation(&self, alpha: f32) -> Quat {
        Quat::from_rotation_z(-self.gauges_between(alpha).rpm_norm * NEEDLE_SWEEP)
    }

    // -------------------------------------------------------------- seat

    pub fn is_occupied(&self) -> bool {
        self.now.occupied || self.now.driver.is_some()
    }

    /// Starts or stops the engine without a character, for scenes and tests.
    pub fn set_occupied(&mut self, occupied: bool) {
        self.now.occupied = occupied;
    }

    pub fn seat_position(&self, bodies: &Bodies) -> Vec3 {
        self.body_pose(bodies, 1.0).then(Pose::at(self.seat.offset)).position()
    }

    pub fn can_enter(&self, bodies: &Bodies, feet: Vec3) -> bool {
        let is_free = !self.is_occupied() && bodies.get(self.now.body).is_some();
        is_free && self.seat_position(bodies).distance(feet) <= self.seat.enter_radius
    }

    /// Seats the character if it is near enough. While it sits, `step` carries it along and the game does
    /// not call `Character::step`.
    pub fn try_enter(&mut self, bodies: &mut Bodies, player: &mut Character) -> bool {
        if !self.can_enter(bodies, player.position) {
            return false;
        }
        (self.now.occupied, self.now.driver) = (true, Some(player.body()));
        (self.now.look_yaw, self.now.look_pitch) = (0.0, 0.0);
        bodies.wake(self.now.body);
        self.seat_player(bodies, player);
        true
    }

    fn seat_player(&mut self, bodies: &mut Bodies, player: &mut Character) {
        let Some(car) = bodies.get(self.now.body) else { return };
        self.now.carried = car.pose().rotation();
        let eyes = car.pose().then(Pose::at(self.seat.eye)).position();
        let feet = eyes - Vec3::Y * (EYES * player.height());
        player.velocity = car.velocity_at(eyes);
        bodies.set_ignored(player.body(), Some(Bodies::object(self.now.body)));
        if player.position != feet || bodies.get(player.body()).is_some_and(|b| b.pose().position() != feet) {
            player.position = feet;
            bodies.teleport(player.body(), Pose::at(feet));
        }
    }

    /// Lets the character out at the first of `SeatDef::exits` with room to stand and a free way there,
    /// and returns where its feet are. Exits with ground go first; without any, it drops. `None` when all
    /// are blocked: it stays seated. Only the character in the seat can leave. When the body of the vehicle is
    /// gone, it leaves from where that was, and that place is one more exit.
    pub fn try_exit(&mut self, world: &StaticWorld, bodies: &mut Bodies, player: &mut Character) -> Option<Vec3> {
        if self.now.driver != Some(player.body()) {
            return None;
        }
        let car = bodies.get(self.now.body);
        let (pose, velocity) = car.map_or_else(
            || {
                let eyes = player.position + Vec3::Y * (EYES * player.height());
                (Pose::new(eyes - self.now.carried * self.seat.eye, self.now.carried), player.velocity)
            },
            |car| (car.pose(), car.velocity()),
        );
        // Another body can have the slot of one that is gone.
        let exclude = car.map(|_| Bodies::object(self.now.body));
        let own_place = car.is_none().then_some(Vec3::ZERO);
        let seated = bodies.get(player.body())?.pose();
        // The queries must not find the player.
        bodies.teleport(player.body(), Pose::at(pose.position() + Vec3::Y * 1.0e4));

        // Upright, also when the vehicle is not, so that no exit is underground.
        let turn = Quat::from_rotation_y(heading(pose.rotation()));
        let middle = Vec3::Y * (0.5 * player.height());
        let from_cabin = Filter { layers: Layers::ALL, exclude };
        let scene = Scene { world, moving: bodies.colliders() };
        let find = |needs_ground: bool| {
            self.seat.exits.iter().copied().chain(own_place).find_map(|exit| {
                let feet = pose.position() + turn * exit;
                // From the middle: the seat of an overturned car can be below the ground.
                let way = feet + middle - pose.position();
                if scene.raycast(pose.position(), way, way.length(), from_cabin).is_some() {
                    return None;
                }
                // The vehicle itself counts from here on: one can stand on its roof, not inside.
                let reach = middle.y + STEP_OUT;
                let ground = scene.raycast(feet + middle, Vec3::NEG_Y, reach, Filter::ALL);
                let feet = match ground.filter(|h| h.normal.y > 0.5) {
                    Some(h) => h.point + Vec3::Y * 0.01,
                    None if needs_ground => return None,
                    None => feet,
                };
                let mut touched = [Overlap::NONE];
                let n = scene.overlap(player.shape(), Pose::at(feet + middle), Filter::ALL, &mut touched);
                (n == 0 || touched[0].depth <= EXIT_TOUCH).then_some(feet)
            })
        };
        let Some(feet) = find(true).or_else(|| find(false)) else {
            bodies.teleport(player.body(), seated);
            return None;
        };

        (self.now.occupied, self.now.driver) = (false, None);
        player.position = feet;
        player.velocity = velocity.reject_from_normalized(Vec3::Y).clamp_length_max(8.0);
        bodies.set_ignored(player.body(), None);
        bodies.teleport(player.body(), Pose::at(feet));
        Some(feet)
    }

    // -------------------------------------------------------------- step

    /// One 60 Hz step, before `Bodies::step`. `player` is the character in the seat, if there is one.
    pub fn step(
        &mut self,
        world: &StaticWorld,
        water: Option<&Water>,
        bodies: &mut Bodies,
        input: VehicleInput,
        player: Option<&mut Character>,
    ) -> Gauges {
        if self.now.driver.is_some_and(|d| bodies.get(d).is_none()) {
            // Nobody is left who could leave the seat.
            (self.now.occupied, self.now.driver) = (false, None);
        }
        let (body, occupied) = (self.now.body, self.now.occupied);
        let input = if occupied { input.clean() } else { VehicleInput { handbrake: true, ..Default::default() } };
        let gauges = if bodies.get(body).is_some() {
            self.model.step(ModelStep { world, water, bodies, body, input, occupied }).clean()
        } else {
            Gauges::default()
        };
        self.now.gauges = [self.now.gauges[1], gauges];
        if let Some(player) = player.filter(|p| self.now.driver == Some(p.body())) {
            self.seat_player(bodies, player);
        }

        self.now.boom[0] = self.now.boom[1];
        let pose = self.body_pose(bodies, 1.0);
        let (yaw, length) = self.now.boom[1];
        let follow = (self.camera.chase_follow_rate * FixedStep::dt_seconds()).min(1.0);
        let yaw = wrap(yaw + wrap(heading(pose.rotation()) - yaw) * follow);
        let length = if self.now.camera_mode == CameraMode::Chase {
            // In at once, out again slowly.
            let free = self.boom(Scene { world, moving: bodies.colliders() }, pose, yaw).2;
            free.min(length + (free - length) * follow)
        } else {
            self.camera.chase_distance
        };
        self.now.boom[1] = (yaw, length);
        gauges
    }

    // ------------------------------------------------------------ camera

    pub fn camera_mode(&self) -> CameraMode {
        self.now.camera_mode
    }

    pub fn set_camera_mode(&mut self, mode: CameraMode) {
        self.now.camera_mode = mode;
    }

    /// Turns the driver's head or the chase camera, radians. Positive is left and up.
    pub fn add_look(&mut self, yaw: f32, pitch: f32) {
        if !yaw.is_finite() || !pitch.is_finite() {
            return;
        }
        let yaw = self.now.look_yaw + yaw;
        self.now.look_yaw =
            if self.now.camera_mode == CameraMode::Cockpit { yaw.clamp(-2.15, 2.15) } else { wrap(yaw) };
        self.now.look_pitch = (self.now.look_pitch + pitch).clamp(-1.15, 1.15);
    }

    pub fn reset_look(&mut self) {
        (self.now.look_yaw, self.now.look_pitch) = (0.0, 0.0);
    }

    /// Pivot, direction to the chase camera and how far it can go without entering anything.
    fn boom(&self, scene: Scene<'_>, pose: Pose, yaw: f32) -> (Vec3, Vec3, f32) {
        let pivot = pose.then(Pose::at(self.camera.chase_pivot)).position();
        let orbit = Quat::from_rotation_y(yaw + self.now.look_yaw) * Quat::from_rotation_x(self.now.look_pitch);
        let away = orbit * Vec3::new(0.0, self.camera.chase_height, self.camera.chase_distance).normalize();
        let filter = Filter { layers: Layers::ALL, exclude: Some(Bodies::object(self.now.body)) };
        let driver: Option<ObjectId> = self.now.driver.map(Bodies::object);
        let mut hits = [Hit::NONE; 2];
        let n = scene.sweep_all(&self.probe, Pose::at(pivot), away, self.camera.chase_distance, filter, &mut hits);
        let wall = hits[..n].iter().find(|h| Some(h.object) != driver);
        (pivot, away, wall.map_or(self.camera.chase_distance, |h| (h.distance - 0.02).max(0.0)))
    }

    /// The camera for a picture at `alpha`. The chase camera stays out of walls between steps as well.
    pub fn camera_view(&self, bodies: &Bodies, world: &StaticWorld, alpha: f32) -> CameraView {
        let pose = self.body_pose(bodies, alpha);
        let fov_y = self.camera.fov_y;
        if self.now.camera_mode == CameraMode::Cockpit {
            let look = Quat::from_rotation_y(self.now.look_yaw) * Quat::from_rotation_x(self.now.look_pitch);
            let eye = pose.then(Pose::new(self.seat.eye, look));
            return CameraView { position: eye.position(), rotation: eye.rotation(), fov_y };
        }
        let [(yaw, length), (to_yaw, to_length)] = self.now.boom;
        let yaw = yaw + wrap(to_yaw - yaw) * alpha;
        let (pivot, away, free) = self.boom(Scene { world, moving: bodies.colliders() }, pose, yaw);
        let position = pivot + away * free.min(length + (to_length - length) * alpha);
        let right = Vec3::Y.cross(away).try_normalize().unwrap_or(Vec3::X);
        let rotation = Quat::from_mat3(&Mat3::from_cols(right, away.cross(right), away));
        CameraView { position, rotation, fov_y }
    }

    // -------------------------------------------------------------- save

    /// Everything but the body, which `Bodies::save` holds.
    pub fn save(&self) -> VehicleSave<M::Save> {
        VehicleSave { shell: self.now, model: self.model.save() }
    }

    /// Takes over a save, after `Bodies::restore` of the same moment. Refuses damaged ones and stays as it is.
    pub fn adopt(&mut self, saved: &VehicleSave<M::Save>, bodies: &Bodies) -> Result<(), EngineError> {
        let s = &saved.shell;
        let looks = s.look_yaw.abs() <= PI + 1e-3 && s.look_pitch.abs() <= 1.2;
        let boom = |b: &(f32, f32)| b.0.abs() <= PI + 1e-3 && (0.0..=self.camera.chase_distance).contains(&b.1);
        if !is_made_of(bodies, s.body, Motion::Dynamic, &self.hull)
            || bodies.get(s.body).is_none_or(|b| b.mass() != self.mass)
        {
            return Err(bad_save("Vehicle", "body"));
        }
        if s.driver.is_some_and(|d| bodies.get(d).is_none_or(|b| b.motion() != Motion::Kinematic))
            || !s.carried.is_normalized()
        {
            return Err(bad_save("Vehicle", "driver"));
        }
        if !looks || !s.boom.iter().all(boom) || !s.gauges.iter().all(|g| *g == g.clean()) {
            return Err(bad_save("Vehicle", "look, boom, gauges"));
        }
        self.model.restore(&saved.model)?;
        self.now = *s;
        Ok(())
    }
}

/// Direction of the nose over the ground, 0 towards -Z, positive left.
fn heading(rotation: Quat) -> f32 {
    let nose = rotation * Vec3::NEG_Z;
    (-nose.x).atan2(-nose.z)
}

fn wrap(angle: f32) -> f32 {
    (angle + PI).rem_euclid(TAU) - PI
}
