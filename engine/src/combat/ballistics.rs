//! Bullets, casings and impact marks in fixed pools. A bullet is a ray from its old to its new
//! position, so it cannot pass through a thin wall; hitscan is the same ray over the whole range.

use glam::Vec3;

use super::item::{ActionDef, Item, ShotDef};
use super::{Damage, Rng};
use crate::core::event::EventQueue;
use crate::core::pool::{Pool, WhenFull};
use crate::physics::{Filter, Layers, ObjectId, Scene, SurfaceId};

pub const SHOTS: usize = 256;
pub const SHELLS: usize = 64;
pub const MARKS: usize = 256;

/// Each step's ray starts this far behind the bullet, so rounding cannot open a gap between two
/// steps.
const OVERLAP: f32 = 1e-3;
/// Surfaces one bullet can meet in one step.
const MAX_HITS: u32 = 8;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Projectile {
    pub position: Vec3,
    pub velocity: Vec3,
    /// Metres flown.
    pub travelled: f32,
    /// Steps flown.
    pub age: u32,
    pub shot: ShotDef,
    pub source: ObjectId,
    /// The object hit last (at first the shooter), which the ray ignores.
    skip: ObjectId,
    pierce: u8,
}

/// Plain data; drawing and physics come later.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Casing {
    pub position: Vec3,
    pub velocity: Vec3,
    /// Index into the loaded items.
    pub item: u16,
}

/// Where a bullet met static geometry. Plain data.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Mark {
    pub point: Vec3,
    pub normal: Vec3,
    pub surface: SurfaceId,
    pub kind: u16,
}

pub struct Ballistics {
    pub bullets: Pool<Projectile>,
    pub casings: Pool<Casing>,
    pub marks: Pool<Mark>,
    /// What bullets can hit.
    pub layers: Layers,
    rng: Rng,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct BallisticsSave {
    bullets: crate::core::pool::PoolSave<Projectile>,
    casings: crate::core::pool::PoolSave<Casing>,
    marks: crate::core::pool::PoolSave<Mark>,
    layers: Layers,
    rng: u64,
}
impl Ballistics {
    pub fn save(&self) -> BallisticsSave {
        self.save_over(None)
    }
    /// `save` in the memory of an older one.
    pub(crate) fn save_over(&self, old: Option<BallisticsSave>) -> BallisticsSave {
        let (bullets, casings, marks) = old.map(|o| (o.bullets, o.casings, o.marks)).unwrap_or_default();
        BallisticsSave {
            bullets: self.bullets.snapshot(bullets),
            casings: self.casings.snapshot(casings),
            marks: self.marks.snapshot(marks),
            layers: self.layers,
            rng: self.rng.state(),
        }
    }
    pub fn restore(&mut self, s: &BallisticsSave) -> Result<(), crate::core::error::EngineError> {
        use crate::core::error::{EngineError, SAVED_STATE_INVALID};
        let bad = || {
            EngineError::new(
                SAVED_STATE_INVALID,
                "Ballistics",
                "pools or motion",
                "valid projectiles, casings and marks",
            )
        };
        let mut x = Self::new(s.rng);
        x.layers = s.layers;
        x.bullets.rebuild(&s.bullets).ok_or_else(bad)?;
        x.casings.rebuild(&s.casings).ok_or_else(bad)?;
        x.marks.rebuild(&s.marks).ok_or_else(bad)?;
        for p in x.bullets.as_slice() {
            let d = p.shot;
            if !p.position.is_finite()
                || !p.velocity.is_finite()
                || p.age >= d.lifetime
                || p.pierce > d.penetration
                || !(0.0..d.range).contains(&p.travelled)
                || ![d.damage, d.impulse, d.speed, d.gravity, d.drag, d.range, d.ricochet].iter().all(|x| x.is_finite())
            {
                return Err(bad());
            }
        }
        if x.casings.as_slice().iter().any(|c| !c.position.is_finite() || !c.velocity.is_finite())
            || x.marks.as_slice().iter().any(|m| !m.point.is_finite() || !m.normal.is_finite())
        {
            return Err(bad());
        }
        *self = x;
        Ok(())
    }

    /// Allocates the three pools. A full pool recycles its oldest entry.
    pub fn new(seed: u64) -> Self {
        Self {
            bullets: Pool::new(SHOTS, WhenFull::RecycleOldest),
            casings: Pool::new(SHELLS, WhenFull::RecycleOldest),
            marks: Pool::new(MARKS, WhenFull::RecycleOldest),
            layers: Layers::ALL,
            rng: Rng::new(seed),
        }
    }

    /// Fires all pellets of `item` (nothing when it does not shoot). `origin` and `aim` are
    /// normally the eye and view direction; `source` is the shooter's collider, never hit at first.
    /// Hitscan hits are pushed to `damage` here, bullets hit in `step`.
    #[allow(clippy::too_many_arguments)]
    pub fn fire(
        &mut self,
        scene: Scene,
        item: &Item,
        origin: Vec3,
        aim: Vec3,
        source: ObjectId,
        damage: &mut EventQueue<Damage>,
    ) {
        let ActionDef::Shoot { shot, pellets, spread, .. } = item.action else { return };
        for _ in 0..pellets {
            let dir = self.rng.cone(aim, spread);
            if dir == Vec3::ZERO || !origin.is_finite() {
                return;
            }
            let mut p = Projectile {
                position: origin,
                velocity: dir * shot.speed,
                travelled: 0.0,
                age: 0,
                shot,
                source,
                skip: source,
                pierce: shot.penetration,
            };
            if shot.speed <= 0.0 {
                p.velocity = dir;
                trace(&mut p, scene, self.layers, shot.range, &mut self.marks, damage);
            } else {
                self.bullets.spawn(p);
            }
        }
    }

    /// Moves every bullet by one 60 Hz step.
    pub fn step(&mut self, scene: Scene, damage: &mut EventQueue<Damage>) {
        const DT: f32 = 1.0 / 60.0;
        let (marks, layers) = (&mut self.marks, self.layers);
        self.bullets.retain(|_, p| {
            p.velocity.y -= p.shot.gravity * DT;
            p.velocity *= (1.0 - p.shot.drag * DT).max(0.0);
            let left = p.shot.range - p.travelled;
            let length = (p.velocity.length() * DT).min(left);
            p.age += 1;
            trace(p, scene, layers, length, marks, damage) && p.age < p.shot.lifetime && p.travelled < p.shot.range
        });
    }

    pub fn eject(&mut self, casing: Casing) {
        self.casings.spawn(casing);
    }
}

/// Flies `length` metres along the velocity. False when the bullet stopped.
fn trace(
    p: &mut Projectile,
    scene: Scene,
    layers: Layers,
    mut length: f32,
    marks: &mut Pool<Mark>,
    damage: &mut EventQueue<Damage>,
) -> bool {
    let mut back = if p.age > 1 { OVERLAP } else { 0.0 };
    for _ in 0..MAX_HITS {
        let dir = p.velocity.normalize_or_zero();
        if dir == Vec3::ZERO || length <= 0.0 {
            return dir != Vec3::ZERO;
        }
        let filter = Filter { layers, exclude: Some(p.skip) };
        let Some(hit) = scene.raycast(p.position - dir * back, dir, length + back, filter) else {
            p.position += dir * length;
            p.travelled += length;
            return true;
        };
        let flown = (hit.distance - back).max(0.0);
        back = 0.0;
        (p.position, p.skip) = (hit.point, hit.object);
        p.travelled += flown;
        length -= flown;
        damage.push(Damage {
            source: p.source,
            target: hit.object,
            amount: p.shot.damage,
            point: hit.point,
            direction: dir,
            impulse: p.shot.impulse,
            kind: p.shot.kind,
        });
        if !matches!(hit.object, ObjectId::Moving(_)) {
            marks.spawn(Mark { point: hit.point, normal: hit.normal, surface: hit.surface, kind: p.shot.kind });
        }
        // Angle between the path and the surface; a start inside a solid never bounces.
        let grazing = (-dir.dot(hit.normal)).clamp(-1.0, 1.0).asin();
        if !hit.started_inside && grazing < p.shot.ricochet {
            p.velocity -= hit.normal * (2.0 * p.velocity.dot(hit.normal));
        } else if p.pierce > 0 {
            p.pierce -= 1;
        } else {
            return false;
        }
    }
    false
}
