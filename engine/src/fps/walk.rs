//! The player on foot.

use glam::{Quat, Vec2, Vec3};

use crate::core::error::EngineError;
use crate::core::input::{ActionId, ActionMap, StepInput};
use crate::core::names::closest;
use crate::physics::{Bodies, Character, CharacterConfig, CharacterInput, StaticWorld};

/// Radians per look unit (a mouse pixel).
pub const LOOK: f32 = 0.0025;
/// Radians per second with the look stick all the way.
pub const STICK: f32 = 2.8;
/// Metres walked on the ground between two footsteps.
const STRIDE: f32 = 0.8;

/// One step's input read by action and axis name. An unknown name is never held; a debug build panics with the
/// closest one there is. Ask `map` first for an action the game may do without.
///
/// The names [`Walker`] reads: actions `run`, `jump`, `crouch`; axes `move_x`, `move_y`, `look_x`,
/// `look_y`, `stick_x`, `stick_y`.
#[derive(Clone, Copy)]
pub struct Pad<'a> {
    pub map: &'a ActionMap,
    pub input: StepInput,
}

impl Pad<'_> {
    fn action(&self, name: &str) -> Option<ActionId> {
        let id = self.map.action(name);
        debug_assert!(id.is_some(), "no action `{name}` in input.ron; {}", near(name, self.map.action_names()));
        id
    }
    pub fn held(&self, name: &str) -> bool {
        self.action(name).is_some_and(|a| self.input.held(a))
    }
    pub fn pressed(&self, name: &str) -> bool {
        self.action(name).is_some_and(|a| self.input.pressed(a))
    }
    pub fn released(&self, name: &str) -> bool {
        self.action(name).is_some_and(|a| self.input.released(a))
    }
    pub fn axis(&self, name: &str) -> f32 {
        let id = self.map.axis(name);
        debug_assert!(id.is_some(), "no axis `{name}` in input.ron; {}", near(name, self.map.axis_names()));
        id.map_or(0.0, |a| self.input.axis(a))
    }
    /// (turn, tip) in radians this step asks for, for what keeps a look of its own (a seat).
    pub fn look(&self) -> (f32, f32) {
        let turn = -self.axis("look_x") * LOOK - self.axis("stick_x") * STICK / 60.0;
        let tip = -self.axis("look_y") * LOOK + self.axis("stick_y") * STICK / 60.0;
        (turn, tip)
    }
}

fn near(name: &str, known: &[String]) -> String {
    closest(name, known.iter().map(String::as_str))
}

fn wrap(yaw: f32) -> f32 {
    (yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// A character with a look. All fields are the state a save needs, besides `Character::save`.
pub struct Walker {
    pub player: Character,
    pub previous_feet: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    /// Metres since the last footstep.
    pub walked: f32,
    pub walk_speed: f32,
    pub run_speed: f32,
}

impl Walker {
    /// Stands at `feet`, looking along -Z.
    pub fn new(feet: Vec3, walk_speed: f32, run_speed: f32, bodies: &mut Bodies) -> Result<Walker, EngineError> {
        let config = CharacterConfig { walk_speed, ..CharacterConfig::default() };
        let player = Character::new(config, feet, bodies)?;
        Ok(Walker { player, previous_feet: feet, yaw: 0.0, pitch: 0.0, walked: 0.0, walk_speed, run_speed })
    }

    /// Turns by this step's mouse and stick.
    pub fn look(&mut self, pad: Pad) {
        let (turn, tip) = pad.look();
        self.turn(turn, tip);
    }

    /// Turns by radians.
    pub fn turn(&mut self, turn: f32, tip: f32) {
        self.yaw = wrap(self.yaw + turn);
        self.pitch = (self.pitch + tip).clamp(-1.5, 1.5);
    }

    /// Walks, runs, jumps and crouches one step. True when a footstep is due.
    pub fn walk(&mut self, pad: Pad, statics: &StaticWorld, bodies: &mut Bodies) -> bool {
        let forward = Vec2::new(-self.yaw.sin(), -self.yaw.cos());
        let right = Vec2::new(self.yaw.cos(), -self.yaw.sin());
        let wish = (right * pad.axis("move_x") + forward * pad.axis("move_y")).clamp_length_max(1.0);
        self.player.set_walk_speed(if pad.held("run") { self.run_speed } else { self.walk_speed });
        let input = CharacterInput {
            walk: wish,
            jump: pad.pressed("jump"),
            jump_released: pad.released("jump"),
            crouch: pad.held("crouch"),
        };
        self.previous_feet = self.player.position;
        self.player.step(statics, bodies, input);
        if self.player.ground().is_some() {
            self.walked += self.previous_feet.distance(self.player.position);
            if self.walked > STRIDE {
                self.walked = 0.0;
                return true;
            }
        }
        false
    }

    /// The eye after the last step, for the simulation. Draw from [`camera::eye`](super::camera::eye).
    pub fn eye(&self) -> Vec3 {
        self.player.position + Vec3::Y * self.player.eye_height(1.0)
    }

    pub fn view(&self) -> Quat {
        Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(self.pitch)
    }
}
