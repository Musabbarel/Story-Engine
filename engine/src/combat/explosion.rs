//! Explosives at run time: held, thrown and placed charges, blasts and chains. Docs: docs/ai/explosives.md.

use std::collections::VecDeque;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use super::{Damage, Explosive, ExplosiveSet, Flash, NOBODY, Shake};
use crate::core::error::{EngineError, SAVED_STATE_INVALID};
use crate::core::event::{EventQueue, PushOutcome};
use crate::core::pool::{Handle, Pool, PoolSave, WhenFull, refill, remake};
use crate::fracture::{DEBRIS, Fractures, Material};
use crate::physics::{
    Aabb, Bodies, Body, BodyDesc, Collider, Filter, Impact, Layers, Motion, ObjectId, Overlap, Pose, Scene, Shape,
    StaticWorld,
};

/// Blasts per step. The rest of a chain waits, in order, for the next step.
pub const BLASTS: usize = 8;
/// The most speed one blast gives a body, m/s: light things must not tunnel or leave the level.
pub const BLAST_SPEED: f32 = 15.0;
/// Bodies one blast can reach, nearest first.
const TARGETS: usize = 256;
/// Shapes that can shield others in one step.
const SHIELDS: usize = 512;
/// A moving body shields what is behind it when its box is at least this large in two directions.
const SHIELD_SIZE: f32 = 0.75;
/// What a body leans on may be this far in front of its surface and still not hide it.
const LEAN: f32 = 0.01;
/// Closer to the surface than this is contact noise.
const TOUCH: f32 = 0.002;

/// One explosive in the world or in a hand.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Charge {
    /// Index into `ExplosiveSet::all`.
    pub kind: u16,
    /// Who gets the blame: the thrower, or whoever set off a chain.
    pub source: ObjectId,
    /// `None` while held.
    pub body: Option<Handle<Body>>,
    /// Steps left; `None` when the fuse is not lit.
    pub fuse: Option<u32>,
    /// Where it is while held.
    pub position: Vec3,
}

/// A blast of this step, for drawing, sound and camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blast {
    pub position: Vec3,
    pub kind: u16,
    pub source: ObjectId,
    /// Indexes into `Names::effects` and `sounds`.
    pub effect: u16,
    pub sound: u16,
    pub flash: Flash,
    pub shake: Shake,
}

/// What a blast acts on.
pub struct BlastScene<'a> {
    pub world: &'a StaticWorld,
    pub bodies: &'a mut Bodies,
    pub fractures: &'a mut Fractures,
    /// Gets one event per body in reach. Loose and standing fracture pieces get none.
    pub damage: &'a mut EventQueue<Damage>,
    /// Whose push `Explosives::step` returns; `NOBODY` for none.
    pub player: ObjectId,
}

/// Counts since the start. All stay 0 in a scene that fits the limits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExplosivesStats {
    /// `hold` or `place` refused: no free charge, unknown kind or no such body.
    pub rejected: u64,
    /// Blasts with more bodies in reach than they can handle, or steps with too many shields.
    pub truncated: u64,
    /// Damage events lost to a full queue: refused, or pushed out by a newer one.
    pub damage_lost: u64,
    /// Charges dropped because something else despawned their body.
    pub orphaned: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExplosivesSave {
    kinds: Vec<String>,
    /// Full fuse of each kind when saved.
    fuses: Vec<Option<u32>>,
    charges: PoolSave<Charge>,
    waiting: Vec<Handle<Charge>>,
    layers: Layers,
    stats: ExplosivesStats,
}

pub struct Explosives {
    set: ExplosiveSet,
    charges: Pool<Charge>,
    /// Set off and not yet gone off, oldest first. Each charge is in it at most once, so it never overflows.
    waiting: VecDeque<Handle<Charge>>,
    blasts: Vec<Blast>,
    /// What blasts reach and what shields from them.
    pub layers: Layers,
    stats: ExplosivesStats,
    shields: Vec<Collider>,
    found: Vec<Overlap>,
    empty: StaticWorld,
}

impl Explosives {
    /// Allocates everything. A full pool refuses new charges; none ever disappears for another.
    pub fn new(set: ExplosiveSet, capacity: usize) -> Self {
        Self {
            set,
            charges: Pool::new(capacity, WhenFull::Reject),
            waiting: VecDeque::with_capacity(capacity),
            blasts: Vec::with_capacity(BLASTS),
            layers: Layers::ALL,
            stats: ExplosivesStats::default(),
            shields: Vec::with_capacity(SHIELDS),
            found: vec![Overlap::NONE; TARGETS + 1],
            empty: StaticWorld::default(),
        }
    }

    pub fn set(&self) -> &ExplosiveSet {
        &self.set
    }
    pub fn get(&self, charge: Handle<Charge>) -> Option<&Charge> {
        self.charges.get(charge)
    }
    pub fn iter(&self) -> impl Iterator<Item = (Handle<Charge>, &Charge)> {
        self.charges.iter()
    }
    /// The blasts of the last `step`, in the order they went off.
    pub fn blasts(&self) -> &[Blast] {
        &self.blasts
    }
    /// Charges that go off in the next steps because this one was full.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }
    pub fn stats(&self) -> ExplosivesStats {
        self.stats
    }

    fn add(&mut self, charge: Charge) -> Option<Handle<Charge>> {
        let known = usize::from(charge.kind) < self.set.all().len();
        let h = if known { self.charges.spawn(charge) } else { None };
        self.stats.rejected += u64::from(h.is_none());
        h
    }

    /// A charge in the hand of `source`, not lit. `None` when the pool is full.
    pub fn hold(&mut self, kind: u16, source: ObjectId, position: Vec3) -> Option<Handle<Charge>> {
        self.add(Charge { kind, source, body: None, fuse: None, position })
    }

    /// Makes a live body explosive: a barrel, a mine. From now on the charge owns the body and
    /// despawns it with the blast. `None` when the pool is full or the body is not free.
    pub fn place(&mut self, kind: u16, bodies: &Bodies, body: Handle<Body>) -> Option<Handle<Charge>> {
        if bodies.get(body).is_none() || self.charge_of(body).is_some() {
            self.stats.rejected += 1;
            return None;
        }
        self.add(Charge { kind, source: NOBODY, body: Some(body), fuse: None, position: Vec3::ZERO })
    }

    /// Moves a held charge with the hand. A lit one goes off there.
    pub fn carry(&mut self, charge: Handle<Charge>, position: Vec3) {
        if let Some(c) = self.charges.get_mut(charge)
            && position.is_finite()
        {
            c.position = position;
        }
    }

    /// Lights the fuse, once. Does nothing for a kind without one.
    pub fn arm(&mut self, charge: Handle<Charge>) {
        if let Some(c) = self.charges.get_mut(charge) {
            c.fuse = c.fuse.or(self.set[c.kind].fuse);
        }
    }

    /// Turns a held charge into a body with the pose and velocity of `desc`, and lights the fuse.
    /// False, and still held, when `Bodies` has no room.
    pub fn throw(&mut self, charge: Handle<Charge>, bodies: &mut Bodies, desc: &BodyDesc) -> bool {
        let Some(c) = self.charges.get_mut(charge).filter(|c| c.body.is_none()) else { return false };
        let mut desc = desc.clone();
        // Or a hard throw would pass through walls.
        desc.fast = true;
        c.body = bodies.spawn(&desc);
        if c.body.is_none() {
            return false;
        }
        self.arm(charge);
        true
    }

    /// Takes a charge out of the world with its body, without a blast.
    pub fn remove(&mut self, charge: Handle<Charge>, bodies: &mut Bodies) {
        if let Some(body) = self.charges.despawn(charge).and_then(|c| c.body) {
            bodies.despawn(body);
        }
        self.waiting.retain(|h| *h != charge);
    }

    /// Goes off in the next `step`, whatever its triggers are.
    pub fn detonate(&mut self, charge: Handle<Charge>) {
        if self.charges.contains(charge) && !self.waiting.contains(&charge) {
            self.waiting.push_back(charge);
        }
    }

    /// Feed every `Impact` of `Bodies::step`.
    pub fn impact(&mut self, bodies: &Bodies, hit: &Impact) {
        for body in [Some(hit.body), bodies.handle(hit.other)].into_iter().flatten() {
            if let Some((h, _)) = self.charge_of(body).filter(|(_, e)| e.on_impact.is_some_and(|v| hit.speed > v)) {
                self.detonate(h);
            }
        }
    }

    /// Feed every `Damage` of weapons. Those of blasts do no harm: they are already accounted for.
    pub fn damage(&mut self, bodies: &Bodies, hit: &Damage) {
        if hit.amount > 0.0
            && let Some(body) = bodies.handle(hit.target)
        {
            self.hurt(body, hit.source);
        }
    }

    /// A story event: sets off every charge whose kind waits for it. `event` indexes
    /// `Names::events`. Held ones too.
    pub fn event(&mut self, event: u16) {
        for (h, c) in self.charges.iter() {
            if self.set[c.kind].on_event == Some(event) && !self.waiting.contains(&h) {
                self.waiting.push_back(h);
            }
        }
    }

    fn charge_of(&self, body: Handle<Body>) -> Option<(Handle<Charge>, &Explosive)> {
        let (h, c) = self.charges.iter().find(|(_, c)| c.body == Some(body))?;
        Some((h, &self.set[c.kind]))
    }

    fn hurt(&mut self, body: Handle<Body>, source: ObjectId) {
        let Some((h, _)) = self.charge_of(body).filter(|(_, e)| e.on_damage) else { return };
        if self.waiting.contains(&h) {
            return;
        }
        self.charges.get_mut(h).expect("found above").source = source;
        self.detonate(h);
    }

    /// Once per step, after `Bodies::step` and its impacts, before the damage queue is drained and
    /// before `Fractures::step`. Returns the push on the player in newton seconds, for
    /// `Character::knock`. Never allocates.
    pub fn step(&mut self, mut s: BlastScene) -> Vec3 {
        self.blasts.clear();
        let (waiting, stats) = (&mut self.waiting, &mut self.stats);
        self.charges.retain(|h, c| {
            let alive = c.body.is_none_or(|b| s.bodies.get(b).is_some());
            if !alive {
                stats.orphaned += 1;
                waiting.retain(|w| *w != h);
            }
            alive
        });
        for (h, c) in self.charges.iter_mut() {
            let Some(left) = &mut c.fuse else { continue };
            *left = left.saturating_sub(1);
            if *left == 0 && !waiting.contains(&h) {
                waiting.push_back(h);
            }
        }
        let mut push = Vec3::ZERO;
        if self.waiting.is_empty() {
            return push;
        }
        self.find_shields(&s);
        while self.blasts.len() < BLASTS
            && let Some(h) = self.waiting.pop_front()
        {
            push += self.explode(h, &mut s);
        }
        push
    }

    /// Taken once, so a wall that breaks in this step still protects until the next one.
    fn find_shields(&mut self, s: &BlastScene) {
        self.shields.clear();
        for (h, b) in s.bodies.iter() {
            let size = bounds(s.bodies, h).map_or(Vec3::ZERO, |b| b.max - b.min);
            let wide = size.to_array().iter().filter(|v| **v >= SHIELD_SIZE).count() >= 2;
            // Standing pieces of a broken wall are small, but together they still are the wall.
            if !(wide || b.motion() == Motion::Static)
                || self.charge_of(h).is_some()
                || s.fractures.part(h).is_some_and(|(m, _)| m == Material::Glass)
            {
                continue;
            }
            for part in s.bodies.parts(h) {
                if self.shields.len() == SHIELDS {
                    self.stats.truncated += 1;
                    return;
                }
                self.shields.push(part.clone());
            }
        }
    }

    /// Share of the body that `center` sees, over two points on a small body and up to six on a larger one.
    fn exposure(&self, s: &BlastScene, center: Vec3, h: Handle<Body>, nearest: Vec3) -> f32 {
        let (Some(body), Some(b)) = (s.bodies.get(h), bounds(s.bodies, h)) else { return 0.0 };
        let (middle, half) = ((b.min + b.max) * 0.5, (b.max - b.min) * 0.4);
        let side = Vec3::Y.cross(middle - center).try_normalize().unwrap_or(Vec3::X);
        let (up, side) = (Vec3::Y * half.y, side * side.abs().dot(half));
        let scene = Scene { world: s.world, moving: &self.shields };
        let filter = Filter { layers: self.layers, exclude: Some(Bodies::object(h)) };
        let points = [nearest, body.center(), middle + up, middle - up, middle + side, middle - side];
        // Where each ray meets a shield.
        let count = if half.max_element() * 2.5 < SHIELD_SIZE { 2 } else { points.len() };
        let mut blocked = [f32::INFINITY; 6];
        for (blocked, p) in blocked.iter_mut().zip(points).take(count) {
            let hit = scene.raycast(center, p - center, p.distance(center) - TOUCH, filter);
            *blocked = hit.map_or(f32::INFINITY, |hit| hit.distance);
        }
        let blocked = &blocked[..count];
        // Nearly every body is all in view or all hidden, and needs no rays against itself.
        if blocked.iter().all(|d| *d == f32::INFINITY) {
            return 1.0;
        }
        if blocked.iter().all(|d| *d < nearest.distance(center) - LEAN) {
            return 0.0;
        }
        let (mut seen, mut all) = (0.0, 0.0);
        for (i, (point, &blocked)) in points.into_iter().zip(blocked).enumerate() {
            let (to, length) = (point - center, point.distance(center));
            let entry = s.bodies.parts(h).filter_map(|part| {
                let alone = Scene { world: &self.empty, moving: std::slice::from_ref(part) };
                alone.raycast(center, to, length * 2.0, Filter::ALL).map(|hit| hit.distance)
            });
            let entry = entry.fold(f32::INFINITY, f32::min);
            // The last four come from the bounding box: a ray past the body itself says nothing.
            if entry == f32::INFINITY && i >= 2 {
                continue;
            }
            all += 1.0;
            let end = entry.min(length);
            // Within `LEAN` of the surface, a shield hides only when the body's surface is past it:
            // then a ray back from just behind the surface meets it from outside.
            let hidden = blocked < end - TOUCH
                && (blocked < end - LEAN || {
                    let dir = to / length;
                    let back = scene.raycast(center + dir * (end + TOUCH * 0.5), -dir, end - blocked + TOUCH, filter);
                    back.is_some_and(|hit| !hit.started_inside)
                });
            if !hidden {
                seen += 1.0;
            }
        }
        seen / all
    }

    /// Returns the push on the player.
    fn explode(&mut self, h: Handle<Charge>, s: &mut BlastScene) -> Vec3 {
        let mut push = Vec3::ZERO;
        let Some(charge) = self.charges.get(h).copied() else { return push };
        let own = charge.body.and_then(|b| s.bodies.get(b));
        if charge.body.is_some() && own.is_none() {
            // An earlier blast of this step despawned it.
            self.charges.despawn(h);
            self.stats.orphaned += 1;
            return push;
        }
        let center = own.map_or(charge.position, Body::center);
        let e = &self.set[charge.kind];
        let (outer, impulse, damage, kind) = (e.outer, e.impulse, e.damage, e.kind);
        self.blasts.push(Blast {
            position: center,
            kind: charge.kind,
            source: charge.source,
            effect: e.effect,
            sound: e.sound,
            flash: e.flash,
            shake: e.shake,
        });
        self.charges.despawn(h);
        if let Some(body) = charge.body {
            s.bodies.despawn(body);
        }

        let mut found = std::mem::take(&mut self.found);
        let scene = Scene { world: &self.empty, moving: s.bodies.colliders() };
        let ball = Shape::sphere(outer).expect("checked at load");
        let mut n = scene.overlap(&ball, Pose::at(center), self.layers, &mut found);
        if n > TARGETS {
            self.stats.truncated += 1;
            n = TARGETS;
        }
        for (i, o) in found[..n].iter().enumerate() {
            // Gone when an earlier hit of this blast broke the object it was a piece of.
            let Some(h) = s.bodies.handle(o.object) else { continue };
            let compound = s.bodies.parts(h).nth(1).is_some();
            if compound && found[..i].iter().any(|before| before.object == o.object) {
                continue;
            }
            let distance = (outer - o.depth).max(0.0);
            let exposure = if distance > 0.0 { self.exposure(s, center, h, o.point) } else { 1.0 };
            if exposure == 0.0 {
                continue;
            }
            let e = &self.set[charge.kind];
            let share = e.falloff_at(distance) * exposure;
            let strength = impulse * share;
            let body = s.bodies.get(h).expect("handle is live");
            let (motion, mass, middle) = (body.motion(), body.mass(), body.center());
            let direction = (middle - center).try_normalize().unwrap_or(Vec3::Y);
            let part = s.fractures.part(h);
            let loose = s.bodies.parts(h).any(|p| p.layers == DEBRIS);
            if !loose && part.is_none_or(|(_, whole)| whole) {
                let hit = Damage {
                    source: charge.source,
                    target: o.object,
                    amount: damage * share,
                    point: o.point,
                    direction,
                    // Bodies and breakable objects have it already; who moves otherwise may want it.
                    impulse: if motion == Motion::Kinematic { strength } else { 0.0 },
                    kind,
                };
                // Anything else is a lost event: this one, or the oldest one it pushed out.
                self.stats.damage_lost += u64::from(s.damage.push(hit) != PushOutcome::Stored);
            }
            if o.object == s.player {
                // Some lift, or the ground would swallow the push.
                push += (direction + Vec3::Y * 0.5).try_normalize().unwrap_or(Vec3::Y) * strength;
            }
            let reach = |d: f32| impulse * e.falloff_at(d) * exposure;
            if part.is_some() && s.fractures.blast(s.bodies, h, center, strength, &reach) {
                continue;
            }
            if motion == Motion::Dynamic {
                let size = bounds(s.bodies, h).map_or(0.0, |b| b.max.y - b.min.y);
                // A little above the mass centre as the blast sees it, so that things tumble away.
                let above = (Vec3::Y - direction * direction.y).try_normalize().unwrap_or(Vec3::X);
                let kick = direction * strength.min(mass * BLAST_SPEED);
                s.bodies.apply_impulse(h, kick, middle + above * (0.05 * size));
            }
            if damage * share > 0.0 {
                self.hurt(h, charge.source);
            }
        }
        self.found = found;
        push
    }

    /// Between steps. The blasts of the last step are not in it.
    pub fn save(&self) -> ExplosivesSave {
        self.save_over(None)
    }

    /// `save` in the memory of an older one of the same kinds.
    pub(crate) fn save_over(&self, old: Option<ExplosivesSave>) -> ExplosivesSave {
        let (kinds, fuses, charges, waiting) =
            old.map(|o| (o.kinds, o.fuses, o.charges, o.waiting)).unwrap_or_default();
        let kind = |mut to: String, e: &Explosive| {
            to.clone_from(&e.name);
            to
        };
        ExplosivesSave {
            kinds: remake(kinds, self.set.all().iter(), kind),
            fuses: refill(fuses, 0, self.set.all().iter().map(|e| e.fuse)),
            charges: self.charges.snapshot(charges),
            waiting: refill(waiting, self.waiting.capacity(), self.waiting.iter().copied()),
            layers: self.layers,
            stats: self.stats,
        }
    }

    /// After `Bodies::restore`, with the same kinds and capacity. An error changes nothing.
    pub fn adopt(&mut self, save: &ExplosivesSave, bodies: &Bodies) -> Result<(), EngineError> {
        let bad = |what: &str| {
            EngineError::new(SAVED_STATE_INVALID, "Explosives", what, "a save with these explosives and bodies")
        };
        let kinds = self.set.all();
        if !save.kinds.iter().eq(kinds.iter().map(|e| &e.name)) {
            return Err(bad("kinds"));
        }
        let mut charges = Pool::new(self.charges.stats().capacity, WhenFull::Reject);
        charges.rebuild(&save.charges).ok_or_else(|| bad("charges"))?;
        let all: &[Charge] = charges.as_slice();
        for (i, c) in all.iter().enumerate() {
            let Some(e) = kinds.get(usize::from(c.kind)) else { return Err(bad("kind")) };
            let saved = save.fuses.get(usize::from(c.kind)).copied().flatten();
            if c.fuse.is_some_and(|left| e.fuse.is_none() || saved.is_none_or(|full| left > full)) {
                return Err(bad("fuse"));
            }
            if !c.position.is_finite() {
                return Err(bad("position"));
            }
            if c.body.is_some_and(|b| bodies.get(b).is_none() || all[..i].iter().any(|o| o.body == c.body)) {
                return Err(bad("body"));
            }
        }
        let twice = |(i, h)| save.waiting[..i].contains(h) || !charges.contains(*h);
        if save.waiting.iter().enumerate().any(twice) {
            return Err(bad("waiting"));
        }
        // A fuse that a balance change made shorter must not refuse the save.
        for (_, c) in charges.iter_mut() {
            c.fuse = c.fuse.zip(kinds[usize::from(c.kind)].fuse).map(|(left, full)| left.min(full));
        }
        self.charges = charges;
        self.waiting.clear();
        self.waiting.extend(&save.waiting);
        (self.layers, self.stats) = (save.layers, save.stats);
        self.blasts.clear();
        Ok(())
    }
}

/// The box around all shapes of a body.
fn bounds(bodies: &Bodies, h: Handle<Body>) -> Option<Aabb> {
    bodies.parts(h).map(Collider::aabb).reduce(|a, b| Aabb { min: a.min.min(b.min), max: a.max.max(b.max) })
}

#[cfg(test)]
#[path = "explosion_tests.rs"]
mod tests;
