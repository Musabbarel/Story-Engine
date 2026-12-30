//! The blade between `hit_start` and `hit_end`. The swept area is covered by capsule overlaps at
//! poses no further apart than the blade radius, turning as the blade turns. A single shape sweep
//! does not turn and rays leave gaps between them.

use glam::{Quat, Vec3};

use super::Damage;
use super::item::MeleeDef;
use crate::core::error::EngineError;
use crate::core::event::EventQueue;
use crate::physics::{Filter, Layers, ObjectId, Overlap, Pose, Scene, Shape};

/// Different targets one swing can hit; all static triangles count as one.
pub const MAX_TARGETS: usize = 32;
/// Poses tested per step. A tip faster than `MAX_POSES * radius` per step can skip a thin target.
const MAX_POSES: u32 = 256;

#[derive(Clone, Debug)]
pub struct Melee {
    def: MeleeDef,
    shape: Shape,
    length: f32,
    /// What the blade can hit.
    pub layers: Layers,
    previous: Option<(Vec3, Vec3)>,
    hit: [ObjectId; MAX_TARGETS],
    count: usize,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct MeleeSave {
    previous: Option<(Vec3, Vec3)>,
    hit: Vec<ObjectId>,
    layers: Layers,
}
impl Melee {
    pub fn save(&self) -> MeleeSave {
        self.save_over(None)
    }
    /// `save` in the memory of an older one.
    pub(crate) fn save_over(&self, old: Option<MeleeSave>) -> MeleeSave {
        let hit = old.map(|o| o.hit).unwrap_or_default();
        let hit = crate::core::pool::refill(hit, MAX_TARGETS, self.hit[..self.count].iter().copied());
        MeleeSave { previous: self.previous, hit, layers: self.layers }
    }
    pub fn restore(&mut self, s: &MeleeSave) -> Result<(), EngineError> {
        if s.hit.len() > MAX_TARGETS || s.previous.is_some_and(|(a, b)| !a.is_finite() || !b.is_finite()) {
            return Err(EngineError::new(
                crate::core::error::SAVED_STATE_INVALID,
                "Melee",
                "hit, previous",
                "valid swing",
            ));
        }
        self.previous = s.previous;
        self.layers = s.layers;
        self.count = s.hit.len();
        self.hit[..self.count].copy_from_slice(&s.hit);
        Ok(())
    }

    /// Allocates the blade shape; build it while loading.
    pub fn new(def: MeleeDef) -> Result<Self, EngineError> {
        let length = def.base.distance(def.tip);
        let shape = Shape::capsule(def.radius, length + 2.0 * def.radius)?;
        Ok(Self { def, shape, length, layers: Layers::ALL, previous: None, hit: [super::NOBODY; 32], count: 0 })
    }

    /// The blade ends in the world, from the hold socket matrix of this step.
    pub fn blade(&self, socket: glam::Mat4) -> (Vec3, Vec3) {
        (socket.transform_point3(self.def.base), socket.transform_point3(self.def.tip))
    }

    /// Call every step with the blade ends, also outside the hit window, so the first step of a
    /// window already has a previous pose. Pass `WeaponOut::swing_started` and `swinging`.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        scene: Scene,
        (base, tip): (Vec3, Vec3),
        swing_started: bool,
        swinging: bool,
        source: ObjectId,
        damage: &mut EventQueue<Damage>,
    ) {
        if swing_started {
            self.count = 0;
        }
        let (from_base, from_tip) = self.previous.unwrap_or((base, tip));
        self.previous = Some((base, tip));
        let (from, to) = ((from_tip - from_base).normalize_or_zero(), (tip - base).normalize_or_zero());
        if !swinging || from == Vec3::ZERO || to == Vec3::ZERO {
            return;
        }
        let turn = Quat::from_rotation_arc(from, to);
        let travel = base.distance(from_base) + from.angle_between(to) * self.length;
        let poses = ((travel / self.def.radius).ceil() as u32).clamp(1, MAX_POSES);
        let filter = Filter { layers: self.layers, exclude: Some(source) };
        let mut found = [Overlap::NONE; 32];
        for i in 1..=poses {
            let t = i as f32 / poses as f32;
            let along = Quat::IDENTITY.slerp(turn, t) * from;
            let root = from_base.lerp(base, t);
            let pose = Pose::new(root + along * (self.length * 0.5), Quat::from_rotation_arc(Vec3::Y, along));
            let n = scene.overlap(&self.shape, pose, filter, &mut found);
            for o in &found[..n] {
                let key = match o.object {
                    ObjectId::Triangle(_) => super::NOBODY,
                    other => other,
                };
                if self.count == MAX_TARGETS || self.hit[..self.count].contains(&key) {
                    continue;
                }
                self.hit[self.count] = key;
                self.count += 1;
                // Motion of the blade at the contact, taken from how far along the blade it is.
                let s = ((o.point - root).dot(along) / self.length).clamp(0.0, 1.0);
                let moved = base.lerp(tip, s) - from_base.lerp(from_tip, s);
                damage.push(Damage {
                    source,
                    target: o.object,
                    amount: self.def.damage,
                    point: o.point,
                    direction: moved.try_normalize().unwrap_or(-o.normal),
                    impulse: self.def.impulse,
                    kind: self.def.kind,
                });
            }
        }
    }
}
