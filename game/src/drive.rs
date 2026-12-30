//! The road and the lake: places of their own, each with one vehicle and the player. The yard is not
//! stepped while the player is in one of these; the road could not have its `StaticWorld` anyway,
//! which cannot follow an origin shift.

use std::fmt::Write as _;

use glam::Vec3;
use serde::{Deserialize, Serialize};
use story_engine::core::error::{EngineError, Errors};
use story_engine::core::event::EventQueue;
use story_engine::core::pool::WhenFull;
use story_engine::fps::level::fail;
use story_engine::fps::{Cues, Pad, Stage, Walker, camera};
use story_engine::physics::{
    Bodies, BodiesConfig, BodiesSave, CharacterSave, Collider, Impact, Pose, Shape, StaticWorld,
};
use story_engine::vehicle::{
    Boat, BoatSave, CameraMode, CameraView, Gauges, OriginSave, OriginShifter, Road, RoadSave, Vehicle, VehicleInput,
    VehicleSave, VehicleSet, Water, WaterSave, Wheeled, WheeledSave,
};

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

    /// Of its saves.
    pub fn slot(self) -> &'static str {
        if self == Place::Road { "road" } else { "lake" }
    }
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
    pub place: Place,
    /// Footsteps.
    step: Option<u16>,
    pub steps: u64,
    pub statics: StaticWorld,
    pub bodies: Bodies,
    impacts: EventQueue<Impact>,
    /// The player; the look is that on foot, in the seat the vehicle keeps its own.
    pub walker: Walker,
    pub ride: Ride,
    pub road: Option<Road>,
    pub water: Option<Water>,
    pub shifter: Option<OriginShifter>,
    /// Steps since the last getting in or out.
    pub since_door: u32,
    /// (sound, position) not yet played.
    pub sounds: Cues,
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
fn basin() -> Result<StaticWorld, EngineError> {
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
    pub(crate) fn new(stage: &Stage, set: &VehicleSet, place: Place) -> Result<Away, Errors> {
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
        let walker = Walker::new(feet, stage.walker.walk_speed, stage.walker.run_speed, &mut bodies)?;
        Ok(Away {
            place,
            step: stage.content.sounds.id("step").ok(),
            steps: 0,
            statics,
            bodies,
            impacts: EventQueue::new(64, WhenFull::RecycleOldest),
            walker,
            ride,
            road,
            water,
            shifter,
            since_door: DOOR_STEPS,
            sounds: Cues::default(),
            notice: ("", 0),
        })
    }

    // ------------------------------------------------------------ reading

    pub fn seated(&self) -> bool {
        ride!(&self.ride, v => v.is_occupied())
    }
    pub fn can_enter(&self) -> bool {
        ride!(&self.ride, v => v.can_enter(&self.bodies, self.walker.player.position))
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
        CameraView { position: camera::eye(&self.walker, alpha, None), rotation: self.walker.view(), fov_y: 1.2 }
    }

    // ------------------------------------------------------------ step

    fn sound(&mut self, sound: Option<u16>, at: Vec3) {
        if let Some(sound) = sound {
            self.sounds.push(sound, at);
        }
    }

    /// (sound, volume, pitch, place) of the engine and the skid of the vehicle.
    pub(crate) fn loops(&self) -> [(Option<u16>, f32, f32, Vec3); 2] {
        let sounds = ride!(&self.ride, v => v.sounds());
        let g = self.gauges(1.0);
        let at = self.vehicle_pose(1.0).position();
        [(sounds.engine, g.engine_volume * 0.5, g.engine_pitch), (sounds.skid, g.slip * 0.35, 1.0)]
            .map(|(sound, volume, pitch)| (sound, volume.clamp(0.0, 1.0), pitch.clamp(0.05, 8.0), at))
    }

    pub(crate) fn step(&mut self, pad: Pad) {
        if let Some(shifter) = &mut self.shifter {
            let body = ride!(&self.ride, v => v.body());
            let moved = shifter.step(
                body,
                &mut self.bodies,
                self.road.as_mut(),
                self.water.as_mut(),
                Some(&mut self.walker.player),
            );
            self.walker.previous_feet += moved;
            for (_, at) in self.sounds.iter_mut() {
                *at += moved;
            }
        }
        if pad.pressed("use") {
            self.board();
        }
        let (turn, tip) = pad.look();
        let seated = self.seated();
        let mut drive = VehicleInput::default();
        if seated {
            let toggle = pad.pressed("camera") || pad.pressed("reload");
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
            let gas = f32::from(u8::from(pad.held("fire"))) - f32::from(u8::from(pad.held("reverse")));
            drive = VehicleInput {
                throttle: (pad.axis("move_y") + gas).clamp(-1.0, 1.0),
                steer: -pad.axis("move_x"),
                brake: 0.0,
                handbrake: pad.held("jump"),
            };
        } else {
            self.walker.turn(turn, tip);
        }
        if let Some(water) = &mut self.water {
            water.tick();
        }
        let (statics, water) = (&self.statics, self.water.as_ref());
        ride!(&mut self.ride, v => {
            v.step(statics, water, &mut self.bodies, drive, Some(&mut self.walker.player));
        });
        self.walker.previous_feet = self.walker.player.position;
        if !seated && self.walker.walk(pad, &self.statics, &mut self.bodies) {
            self.sound(self.step, self.walker.player.position);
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

    /// Gets in or out.
    fn board(&mut self) {
        let sounds = ride!(&self.ride, v => v.sounds());
        if !self.seated() {
            if ride!(&mut self.ride, v => v.try_enter(&mut self.bodies, &mut self.walker.player)) {
                self.since_door = 0;
                self.sound(sounds.enter, self.walker.player.position);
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
        let left = ride!(&mut self.ride, v => v.try_exit(&self.statics, &mut self.bodies, &mut self.walker.player));
        if let Some(feet) = left {
            self.walker.previous_feet = feet;
            // Faces the way the vehicle did.
            let nose = self.vehicle_pose(1.0).rotation() * Vec3::NEG_Z;
            (self.walker.yaw, self.walker.pitch) = ((-nose.x).atan2(-nose.z), 0.0);
            self.since_door = 0;
            self.sound(sounds.exit, feet);
        }
    }

    /// Back to solid ground after a fall off the road or into the lake.
    fn rescue(&mut self) {
        let floor = if self.place == Place::Lake { -0.8 } else { -4.0 };
        if self.seated() || self.walker.player.position.y > floor {
            return;
        }
        let to = if self.place == Place::Lake {
            Vec3::new(0.0, JETTY.3 + 0.01, 25.0)
        } else {
            let car = self.vehicle_pose(1.0).position();
            Vec3::new(0.0, 1.5, car.z + 4.0)
        };
        self.walker.player.position = to;
        self.walker.player.velocity = Vec3::ZERO;
        self.walker.previous_feet = to;
        self.bodies.teleport(self.walker.player.body(), Pose::at(to));
    }

    // ------------------------------------------------------------ saves

    pub(crate) fn save(&self) -> AwaySave {
        AwaySave {
            place: self.place,
            steps: self.steps,
            bodies: self.bodies.save(),
            player: self.walker.player.save(),
            previous_feet: self.walker.previous_feet,
            yaw: self.walker.yaw,
            pitch: self.walker.pitch,
            walked: self.walker.walked,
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
        self.walker.player.adopt(&s.player, self.walker.player.body(), &self.bodies).ok()?;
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
        let w = &mut self.walker;
        (w.previous_feet, w.yaw, w.pitch, w.walked) = (s.previous_feet, s.yaw, s.pitch, s.walked);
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
