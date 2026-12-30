//! What moves and lights the view besides the walker: landing dip and blasts.

use glam::{Quat, Vec3};

use super::walk::Walker;
use crate::combat::{Blast, Flash, Shake};
use crate::render::Camera;

/// A blast, for the light and the camera. Drawing only, so a save need not keep it.
#[derive(Clone, Copy, Debug)]
pub struct Boom {
    pub position: Vec3,
    pub flash: Flash,
    pub shake: Shake,
    /// Step count of the blast.
    pub step: u64,
}

/// The blasts still lighting the scene and shaking the camera, oldest first. A fixed number.
pub struct Booms {
    list: Vec<Boom>,
    most: usize,
}

impl std::ops::Deref for Booms {
    type Target = [Boom];
    fn deref(&self) -> &[Boom] {
        &self.list
    }
}

impl Booms {
    pub fn new(capacity: usize) -> Booms {
        let most = capacity.max(1);
        Booms { list: Vec::with_capacity(most), most }
    }

    /// Forgets those that are over at step `now`.
    pub fn expire(&mut self, now: u64) {
        self.list.retain(|b| ((now - b.step) as f32) < b.flash.seconds.max(b.shake.seconds) * 60.0);
    }

    pub fn add(&mut self, b: &Blast, now: u64) {
        if self.list.len() == self.most {
            self.list.remove(0);
        }
        self.list.push(Boom { position: b.position, flash: b.flash, shake: b.shake, step: now });
    }

    /// Metres the camera is off its place for a player at `at`: less with distance, gone with time.
    pub fn shake(&self, at: Vec3, now: u64, alpha: f32) -> Vec3 {
        let mut out = Vec3::ZERO;
        for b in &self.list {
            let t = ((now - b.step) as f32 + alpha - 1.0).max(0.0) / 60.0;
            if t >= b.shake.seconds {
                continue;
            }
            let near = 1.0 / (1.0 + at.distance(b.position) / 5.0).powi(2);
            let strength = b.shake.strength * near * (1.0 - t / b.shake.seconds);
            out += Vec3::new((t * 83.0).sin(), (t * 109.0).cos(), (t * 71.0).sin()) * strength;
        }
        out.clamp_length_max(0.12)
    }

    /// (position, colour) of the light of each blast still burning.
    pub fn flashes(&self, now: u64) -> impl Iterator<Item = (Vec3, Vec3)> {
        self.list.iter().filter_map(move |b| {
            let left = 1.0 - (now - b.step) as f32 / 60.0 / b.flash.seconds;
            (left > 0.0).then(|| (b.position, Vec3::from(b.flash.color) * b.flash.intensity * left))
        })
    }
}

/// The eye between the last two steps. With `effects`, the blasts and the step it is now, it sinks a little on landing
/// and shakes with blasts; pass `None` when the player turned "camera dip" off.
pub fn eye(walker: &Walker, alpha: f32, effects: Option<(&Booms, u64)>) -> Vec3 {
    let feet = walker.previous_feet.lerp(walker.player.position, alpha);
    let dip = if effects.is_some() { walker.player.landing_dip(alpha) } else { 0.0 };
    let shake = effects.map_or(Vec3::ZERO, |(booms, now)| booms.shake(walker.player.position, now, alpha));
    feet + Vec3::Y * (walker.player.eye_height(alpha) - dip) + shake
}

pub fn camera(eye: Vec3, view: Quat, fov_y: f32, aspect: f32, far: f32) -> Camera {
    Camera::perspective(eye, eye + view * Vec3::NEG_Z, view * Vec3::Y, fov_y, aspect, 0.05, far)
}
