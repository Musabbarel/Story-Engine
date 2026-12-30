//! Drives a `Game` on the real level and models by input only.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

use glam::{Vec2, Vec3};
use story_engine::core::input::{InputSampler, Key, MouseButton, RawEvent, StepInput};
pub use story_engine::fps::FirstPerson;
use story_engine::fps::LOOK;
#[allow(unused_imports)]
pub use story_engine_game::{Game, load, snapshot};

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

pub struct Driver {
    pub game: Game,
    sampler: InputSampler,
    pub inputs: Vec<StepInput>,
}

impl Driver {
    pub fn new() -> Driver {
        let game = load(&root(), &root().join("../target/test-dunyasi/plain"), false)
            .unwrap_or_else(|e| panic!("{}", e.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")));
        let sampler = InputSampler::new(game.action_map().clone());
        Driver { game, sampler, inputs: Vec::new() }
    }

    /// A directory of its own for checkpoints.
    pub fn with_saves(name: &str) -> Driver {
        let mut d = Driver::new();
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        d.game.set_save_dir(&dir, "0.1.0").unwrap();
        d
    }

    pub fn step(&mut self) {
        let input = self.sampler.sample();
        self.inputs.push(input);
        self.game.step(&input);
    }

    pub fn wait(&mut self, steps: u32) {
        (0..steps).for_each(|_| self.step());
    }

    pub fn key(&mut self, key: Key, down: bool) {
        self.sampler.apply(RawEvent::Key { key, down });
    }

    pub fn tap(&mut self, key: Key) {
        self.key(key, true);
        self.step();
        self.key(key, false);
        self.step();
    }

    /// One notch of the wheel, positive away from the player, and two steps.
    pub fn wheel(&mut self, notches: f32) {
        self.sampler.apply(RawEvent::Wheel { notches });
        self.step();
        self.step();
    }

    pub fn click(&mut self) {
        self.sampler.apply(RawEvent::Mouse { button: MouseButton::Left, down: true });
        self.step();
        self.sampler.apply(RawEvent::Mouse { button: MouseButton::Left, down: false });
        self.step();
    }

    /// A raw mouse event and one step.
    pub fn mouse(&mut self, event: RawEvent) {
        self.sampler.apply(event);
        self.step();
    }

    pub fn feet(&self) -> Vec3 {
        self.game.stage.walker.player.position
    }

    fn turn_to(&mut self, yaw: f32, pitch: f32) {
        let w = &self.game.stage;
        let turn = (w.walker.yaw - yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
        // The script's mouse: relative motion, like the window's.
        self.sampler.apply(RawEvent::MouseMotion { dx: turn / LOOK, dy: (w.walker.pitch - pitch) / LOOK });
    }

    /// Looks at a point and takes one step.
    pub fn look_at(&mut self, at: Vec3) {
        let d = at - self.game.stage.eye();
        self.turn_to((-d.x).atan2(-d.z), d.y.atan2(Vec2::new(d.x, d.z).length()));
        self.step();
    }

    /// Walks towards (x, z) with W held; stops there or after `limit` steps.
    pub fn walk(&mut self, x: f32, z: f32, limit: u32) -> bool {
        self.walk_until(x, z, limit, |_| false)
    }

    /// `walk`, also stopping as soon as `done` says so.
    pub fn walk_until(&mut self, x: f32, z: f32, limit: u32, mut done: impl FnMut(&Game) -> bool) -> bool {
        self.key(Key::KeyW, true);
        let mut arrived = false;
        for _ in 0..limit {
            let d = Vec2::new(x, z) - Vec2::new(self.feet().x, self.feet().z);
            if d.length() < 0.2 || done(&self.game) {
                arrived = true;
                break;
            }
            self.turn_to((-d.x).atan2(-d.y), 0.0);
            self.step();
        }
        self.key(Key::KeyW, false);
        self.step();
        arrived
    }

    pub fn go(&mut self, x: f32, z: f32) {
        assert!(self.walk(x, z, 900), "stuck on the way to ({x}, {z}) at {}", self.feet());
    }
}
