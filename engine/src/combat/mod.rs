//! Items, weapons, damage (docs/ai/items.md) and explosives (docs/ai/explosives.md).
//!
//! The engine knows no "sword" or "gun": an item file configures one use-action, and every way of
//! hurting something ends in the same `Damage` event.

mod ballistics;
mod explosion;
mod explosive;
mod item;
mod melee;
#[cfg(test)]
mod tests;
mod weapon;

pub use ballistics::{Ballistics, BallisticsSave, Casing, MARKS, Mark, Projectile, SHELLS, SHOTS};
pub use explosion::{BLAST_SPEED, BLASTS, Blast, BlastScene, Charge, Explosives, ExplosivesSave, ExplosivesStats};
pub use explosive::{Explosive, ExplosiveNames, ExplosiveSet, Falloff, Flash, Shake};
pub use item::{ActionDef, ClipInfo, ClipName, Item, ItemSet, Marker, Markers, MeleeDef, Names, ShotDef, SoundName};
pub use melee::{MAX_TARGETS, Melee, MeleeSave};
pub use weapon::{Recoil, Weapon, WeaponInput, WeaponOut, WeaponSave, WeaponState};

use glam::Vec3;

use crate::core::event::EventQueue;
use crate::physics::ObjectId;

/// No object: the source of damage without an owner.
pub const NOBODY: ObjectId = ObjectId::Triangle(u32::MAX);

/// The one way anything gets hurt. Receivers never need to know the weapon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Damage {
    pub source: ObjectId,
    pub target: ObjectId,
    pub amount: f32,
    pub point: Vec3,
    /// Unit vector of travel of the bullet or blade.
    pub direction: Vec3,
    /// Newton seconds along `direction`, for whatever simulates the target.
    pub impulse: f32,
    /// Index into `Names::kinds`.
    pub kind: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Death {
    pub target: ObjectId,
    pub source: ObjectId,
    pub kind: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Already dead, still invulnerable, or an amount that is not a positive number.
    Ignored,
    Hurt,
    Died,
}

/// Health of one target. The game keeps it next to the object with that `ObjectId`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Health {
    current: f32,
    max: f32,
    invulnerable_steps: u32,
    wait: u32,
}

impl Health {
    pub(crate) fn from_current(max: f32, current: f32) -> Self {
        Self { current, ..Self::new(max, 0.) }
    }

    /// `invulnerable` is the time after a hit in which further damage is ignored, in seconds.
    /// A `max` that is not positive gives a target that is already dead.
    pub fn new(max: f32, invulnerable: f32) -> Self {
        let max = if max.is_finite() { max.max(0.0) } else { 0.0 };
        let steps = (invulnerable.max(0.0) * 60.0).round() as u32;
        Self { current: max, max, invulnerable_steps: steps, wait: 0 }
    }

    pub fn current(&self) -> f32 {
        self.current
    }

    pub fn max(&self) -> f32 {
        self.max
    }

    pub fn is_dead(&self) -> bool {
        self.current <= 0.0
    }

    /// Call once per 60 Hz step.
    pub fn tick(&mut self) {
        self.wait = self.wait.saturating_sub(1);
    }

    /// Adds health to a living target.
    pub fn heal(&mut self, amount: f32) {
        if !self.is_dead() && amount > 0.0 {
            self.current = (self.current + amount).min(self.max);
        }
    }

    /// Pushes a `Death` on the hit that empties the health, and never again.
    pub fn apply(&mut self, d: &Damage, deaths: &mut EventQueue<Death>) -> Outcome {
        if self.is_dead() || self.wait > 0 || !(d.amount.is_finite() && d.amount > 0.0) {
            return Outcome::Ignored;
        }
        self.current = (self.current - d.amount).max(0.0);
        self.wait = self.invulnerable_steps;
        if !self.is_dead() {
            return Outcome::Hurt;
        }
        deaths.push(Death { target: d.target, source: d.source, kind: d.kind });
        Outcome::Died
    }
}

/// SplitMix64: the same numbers from the same seed on every build.
#[derive(Clone, Copy, Debug)]
pub struct Rng(u64);

impl Rng {
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// `Rng::new(state())` continues the same sequence.
    pub(crate) const fn state(&self) -> u64 {
        self.0
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u32 << 24) as f32
    }

    /// Unit vector inside a cone of half angle `spread` (radians) around `dir`.
    pub fn cone(&mut self, dir: Vec3, spread: f32) -> Vec3 {
        let dir = dir.normalize_or_zero();
        let (u, v) = (self.unit(), self.unit());
        if spread <= 0.0 || dir == Vec3::ZERO {
            return dir;
        }
        // Uniform over the cap, not over the angle.
        let cos = 1.0 - u * (1.0 - spread.cos());
        let sin = (1.0 - cos * cos).max(0.0).sqrt();
        let (s, c) = (v * std::f32::consts::TAU).sin_cos();
        let (a, b) = dir.any_orthonormal_pair();
        dir * cos + (a * c + b * s) * sin
    }
}
