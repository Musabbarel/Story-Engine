//! The road and the lake: places of their own, each with one vehicle and the player. The yard is not
//! stepped while the player is in one of these; the road could not have its `StaticWorld` anyway,
//! which cannot follow an origin shift.

use std::fmt::Write as _;
use std::sync::Arc;

use angine_engine::core::error::AngineError;
use angine_engine::core::event::EventQueue;
use angine_engine::core::input::StepInput;
use angine_engine::core::pool::WhenFull;
use angine_engine::physics::{
    Bodies, BodiesConfig, BodiesSave, Character, CharacterConfig, CharacterInput, CharacterSave, Collider, Impact,
    Pose, Shape, StaticWorld,
};
use angine_engine::vehicle::{
    Boat, BoatSave, CameraMode, CameraView, Gauges, OriginSave, OriginShifter, Road, RoadSave, Vehicle, VehicleInput,
    VehicleSave, Water, WaterSave, Wheeled, WheeledSave,
};
use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::content::{Content, fail};
use crate::systems::{LOOK, STEP, STICK};
use crate::world::{RUN_SPEED, SOUND_QUEUE, WALK_SPEED};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    #[default]
    Yard,
    Road,
    Lake,
}

impl Place {
    pub const ALL: [Place; 3] = [Place::Yard, Place::Road, Place::Lake];
    /// The input action that goes there.
    pub const ACTIONS: [&str; 3] = ["place_yard", "place_road", "place_lake"];
}

/// Seed of the order of the road tiles: the same road on every run.
const ROAD_SEED: u64 = 7;
/// Metres from the origin at which the road world moves back.
const SHIFT_AT: f32 = 200.0;
/// Metres per second under which the driver may get out.
const EXIT_SPEED: f32 = 3.0;
/// The jetty deck: half width, ends along Z, height of the planks.
const JETTY: (f32, f32, f32, f32) = (1.275, 14.0, 28.0, 0.56);
const CAR_START: Vec3 = Vec3::new(2.0, 0.75, 0.0);
const BOAT_MOORING: Vec3 = Vec3::new(-2.55, 0.05, 18.0);
/// Steps a car door takes to open and shut again.
pub const DOOR_STEPS: u32 = 50;

// One per place, inside the boxed `Away`: a box of its own would buy nothing.
#[allow(clippy::large_enum_variant)]
pub enum Ride {
    Car(Vehicle<Wheeled>),
    Boat(Vehicle<Boat>),
}

/// The same call on either vehicle.
macro_rules! ride {
    ($ride:expr, $v:ident => $body:expr) => {
        match $ride {
            Ride::Car($v) => $body,
            Ride::Boat($v) => $body,
        }
    };
}

pub struct Away {
    content: Arc<Content>,
    pub place: Place,
    pub input: StepInput,
    pub steps: u64,
    pub statics: StaticWorld,
    pub bodies: Bodies,
    impacts: EventQueue<Impact>,
    pub player: Character,
    pub previous_feet: Vec3,
    /// Of the player on foot; in the seat the vehicle keeps the look.
    pub yaw: f32,
    pub pitch: f32,
    walked: f32,
    pub ride: Ride,
    pub road: Option<Road>,
    pub water: Option<Water>,
    pub shifter: Option<OriginShifter>,
    /// Steps since the last getting in or out.
    pub since_door: u32,
    /// (sound, position) not yet played.
    pub sounds: Vec<(usize, Vec3)>,
    pub notice: (&'static str, u32),
}

#[derive(Clone, Serialize, Deserialize)]
enum RideSave {
    Car(VehicleSave<WheeledSave>),
    Boat(VehicleSave<BoatSave>),
}

#[derive(Serialize, Deserialize)]
pub(crate) struct AwaySave {
    pub place: Place,
    steps: u64,
    bodies: BodiesSave,
    player: CharacterSave,
    previous_feet: Vec3,
    yaw: f32,
    pitch: f32,
    walked: f32,
    ride: RideSave,
    road: Option<RoadSave>,
    water: Option<WaterSave>,
    origin: Option<OriginSave>,
    since_door: u32,
}

/// Floor, walls and jetty of `pool.glb`.
fn basin() -> Result<StaticWorld, AngineError> {
    let (half_width, from, to, top) = JETTY;
    let boxes = [
        (Vec3::new(0.0, -3.5, 0.0), Vec3::new(30.0, 0.5, 30.0)),
        (Vec3::new(-29.0, -1.22, 0.0), Vec3::new(1.0, 1.78, 30.0)),
        (Vec3::new(29.0, -1.22, 0.0), Vec3::new(1.0, 1.78, 30.0)),
        (Vec3::new(0.0, -1.22, -29.0), Vec3::new(30.0, 1.78, 1.0)),
        (Vec3::new(0.0, -1.22, 29.0), Vec3::new(30.0, 1.78, 1.0)),
        (Vec3::new(0.0, top - 0.06, (from + to) * 0.5), Vec3::new(half_width, 0.06, (to - from) * 0.5)),
    ];
    let mut solids = Vec::new();
    for (i, (at, half)) in boxes.into_iter().enumerate() {
        solids.push(Collider::new(i as u32, Shape::cuboid(half)?, Pose::at(at)));
    }
    Ok(StaticWorld::build(&[], &solids))
}

impl Away {
    pub(crate) fn new(content: Arc<Content>, place: Place) -> Result<Away, AngineError> {
        let set = &content.vehicles;
        let missing = |what: &str| fail("vehicles", format!("no {what}"), "car.ron, boat.ron, water.ron, road.ron");
        let mut bodies = Bodies::new(BodiesConfig { bodies: 64, contacts: 512, ..BodiesConfig::default() });
        let (mut road, mut water, mut shifter) = (None, None, None);
        let (statics, feet, ride) = if place == Place::Lake {
            water = Some(Water::new(set.water.as_ref().ok_or_else(|| missing("water"))?));
            let def = set.get("boat").ok_or_else(|| missing("boat"))?;
            let boat = Vehicle::spawn_boat(def, Pose::at(BOAT_MOORING), &mut bodies)?;
            (basin()?, Vec3::new(0.0, JETTY.3 + 0.01, 25.0), Ride::Boat(boat))
        } else {
            let def = set.road.as_ref().ok_or_else(|| missing("road"))?;
            road = Some(Road::new(def, ROAD_SEED, Vec3::ZERO, &mut bodies)?);
            shifter = Some(OriginShifter::new(SHIFT_AT)?);
            let def = set.get("car").ok_or_else(|| missing("car"))?;
            let car = Vehicle::spawn_car(def, Pose::at(CAR_START), &mut bodies)?;
            (StaticWorld::build(&[], &[]), Vec3::new(0.0, 0.01, 3.0), Ride::Car(car))
        };
        let config = CharacterConfig { walk_speed: WALK_SPEED, ..CharacterConfig::default() };
        let player = Character::new(config, feet, &mut bodies)?;
        Ok(Away {
            place,
            input: StepInput::default(),
            steps: 0,
            statics,
            bodies,
            impacts: EventQueue::new(64, WhenFull::RecycleOldest),
            previous_feet: feet,
            player,
            yaw: 0.0,
            pitch: 0.0,
            walked: 0.0,
            ride,
            road,
            water,
            shifter,
            since_door: DOOR_STEPS,
            sounds: Vec::with_capacity(SOUND_QUEUE),
            notice: ("", 0),
            content,
        })
    }

    // ------------------------------------------------------------ reading

    pub fn seated(&self) -> bool {
        ride!(&self.ride, v => v.is_occupied())
    }
    pub fn can_enter(&self) -> bool {
        ride!(&self.ride, v => v.can_enter(&self.bodies, self.player.position))
    }
    pub fn gauges(&self, alpha: f32) -> Gauges {
        ride!(&self.ride, v => v.gauges_between(alpha))
    }
    pub fn vehicle_pose(&self, alpha: f32) -> Pose {
        ride!(&self.ride, v => v.body_pose(&self.bodies, alpha))
    }

    /// The camera of this place: the vehicle's while seated, else the player's eyes.
    pub fn camera_view(&self, alpha: f32) -> CameraView {
        if self.seated() {
            return ride!(&self.ride, v => v.camera_view(&self.bodies, &self.statics, alpha));
        }
        let feet = self.previous_feet.lerp(self.player.position, alpha);
        CameraView {
            position: feet + Vec3::Y * self.player.eye_height(alpha),
            rotation: Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(self.pitch),
            fov_y: 1.2,
        }
    }

    // ------------------------------------------------------------ step

    fn action(&self, name: &str) -> Option<angine_engine::core::input::ActionId> {
        self.content.map.action(name)
    }
    fn held(&self, name: &str) -> bool {
        self.action(name).is_some_and(|a| self.input.held(a))
    }
    fn pressed(&self, name: &str) -> bool {
        self.action(name).is_some_and(|a| self.input.pressed(a))
    }
    fn axis(&self, name: &str) -> f32 {
        self.content.map.axis(name).map_or(0.0, |a| self.input.axis(a))
    }

    fn sound(&mut self, sound: Option<u16>, at: Vec3) {
        if let Some(sound) = sound.filter(|_| self.sounds.len() < SOUND_QUEUE) {
            self.sounds.push((usize::from(sound), at));
        }
    }

    pub(crate) fn step(&mut self, input: StepInput) {
        self.input = input;
        if let Some(shifter) = &mut self.shifter {
            let body = ride!(&self.ride, v => v.body());
            let moved =
                shifter.step(body, &mut self.bodies, self.road.as_mut(), self.water.as_mut(), Some(&mut self.player));
            self.previous_feet += moved;
            for (_, at) in &mut self.sounds {
                *at += moved;
            }
        }
        if self.pressed("use") {
            self.board();
        }
        let turn = -self.axis("look_x") * LOOK - self.axis("stick_x") * STICK / 60.0;
        let tip = -self.axis("look_y") * LOOK + self.axis("stick_y") * STICK / 60.0;
        let seated = self.seated();
        let mut drive = VehicleInput::default();
        if seated {
            let toggle = self.pressed("camera") || self.pressed("reload");
            ride!(&mut self.ride, v => {
                if toggle {
                    let next = match v.camera_mode() {
                        CameraMode::Cockpit => CameraMode::Chase,
                        CameraMode::Chase => CameraMode::Cockpit,
                    };
                    v.set_camera_mode(next);
                    v.reset_look();
                }
                v.add_look(turn, tip);
            });
            let gas = f32::from(u8::from(self.held("fire"))) - f32::from(u8::from(self.held("reverse")));
            drive = VehicleInput {
                throttle: (self.axis("move_y") + gas).clamp(-1.0, 1.0),
                steer: -self.axis("move_x"),
                brake: 0.0,
                handbrake: self.held("jump"),
            };
        } else {
            self.yaw =
                (self.yaw + turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            self.pitch = (self.pitch + tip).clamp(-1.5, 1.5);
        }
        if let Some(water) = &mut self.water {
            water.tick();
        }
        let (statics, water) = (&self.statics, self.water.as_ref());
        ride!(&mut self.ride, v => {
            v.step(statics, water, &mut self.bodies, drive, Some(&mut self.player));
        });
        self.previous_feet = self.player.position;
        if !seated {
            self.walk();
        }
        if let Some(road) = &mut self.road
            && let Some(car) = self.bodies.get(ride!(&self.ride, v => v.body()))
        {
            road.step(car.pose().position(), &mut self.bodies);
        }
        self.bodies.step(&self.statics, &mut self.impacts);
        self.impacts.drain().for_each(drop);
        self.rescue();
        self.since_door = (self.since_door + 1).min(DOOR_STEPS);
        self.notice.1 = self.notice.1.saturating_sub(1);
        self.steps += 1;
    }

    fn walk(&mut self) {
        let forward = Vec2::new(-self.yaw.sin(), -self.yaw.cos());
        let right = Vec2::new(self.yaw.cos(), -self.yaw.sin());
        let wish = (right * self.axis("move_x") + forward * self.axis("move_y")).clamp_length_max(1.0);
        let speed = if self.held("run") { RUN_SPEED } else { WALK_SPEED };
        self.player.set_walk_speed(speed);
        let input = CharacterInput {
            walk: wish,
            jump: self.pressed("jump"),
            jump_released: self.action("jump").is_some_and(|a| self.input.released(a)),
            crouch: self.held("crouch"),
        };
        self.player.step(&self.statics, &mut self.bodies, input);
        if self.player.ground().is_some() {
            self.walked += self.previous_feet.distance(self.player.position);
            if self.walked > 0.8 {
                self.walked = 0.0;
                self.sound(Some(STEP as u16), self.player.position);
            }
        }
    }

    /// Gets in or out.
    fn board(&mut self) {
        let sounds = ride!(&self.ride, v => v.sounds());
        if !self.seated() {
            if ride!(&mut self.ride, v => v.try_enter(&mut self.bodies, &mut self.player)) {
                self.since_door = 0;
                self.sound(sounds.enter, self.player.position);
            }
            return;
        }
        let pose = self.vehicle_pose(1.0).position();
        if self.place == Place::Lake {
            let (half_width, from, to, _) = JETTY;
            // Only where an exit reaches the planks: getting out on open water strands the player.
            if pose.x.abs() > half_width + 2.4 || pose.z < from - 1.0 || pose.z > to + 1.0 {
                self.notice = ("hud.dock", 150);
                return;
            }
        }
        if self.gauges(1.0).speed_mps.abs() > EXIT_SPEED {
            self.notice = ("hud.slow_down", 150);
            return;
        }
        let left = ride!(&mut self.ride, v => v.try_exit(&self.statics, &mut self.bodies, &mut self.player));
        if let Some(feet) = left {
            self.previous_feet = feet;
            // Faces the way the vehicle did.
            let nose = self.vehicle_pose(1.0).rotation() * Vec3::NEG_Z;
            (self.yaw, self.pitch) = ((-nose.x).atan2(-nose.z), 0.0);
            self.since_door = 0;
            self.sound(sounds.exit, feet);
        }
    }

    /// Back to solid ground after a fall off the road or into the lake.
    fn rescue(&mut self) {
        let floor = if self.place == Place::Lake { -0.8 } else { -4.0 };
        if self.seated() || self.player.position.y > floor {
            return;
        }
        let to = if self.place == Place::Lake {
            Vec3::new(0.0, JETTY.3 + 0.01, 25.0)
        } else {
            let car = self.vehicle_pose(1.0).position();
            Vec3::new(0.0, 1.5, car.z + 4.0)
        };
        self.player.position = to;
        self.player.velocity = Vec3::ZERO;
        self.previous_feet = to;
        self.bodies.teleport(self.player.body(), Pose::at(to));
    }

    // ------------------------------------------------------------ saves

    pub(crate) fn save(&self) -> AwaySave {
        AwaySave {
            place: self.place,
            steps: self.steps,
            bodies: self.bodies.save(),
            player: self.player.save(),
            previous_feet: self.previous_feet,
            yaw: self.yaw,
            pitch: self.pitch,
            walked: self.walked,
            ride: match &self.ride {
                Ride::Car(v) => RideSave::Car(v.save()),
                Ride::Boat(v) => RideSave::Boat(v.save()),
            },
            road: self.road.as_ref().map(Road::save),
            water: self.water.as_ref().map(Water::save),
            origin: self.shifter.as_ref().map(OriginShifter::save),
            since_door: self.since_door,
        }
    }

    /// On a freshly built place; `None` leaves it in pieces and the caller drops it.
    pub(crate) fn adopt(&mut self, s: &AwaySave) -> Option<()> {
        if s.place != self.place
            || !s.previous_feet.is_finite()
            || ![s.yaw, s.pitch, s.walked].iter().all(|x| x.is_finite())
            || s.since_door > DOOR_STEPS
        {
            return None;
        }
        self.bodies.restore(&s.bodies, &self.statics).ok()?;
        self.player.adopt(&s.player, self.player.body(), &self.bodies).ok()?;
        match (&mut self.ride, &s.ride) {
            (Ride::Car(v), RideSave::Car(saved)) => v.adopt(saved, &self.bodies).ok()?,
            (Ride::Boat(v), RideSave::Boat(saved)) => v.adopt(saved, &self.bodies).ok()?,
            _ => return None,
        }
        match (&mut self.road, &s.road) {
            (Some(road), Some(saved)) => road.adopt(saved, &self.bodies).ok()?,
            (None, None) => {}
            _ => return None,
        }
        match (&mut self.water, &s.water) {
            (Some(water), Some(saved)) => water.restore(saved).ok()?,
            (None, None) => {}
            _ => return None,
        }
        match (&mut self.shifter, &s.origin) {
            (Some(shifter), Some(saved)) => shifter.restore(saved).ok()?,
            (None, None) => {}
            _ => return None,
        }
        self.steps = s.steps;
        self.previous_feet = s.previous_feet;
        (self.yaw, self.pitch, self.walked) = (s.yaw, s.pitch, s.walked);
        self.since_door = s.since_door;
        Some(())
    }

    /// All simulation state as text. Allocates; for tests.
    pub(crate) fn snapshot(&self) -> String {
        let mut out = serde_json::to_string(&self.save()).unwrap_or_default();
        for (h, b) in self.bodies.iter() {
            let _ = write!(out, "\nbody {h:?} {:?} {:?} {:?}", b.pose(), b.velocity(), b.spin());
        }
        out
    }
}
